//! 一次结算：端口快照 → 窗口 → 路由表 → 公平分配 → 提交 → 过压效果。
//! Java: IndependentSiEnergy.java 的 `settle(level, grid, prepareDemand, allowances)`、`ports`、
//!       `domains`、`settlePlan`、`fairSources`、`fairReceivers`、`relayDemand`、`ratedInput`、
//!       `windowOffer`（窗口本身在 `window.rs`）
//!
//! 和 Java 的差别（行为相同的部分不列）：
//! - 余额每次直接从 cell 读，所以没有 `refreshInPlace` / `refreshQuotes`。
//! - 窗口每个 tick 重新建（Java 把 `NativeRoutePlan` 留到下个 tick 续算，并缓存 256 个）；路由搜索
//!   本身靠 `ConductorRegistry` 的缓存。搜索额度用完时这个 tick 到此为止，下个 tick 从同一个源重来。
//!   Java 的稳态重放 `SteadyRound` 没搬；窗口的缓冲都留在 `Workspace` 里重复使用，拓扑不变时一个
//!   tick 不分配内存（`tests.rs` 的 `a_steady_tick_does_not_allocate`）。
//! - 汇的个数按“每笔输送访问整条路径两次”来定（Java 在岛被判定为“安静”之后改成每笔 1 次）。
//!   只影响 3900 根导线以上的岛一个窗口放多少个汇。
//! - 一个源只有一个发射位置（它自己），所有面合成一个入口（Java 的槽位 6）。
//! - 没有 8 ms 的时间上限（`SETTLE_TIME_CAP_NANOS`）、路由记录额度（`RouteBuildBudget`）。
//! - 路径上的特殊导线每个窗口沿路径现找（Java 有按路径缓存的 `PathProfile`），电网里没有已发布的
//!   特殊导线时这一步什么都不做。过压效果（熔线、绝缘、电击、爆炸）在 `settle/effects.rs`：引擎只
//!   改自己的索引，世界那一半排成效果交给适配层（见 `effects.rs` 开头）。
//! - 没有计量、FE 账本、外来方块、按需取燃料：提交之后只记账。
//!
//! 这个文件拆成了几块（每个文件不超过 600 行）：`settle/plan.rs`（公平分配的输入）、
//! `settle/special.rs`（路径上的检测线和保护线）、`settle/effects.rs`（过压效果）。

use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::conductor_registry::{Position, Snapshot};
use crate::core::runtime::energy::engine::consts::MAX_SETTLE_BATCHES;
use crate::core::runtime::energy::engine::deferred_entries::Change;
use crate::core::runtime::energy::engine::domain_distributor::{Domain, SharedStorage};
use crate::core::runtime::energy::engine::energy_mode::EnergyMode;
use crate::core::runtime::energy::engine::fair_share::{
    FairShareDistributor, Receiver, Round, Source,
};
use crate::core::runtime::energy::engine::hash::{FastMap, FastSet};
use crate::core::runtime::energy::engine::network_cell::{NetworkCells, Write};
use crate::core::runtime::energy::engine::packet_allowance::{PacketAllowance, spent};
use crate::core::runtime::energy::engine::receiver_contacts::{Endpoint, ReceiverContacts};
use crate::core::runtime::energy::engine::route_costs::LossRow;
use crate::core::runtime::energy::topology::Chunk;

use crate::core::runtime::energy::engine::conductor_registry::RouteIndex;

use super::window::{Origin, Port, RouteTable, Window};
use super::{Element, GridError, WorldGrid};

mod effects;
mod plan;
mod special;

use plan::{fair_source, rated_input, relay_demand, window_offer};
pub(super) use special::SettleWorld;
use special::{SpecialHit, Specials};

