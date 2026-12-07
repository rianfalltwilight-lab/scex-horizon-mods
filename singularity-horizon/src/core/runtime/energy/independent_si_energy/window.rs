//! 一个结算窗口：最多 32 个源和它们够得着的一段汇，以及它们之间的路由表。
//! Java: IndependentSiEnergy.java 的 `NativeRoutePlan`（构造函数、`origins`、`advance`、`record`）、
//!       `Port`、`NativeOrigin`、`feedsReceivers`
//!
//! 和 Java 的差别见 `settle.rs` 开头。

use crate::core::runtime::energy::engine::conductor_registry::{Position, SearchBudget, Snapshot};
use crate::core::runtime::energy::engine::consts::{MAX_PLAN_RECEIVERS, MAX_PLAN_SOURCES};
use crate::core::runtime::energy::engine::energy_mode::EnergyMode;
use crate::core::runtime::energy::engine::hash::FastMap;
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::engine::network_cell::CellId;
use crate::core::runtime::energy::engine::route_costs::LossRow;

use super::consts::{
    MAX_NATIVE_PATH_VISITS_PER_TICK, MAX_PLAN_ROUTE_VERTICES, PROPORTIONAL_WINDOW_DELIVERIES,
};
use super::settle::Workspace;
use super::{GridError, PortSpec};

/// 一个端点在一次结算里的只读快照（余额不在里面，每次从 cell 读）。Java: `Port`
#[derive(Clone, Copy, Debug)]
pub(super) struct Port {
    pub(super) at: Position,
    pub(super) cell: CellId,
    /// 面已经和导线面掩码取过交集的参数。
    pub(super) spec: PortSpec,
}

impl Port {
    /// Java: `isRoutedSource(port)`
    pub(super) fn is_source(&self) -> bool {
        self.spec.outputs != 0
            && self.spec.policy.packet_size() > 0
            && self.spec.policy.packet_count() > 0
    }
}

/// 一个搜索起点：源的一个开着的输出面前面的那一格。Java: `NativeOrigin`
#[derive(Clone, Copy, Debug)]
pub(super) struct Origin {
    /// 窗口里的源下标。
    source: u32,
    /// 输出面（`Direction` 序号）。
    output: u8,
    position: Position,
    /// 那一格是接着的导线时它的分量；否则 `None`。
    component: Option<u32>,
}

/// 路由表的一行：一个域里一个源入口到窗口里每个汇的损耗。
#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    /// 域在表里的序号（按第一次出现的顺序）。
    pub(super) domain: u32,
    pub(super) source: u32,
    pub(super) row: u32,
}

/// 路由表：域 → 条目 → 到窗口里每个汇的损耗。Java: `NativeRoutePlan.grouped`
///
/// 域的键：导线分量是它的分量号（>= 0）；直连是负数，每个（源、汇）一个。
/// 条目的键在 Java 里是 `7 * 源 + 槽位`；这里一个源只有一个入口（槽位 6），所以直接用源下标。
#[derive(Debug, Default)]
pub(super) struct RouteTable {
    domain_index: FastMap<i64, u32>,
    entry_index: FastMap<(u32, u32), u32>,
    pub(super) entries: Vec<Entry>,
    pub(super) losses: Vec<i64>,
    /// 和 `losses` 一一对应：这条路由从哪个搜索起点出发、到哪个接触顶点（直连的没有）。
    /// Java: `NativeRoutePlan.paths`（Java 直接存 `ConductorRegistry.Path`）
    via: Vec<Via>,
    pub(super) width: usize,
}

/// （搜索起点在这个窗口里的序号，接触顶点）；直连的路由是 [`DIRECT`]。
type Via = (u32, u32);
const DIRECT: Via = (u32::MAX, 0);

impl RouteTable {
    fn clear(&mut self, width: usize) {
        self.domain_index.clear();
        self.entry_index.clear();
        self.entries.clear();
        self.losses.clear();
        self.via.clear();
        self.width = width;
    }