/// 结算用的缓冲，跨 tick 重复使用。
#[derive(Debug, Default)]
pub(super) struct Workspace {
    pub(super) changes: Vec<Change<Position, Element>>,
    pub(super) ports: Vec<Port>,
    allowances: Vec<Option<PacketAllowance>>,
    /// 源和汇在 `ports` 里的下标，按端点发布的顺序。
    pub(super) sources: Vec<u32>,
    pub(super) sinks: Vec<u32>,
    pub(super) sink_endpoints: Vec<Endpoint>,
    /// 所有汇的接触表。Java: `RoutingView.contacts`
    pub(super) contacts: ReceiverContacts,
    chunk_status: FastMap<Chunk, bool>,
    visited: Vec<bool>,
    /// 这次结算里已经轮完的源的个数。
    visited_count: usize,
    windows: FastSet<(u32, u32)>,
    pub(super) origins: Vec<Origin>,
    pub(super) reachable: Vec<bool>,
    pub(super) window_sinks: Vec<u32>,
    pub(super) window_endpoints: Vec<Endpoint>,
    pub(super) window_contacts: ReceiverContacts,
    pub(super) table: RouteTable,
    /// 每个搜索起点这个窗口用的搜索结果（过压效果和特殊导线要沿输送的路径走）。
    pub(super) origin_routes: Vec<Option<RouteIndex>>,
    /// 分配器的每一行对应路由表的哪一行。
    table_rows: Vec<u32>,
    hits: Vec<SpecialHit>,
    trips: Vec<Position>,
    ids: Vec<u32>,
    ranges: Vec<(u32, u32)>,
    /// `allocate` 里域表的两个临时数组的容量（内容每次都是空的，见 `plan.rs` 的 `recycle`）。
    row_buffer: Vec<LossRow<'static>>,
    domain_buffer: Vec<Domain<'static, LossRow<'static>>>,
    budgets: Vec<EnergyAmount>,
    room: Vec<EnergyAmount>,
    fair_sources: Vec<Source>,
    fair_receivers: Vec<Receiver>,
    receiver_ids: Vec<i32>,
    shared: Vec<SharedStorage>,
    planner: FairShareDistributor,
    round: Round,
    credits: Vec<EnergyAmount>,
    debits: Vec<EnergyAmount>,
    involved: Vec<u32>,
    writes: Vec<Write>,
    /// 过压效果用的缓冲。
    scratch: effects::Scratch,
}

/// 一次结算的参数。
#[derive(Clone, Copy, Debug)]
pub(super) struct Pass<'a> {
    /// 这次结算算在哪个服务器 tick 上（每 tick 的表按它清）。Java: `settle(level, grid, frame)` 的 `frame`
    pub(super) frame: i64,
    /// 现在的服务器 tick（搜索额度按它补）。Java: `server.getTickCount()`
    pub(super) now: i64,
    /// 世界时间：源的访问顺序从它轮转。Java: `level.getGameTime()`
    pub(super) rotation: i64,
    pub(super) mode: EnergyMode,
    /// 只有这些端点参加；`None` 是全部。Java: `includedEndpoints`
    pub(super) included: Option<&'a FastSet<Position>>,
    /// 这些端点不参加。Java: `excludedEndpoints`
    pub(super) excluded: Option<&'a FastSet<Position>>,
}

/// 引擎的累计计数。Java: `commits`、`rejected`、`totalDebit`、`totalCredit`、`totalLoss`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub commits: u64,
    pub rejected: u64,
    pub debit: EnergyAmount,
    pub credit: EnergyAmount,
    pub loss: EnergyAmount,
}

fn add(total: &mut EnergyAmount, amount: EnergyAmount) -> Result<(), GridError> {
    *total = total.try_add(amount).map_err(GridError::of)?;
    Ok(())
}

fn balance(cells: &NetworkCells, port: &Port) -> EnergyAmount {
    cells.observe(port.cell).unwrap_or(EnergyAmount::ZERO)
}