    /// 第 `row` 行到汇 `receiver` 的路由走的是哪个起点、哪个接触顶点；直连或者没有路由是 `None`。
    pub(super) fn via(&self, row: u32, receiver: u32) -> Option<Via> {
        let slot = row as usize * self.width + receiver as usize;
        self.via.get(slot).copied().filter(|via| *via != DIRECT)
    }

    /// 记一条路由：一个条目第一次出现时开一行（全是 -1），之后只有更低的损耗才换掉原来的。
    /// Java: `NativeRoutePlan.record`
    fn record(&mut self, domain: i64, source: u32, receiver: u32, loss: i64, via: Via) {
        let next_domain = self.domain_index.len() as u32;
        let domain = *self.domain_index.entry(domain).or_insert(next_domain);
        let row = match self.entry_index.get(&(domain, source)) {
            Some(&row) => row,
            None => {
                let row = self.entries.len() as u32;
                self.entry_index.insert((domain, source), row);
                self.entries.push(Entry {
                    domain,
                    source,
                    row,
                });
                self.losses
                    .resize(self.losses.len() + self.width, LossRow::UNREACHABLE);
                self.via.resize(self.via.len() + self.width, DIRECT);
                row
            }
        };
        let at = row as usize * self.width + receiver as usize;
        let slot = &mut self.losses[at];
        if *slot < 0 || loss < *slot {
            *slot = loss;
            self.via[at] = via;
        }
    }
}

/// 一个窗口的范围和游标。Java: `NativeRoutePlan` 的 `firstSource`、`nextSource`、`firstReceiver`、
/// `nextReceiver`、`packetLimit`
#[derive(Clone, Copy, Debug)]
pub(super) struct Window {
    pub(super) first_source: usize,
    pub(super) end_source: usize,
    /// 下一个窗口的第一个源；到头了是 0。
    pub(super) next_source: usize,
    pub(super) first_receiver: u32,
    /// 下一个窗口的第一个汇；到头了是 0。
    pub(super) next_receiver: u32,
    /// 这个窗口里每个源最多发几个包（>= 1）。
    pub(super) packet_limit: i32,
}

/// 那一格是不是接着的导线（导线朝着端口的那一面也开着）；是的话给它的分量。
fn wired_component(
    snapshot: &Snapshot<'_>,
    position: Position,
    output: u8,
) -> Result<Option<u32>, GridError> {
    if !snapshot.contains(position)
        || !snapshot
            .permits(position, output ^ 1)
            .map_err(GridError::of)?
    {
        return Ok(None);
    }
    snapshot
        .component_of(position)
        .map(Some)
        .map_err(GridError::of)
}

impl Workspace {
    /// 一个源的搜索起点：每个开着的输出面前面的那一格。Java: `NativeRoutePlan.origins`
    fn push_origins(
        &mut self,
        snapshot: &Snapshot<'_>,
        port: &Port,
        source: u32,
    ) -> Result<(), GridError> {
        for output in 0..6u8 {
            if port.spec.outputs & (1 << output) == 0 {
                continue;
            }
            let Some(position) = port.at.adjacent(output) else {
                continue;
            };
            self.origins.push(Origin {
                source,
                output,
                position,
                component: wired_component(snapshot, position, output)?,
            });
        }
        Ok(())
    }