/// 一批窗口为什么停下来。
enum Batches {
    /// 这次结算做完了（或者这个 tick 的额度用完了）。
    Done,
    /// 一个窗口计划了要改电网的过压效果：处理完再接着结算。
    Effects,
}

impl WorldGrid {
    /// 一次结算。Java: `settle(level, grid, frame)` → `passes` → `settle(level, grid, prepareDemand, allowances)`
    pub(super) fn settle(
        &mut self,
        pass: Pass<'_>,
        world: &mut dyn SettleWorld,
        totals: &mut Totals,
    ) -> Result<(), GridError> {
        if self.closed {
            return Ok(());
        }
        // Java: `grid.shocks.clear()`；电击在结算结束时算（出错也算，Java 放在 `finally` 里）。
        self.effects.shocks.clear();
        self.effects.serial += 1;
        let settled = self.settle_windows(&pass, world, totals);
        self.finish_effects();
        settled
    }

    fn settle_windows(
        &mut self,
        pass: &Pass<'_>,
        world: &mut dyn SettleWorld,
        totals: &mut Totals,
    ) -> Result<(), GridError> {
        if self.sample_tick != pass.frame {
            self.sample_tick = pass.frame;
            self.received_this_tick.clear();
        }
        // Java: `accessible`：不可用区块里的导线留着登记，但不参加任何路由。
        // （0.1.11.32 的 40 tick 回滞没搬。）
        self.work.chunk_status.clear();
        for &chunk in self.conductor_chunks.keys() {
            let available = world.chunk_ok(chunk);
            self.work.chunk_status.insert(chunk, available);
            self.conductors
                .set_chunk_active(chunk.0, chunk.1, available);
        }
        self.search.reset(pass.now);
        self.collect_ports(pass, world);
        // 游标的取模要除以源的个数，所以先看有没有源。
        if self.work.sources.is_empty() || self.work.sinks.is_empty() {
            return Ok(());
        }
        // Java: `syncProfiles`：被编辑结束的岛的最低上限清掉。
        if std::mem::take(&mut self.effects.facts_stale) {
            self.conductors.snapshot().map_err(GridError::of)?;
            let conductors = &self.conductors;
            self.effects
                .facts
                .retain(|island, _| conductors.is_current_island(island));
        }
        let source_count = self.work.sources.len();
        self.work.visited.clear();
        self.work.visited.resize(source_count, false);
        self.work.visited_count = 0;
        self.work.windows.clear();
        let mut batches = 0;
        while batches < MAX_SETTLE_BATCHES {
            match self.run_batches(pass, world, totals, &mut batches)? {
                Batches::Done => return Ok(()),
                // 熔掉的导线、炸掉的端点立刻从路由里拿掉，这次结算后面的窗口不再用它们。
                Batches::Effects => {
                    self.apply_planned_effects(pass.now)?;
                    self.work.retire_exploded(&self.effects.exploded);
                }
            }
        }
        Ok(())
    }