    /// 从源 `first` 开始建一个窗口：最多 32 个源，以及它们够得着的汇里从游标开始的一段。
    /// 不做路由搜索。Java: `new NativeRoutePlan(graph, sourcePorts, sinkPorts, first, grid)`
    pub(super) fn build_window(
        &mut self,
        snapshot: &Snapshot<'_>,
        first: usize,
        cursor: u32,
        mode: EnergyMode,
    ) -> Result<Window, GridError> {
        self.origins.clear();
        let (mut end, mut vertices, mut effect_vertices) = (first, 0i64, 0i64);
        let (mut largest_component, mut declared_packets) = (1i64, None::<i32>);
        while end < self.sources.len() && end - first < MAX_PLAN_SOURCES {
            let port = self.ports[self.sources[end] as usize];
            let before = self.origins.len();
            self.push_origins(snapshot, &port, (end - first) as u32)?;
            let (mut weight, mut effect_weight) = (0i64, 0i64);
            for at in before..self.origins.len() {
                let origin = self.origins[at];
                let Some(component) = origin.component else {
                    continue;
                };
                // 搜索的准入用压缩后的搜索大小；过压效果访问的路径按实际导线数算。
                let search = snapshot.search_weight(origin.position);
                weight += i64::from(search.map_err(GridError::of)?);
                let size = snapshot.component_size(origin.position);
                let size = size.map_err(GridError::of)? as i64;
                // 同一个源的入口共用一个键，所以每个分量只算一次。
                let counted = self.origins[before..at]
                    .iter()
                    .any(|earlier| earlier.component == Some(component));
                if !counted {
                    effect_weight += size;
                }
                largest_component = largest_component.max(size);
            }
            // 总是放进一个源；之后的源放不下就留给下一个窗口。
            if end > first
                && (vertices + weight > MAX_PLAN_ROUTE_VERTICES
                    || (effect_vertices + effect_weight) * 2 > MAX_NATIVE_PATH_VISITS_PER_TICK)
            {
                self.origins.truncate(before);
                break;
            }
            vertices += weight;
            effect_vertices += effect_weight;
            let packets = port.spec.policy.packet_count();
            declared_packets = Some(declared_packets.map_or(packets, |known| known.max(packets)));
            end += 1;
        }
        let source_count = end - first;
        let visits = MAX_NATIVE_PATH_VISITS_PER_TICK / (effect_vertices * 2).max(1);
        let packet_limit = i64::from(declared_packets.unwrap_or(1)).min(visits) as i32;
        if packet_limit < 1 {
            return Err(GridError("Single packet path exceeds its bound".into()));
        }
        // 标出每个被某个起点直接贴着、或者和它同一个分量的汇。
        self.reachable.clear();
        self.reachable.resize(self.sinks.len(), false);
        for origin in &self.origins {
            for &receiver in self.contacts.at(origin.position) {
                self.reachable[receiver as usize] = true;
            }
            if let Some(component) = origin.component {
                for contact in self.contacts.in_component(component) {
                    self.reachable[contact.receiver as usize] = true;
                }
            }
        }
        let count = self.reachable.iter().filter(|&&reached| reached).count() as u32;
        // 存着的游标可能来自以前更大的汇集合，取模拉回 [0, count)。
        let first_receiver = if count == 0 { 0 } else { cursor % count };
        // 0.1.11.282：窗口里汇的个数按这一轮的输送要做的工作来定：一笔输送访问它的路径（最多是起点
        // 所在的最大的岛）两次。比例线损下每个源各付各的路由，一轮大约 源数 × 汇数 笔输送。
        let delivery_budget = MAX_NATIVE_PATH_VISITS_PER_TICK / (2 * largest_component);
        let per_receiver = match mode.line_loss {
            LineLoss::Proportional => (source_count as i64).max(2),
            LineLoss::Lossless => 2,
        };
        let mut receiver_limit = ((delivery_budget - source_count as i64) / per_receiver)
            .clamp(1, MAX_PLAN_RECEIVERS as i64) as usize;
        if per_receiver > 2 {
            receiver_limit = receiver_limit
                .min(PROPORTIONAL_WINDOW_DELIVERIES / source_count.max(1))
                .max(1);
        }
        // 按下标顺序取够得着的汇，跳过前 `first_receiver` 个，取满为止；不绕回开头。
        self.window_sinks.clear();
        self.window_endpoints.clear();
        let mut ordinal = 0;
        for receiver in 0..self.sinks.len() {
            if !self.reachable[receiver] {
                continue;
            }
            ordinal += 1;
            if ordinal <= first_receiver {
                continue;
            }
            self.window_sinks.push(self.sinks[receiver]);
            self.window_endpoints.push(self.sink_endpoints[receiver]);
            if self.window_sinks.len() == receiver_limit {
                break;
            }
        }
        let taken = first_receiver + self.window_sinks.len() as u32;
        self.window_contacts
            .rebuild(snapshot, &self.window_endpoints)
            .map_err(GridError::of)?;
        Ok(Window {
            first_source: first,
            end_source: end,
            next_source: if end == self.sources.len() { 0 } else { end },
            first_receiver,
            next_receiver: if taken == count { 0 } else { taken },
            packet_limit,
        })
    }