    /// 在现在的导线快照上一个接一个地结算窗口，直到做完、额度用完，或者一个窗口计划了过压效果。
    fn run_batches(
        &mut self,
        pass: &Pass<'_>,
        world: &mut dyn SettleWorld,
        totals: &mut Totals,
        batches: &mut usize,
    ) -> Result<Batches, GridError> {
        let work = &mut self.work;
        let source_count = work.sources.len();
        let mut snapshot = self.conductors.snapshot().map_err(GridError::of)?;
        work.contacts
            .rebuild(&snapshot, &work.sink_endpoints)
            .map_err(GridError::of)?;
        while *batches < MAX_SETTLE_BATCHES {
            *batches += 1;
            // 找第一个这次结算里还没轮完的源；都轮完了就结束。
            let mut start = self.native_cursor % source_count;
            let mut skipped = 0;
            while work.visited[start] {
                skipped += 1;
                if skipped == source_count {
                    return Ok(Batches::Done);
                }
                start = (start + 1) % source_count;
            }
            let first_position = work.ports[work.sources[start] as usize].at;
            let cursor = self.receiver_cursors.get(&first_position).copied();
            let window = work.build_window(&snapshot, start, cursor.unwrap_or(0), pass.mode)?;
            let key = (window.first_source as u32, window.first_receiver);
            // 这个窗口在这次结算里已经结算过了：汇的游标转了一圈。它的源算轮完，换下一组源。
            if work.windows.contains(&key) {
                work.mark_visited(&window);
                // 0.1.10.12：一组源有不止一个汇窗口时，下个 tick 从后一个窗口开始。
                if window.next_receiver != window.first_receiver {
                    self.receiver_cursors
                        .insert(first_position, window.next_receiver);
                }
                self.native_cursor = window.next_source;
                continue;
            }
            if !work.offering(&self.cells, &window) {
                work.mark_visited(&window);
                self.native_cursor = window.next_source;
                if work.visited_count == source_count {
                    return Ok(Batches::Done);
                }
                continue;
            }
            // 搜索额度用完：这个 tick 到此为止，游标不动，下个 tick 从这个窗口重来。
            if !work.search_routes(&mut snapshot, &mut self.search, &window)? {
                return Ok(Batches::Done);
            }
            let specials = Specials {
                cables: &self.special_cables,
                reports: &mut self.reports,
                holds: &mut self.protection_holds,
                effects: &mut self.effects,
            };
            work.settle_window(
                &snapshot,
                &mut self.cells,
                &mut self.received_this_tick,
                &window,
                pass,
                totals,
                world,
                specials,
            )?;
            work.windows.insert(key);
            // 这组源轮完了：额度都用尽，或者这个窗口从第 0 个汇开始、盖住了所有够得着的汇。
            let mut exhausted = true;
            for at in window.first_source..window.end_source {
                let allowance = work.allowances[work.sources[at] as usize].as_ref();
                exhausted &= spent(allowance, pass.mode.line_loss);
            }
            if exhausted || window.next_receiver == window.first_receiver {
                work.mark_visited(&window);
            }
            self.receiver_cursors
                .insert(first_position, window.next_receiver);
            self.native_cursor = window.next_source;
            if self.effects.planned() {
                return Ok(Batches::Effects);
            }
            if work.visited_count == source_count {
                return Ok(Batches::Done);
            }
        }
        Ok(Batches::Done)
    }

    /// 给每个参加这次结算的已发布端点建一个端口，并冻结每个源这次结算的额度。
    /// Java: `ports` + `allowances.put(port.tile, new PacketAllowance(port.policy(), port.offered()))`
    fn collect_ports(&mut self, pass: &Pass<'_>, world: &mut dyn SettleWorld) {
        let work = &mut self.work;
        work.ports.clear();
        work.allowances.clear();
        work.sources.clear();
        work.sinks.clear();
        work.sink_endpoints.clear();
        for (at, element) in self.machines.iter() {
            if pass.included.is_some_and(|included| !included.contains(at))
                || pass.excluded.is_some_and(|excluded| excluded.contains(at))
            {
                continue;
            }
            let chunk = at.chunk();
            let ready = *work
                .chunk_status
                .entry(chunk)
                .or_insert_with(|| world.chunk_ok(chunk));
            // 还没报过状态的端点（Java: 方块实体已经不在）不参加。
            let Some(state) = self.ports.get(at).filter(|_| ready) else {
                continue;
            };
            // 变压器换了模式：旧的报价立刻作废，新的面要和别的拓扑改动一样晚一帧发布之后才参加。
            // Java: `if (!Integer.valueOf(transformer.routingSignature()).equals(grid.transformerRouting.get(at))) continue;`
            if state.spec.routing != element.routing {
                continue;
            }
            // 导线的面掩码总是限制端点的面。
            let mut spec = state.spec;
            spec.inputs &= element.faces;
            spec.outputs &= element.faces;
            let port = Port {
                at: *at,
                cell: state.cell,
                spec,
            };
            let index = work.ports.len() as u32;
            // 每个源的额度在一次结算里只冻结一次；之后的窗口都从同一个额度里扣。
            let offered = balance(&self.cells, &port);
            work.allowances
                .push((spec.outputs != 0).then(|| PacketAllowance::new(spec.policy, offered)));
            if port.is_source() {
                work.sources.push(index);
            }
            if spec.inputs != 0
                && let Some(endpoint) = Endpoint::new(*at, spec.inputs)
            {
                work.sinks.push(index);
                work.sink_endpoints.push(endpoint);
            }
            work.ports.push(port);
        }
    }
}