    /// 窗口的路由搜索：每个起点对它的每个候选汇，选损耗最低的可达接触点；贴着输出面、对面又收电的汇
    /// 另外在它自己的“直连域”里记一条损耗 0 的路由。搜索额度用完时返回 `false`。
    /// Java: `NativeRoutePlan.advance`
    pub(super) fn search_routes(
        &mut self,
        snapshot: &mut Snapshot<'_>,
        budget: &mut SearchBudget,
        window: &Window,
    ) -> Result<bool, GridError> {
        let Self {
            origins,
            sources,
            ports,
            window_sinks,
            window_contacts,
            table,
            origin_routes,
            ..
        } = self;
        table.clear(window_sinks.len());
        origin_routes.clear();
        let sink_count = window_sinks.len() as i64;
        for (index, origin) in origins.iter().copied().enumerate() {
            let source = ports[sources[window.first_source + origin.source as usize] as usize];
            let mut routes = None;
            // 没接导线的起点没有分量：用一个不存在的分量号，只剩直连的候选。
            let component = origin.component.unwrap_or(u32::MAX);
            let mut candidates = window_contacts.candidates(origin.position, component);
            while candidates.advance() {
                let receiver = candidates.receiver();
                let sink = ports[window_sinks[receiver as usize] as usize];
                // 一个端口不给自己送电。
                let distinct = source.at != sink.at;
                // 方向序号成对相反（0/1、2/3、4/5）：`output ^ 1` 是汇贴着源的那一面。
                let direct = distinct
                    && candidates.direct()
                    && sink.spec.inputs & (1 << (origin.output ^ 1)) != 0;
                let contacts = candidates.contacts();
                let mut best: Option<(i64, u32)> = None;
                if distinct && !contacts.is_empty() {
                    if routes.is_none() {
                        routes = snapshot
                            .routes_from_within(origin.position, budget)
                            .map_err(GridError::of)?;
                    }
                    let Some(routes) = &routes else {
                        return Ok(false);
                    };
                    for contact in contacts {
                        let loss = routes.loss_milli(contact.vertex).map_err(GridError::of)?;
                        if let Some(loss) = loss
                            && best.is_none_or(|(known, _)| loss < known)
                        {
                            best = Some((loss, contact.vertex));
                        }
                    }
                }
                // 直连域的键是负数，每个（源、汇）一个；分量的键 >= 0，两个范围不重叠。
                let direct_domain =
                    -1 - i64::from(origin.source) * sink_count - i64::from(receiver);
                if direct {
                    table.record(direct_domain, origin.source, receiver, 0, DIRECT);
                }
                if let Some((loss, vertex)) = best {
                    let via = (index as u32, vertex);
                    table.record(i64::from(component), origin.source, receiver, loss, via);
                }
            }
            // 留着这个起点的搜索结果：过特殊导线的输送要沿它的路径走一遍。
            origin_routes.push(routes);
        }
        Ok(true)
    }

    /// 0.1.10.12：储能方块 `port` 的输出够得着别的汇（直接贴着，或者经过它接的导线分量）。
    /// Java: `feedsReceivers(grid, port)`（Java 按路由视图缓存结果，这里每次现算）
    pub(super) fn feeds_receivers(
        &self,
        snapshot: &Snapshot<'_>,
        port: &Port,
    ) -> Result<bool, GridError> {
        let other =
            |receiver: u32| self.ports[self.sinks[receiver as usize] as usize].at != port.at;
        for output in 0..6u8 {
            if port.spec.outputs & (1 << output) == 0 {
                continue;
            }
            let Some(position) = port.at.adjacent(output) else {
                continue;
            };
            if self.contacts.at(position).iter().any(|&at| other(at)) {
                return Ok(true);
            }
            if let Some(component) = wired_component(snapshot, position, output)?
                && self
                    .contacts
                    .in_component(component)
                    .iter()
                    .any(|contact| other(contact.receiver))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