impl Workspace {
    /// 把窗口里的源记成这次结算里轮完了。
    fn mark_visited(&mut self, window: &Window) {
        for visited in &mut self.visited[window.first_source..window.end_source] {
            if !std::mem::replace(visited, true) {
                self.visited_count += 1;
            }
        }
    }

    /// 这次结算里炸掉的端点在剩下的窗口里什么都不做：没有额度可给，也没有空位可收。
    /// （Java 里它的方块实体已经不在了，`valid()` 会拒掉碰到它的窗口。）
    fn retire_exploded(&mut self, exploded: &[Position]) {
        for (index, port) in self.ports.iter_mut().enumerate() {
            if exploded.contains(&port.at) {
                port.spec.capacity = 0;
                port.spec.max_receive = 0;
                self.allowances[index] = None;
            }
        }
    }

    fn source_port(&self, window: &Window, source: usize) -> (usize, Port) {
        let index = self.sources[window.first_source + source] as usize;
        (index, self.ports[index])
    }

    /// 窗口里有没有一个源还给得出电。
    fn offering(&self, cells: &NetworkCells, window: &Window) -> bool {
        (0..window.end_source - window.first_source).any(|source| {
            let (index, port) = self.source_port(window, source);
            let live = balance(cells, &port);
            !window_offer(&self.allowances[index], &port, live, window.packet_limit).is_zero()
        })
    }

    /// 结算一个搜索完的窗口：分配、提交、记账、找过压效果。Java: `settlePlan`
    #[allow(clippy::too_many_arguments)]
    fn settle_window(
        &mut self,
        snapshot: &Snapshot<'_>,
        cells: &mut NetworkCells,
        received_this_tick: &mut FastMap<Position, EnergyAmount>,
        window: &Window,
        pass: &Pass<'_>,
        totals: &mut Totals,
        world: &mut dyn SettleWorld,
        mut specials: Specials<'_>,
    ) -> Result<(), GridError> {
        // 每个汇还能收多少。
        self.room.clear();
        self.receiver_ids.clear();
        let mut any_room = false;
        for (index, &sink) in self.window_sinks.iter().enumerate() {
            let port = self.ports[sink as usize];
            let space = balance(cells, &port).room_below(port.spec.capacity);
            let space = space.map_err(GridError::of)?;
            any_room |= !space.is_zero();
            self.room.push(space);
            self.receiver_ids.push(index as i32);
        }
        // 0.1.10.10（E11）：窗口里没有一个汇有空位，公平分配什么都不会动。
        if !any_room {
            return Ok(());
        }
        let source_count = window.end_source - window.first_source;
        self.budgets.clear();
        self.fair_sources.clear();
        self.shared.clear();
        for source in 0..source_count {
            let (index, port) = self.source_port(window, source);
            let live = balance(cells, &port);
            let budget = window_offer(&self.allowances[index], &port, live, window.packet_limit);
            self.budgets.push(budget);
            // 既是源又是汇的端口（储能方块）共用一份余额：不能收自己这一轮送出去的电。
            let own = self
                .window_sinks
                .iter()
                .position(|&sink| sink as usize == index);
            if let Some(receiver) = own {
                let binding =
                    SharedStorage::new(source as u32, receiver as u32, port.spec.capacity);
                self.shared.push(binding.map_err(GridError::of)?);
            }
            let fair = fair_source(&port.spec, budget, pass.mode.dispatch)?;
            self.fair_sources.push(fair);
        }
        self.fair_receivers.clear();
        for at in 0..self.window_sinks.len() {
            let port = self.ports[self.window_sinks[at] as usize];
            let rated = rated_input(received_this_tick, &port)?;
            let mut relay = EnergyAmount::ZERO;
            if port.spec.storage {
                relay = relay_demand(&port.spec, balance(cells, &port))?;
                if !relay.is_zero() && !self.feeds_receivers(snapshot, &port)? {
                    relay = EnergyAmount::ZERO;
                }
            }
            let class = u8::from(port.spec.storage);
            let receiver =
                Receiver::new(self.room[at], rated, class, relay, port.spec.tier, true, -1);
            self.fair_receivers.push(receiver.map_err(GridError::of)?);
        }
        self.allocate(pass)?;
        // 每个端口的净变化：它的进账和出账。既是源又是汇的端口两样都有。
        self.credits.clear();
        self.credits.resize(self.ports.len(), EnergyAmount::ZERO);
        self.debits.clear();
        self.debits.resize(self.ports.len(), EnergyAmount::ZERO);
        self.involved.clear();
        let (mut debit, mut credit) = (EnergyAmount::ZERO, EnergyAmount::ZERO);
        for source in 0..source_count {
            let (index, _) = self.source_port(window, source);
            let value = self.round.debit(source);
            add(&mut debit, value)?;
            add(&mut self.debits[index], value)?;
            self.involved.push(index as u32);
        }
        for receiver in 0..self.window_sinks.len() {
            let index = self.window_sinks[receiver];
            let value = self.round.credit(receiver);
            add(&mut credit, value)?;
            add(&mut self.credits[index as usize], value)?;
            if !self.involved.contains(&index) {
                self.involved.push(index);
            }
        }
        // 什么都没动：这个窗口不写任何东西就结束。
        if debit.is_zero() {
            return Ok(());
        }
        self.collect_special_hits(specials.cables)?;
        if !self.hits.is_empty() && self.held_by_protection(world, &mut specials, pass.rotation) {
            return Ok(());
        }
        self.writes.clear();
        for &index in &self.involved {
            let (gained, paid) = (self.credits[index as usize], self.debits[index as usize]);
            if gained == paid {
                continue;
            }
            let quote = cells.quote(self.ports[index as usize].cell);
            let quote = quote.map_err(GridError::of)?;
            let next = quote
                .exact_amount()
                .try_add(gained)
                .and_then(|sum| sum.try_sub(paid));
            self.writes
                .push(Write::new(quote, next.map_err(GridError::of)?));
        }
        let loss = self.round.dissipated();
        let committed = cells.commit(&self.writes, loss, |_| true);
        if !committed.map_err(GridError::of)? {
            totals.rejected += 1;
            return Ok(());
        }
        // 提交成功了。只有从这里开始才能扣额度、产生世界效果。
        for source in 0..source_count {
            let (index, _) = self.source_port(window, source);
            if let Some(allowance) = &mut self.allowances[index] {
                let spent = allowance.debit(self.round.debit(source));
                spent.map_err(GridError::of)?;
            }
        }
        self.feed_specials(world, pass.rotation);
        for delivery in self.round.deliveries() {
            let sink = self.ports[self.window_sinks[delivery.receiver as usize] as usize];
            let received = received_this_tick
                .entry(sink.at)
                .or_insert(EnergyAmount::ZERO);
            add(received, delivery.credit)?;
        }
        totals.commits += 1;
        add(&mut totals.debit, debit)?;
        add(&mut totals.credit, credit)?;
        add(&mut totals.loss, loss)?;
        self.trace_effects(window, pass, world, specials.effects)
    }
}
