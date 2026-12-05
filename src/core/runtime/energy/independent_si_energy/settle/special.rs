//! 一个窗口的结算里和特殊导线有关的三步：找出每笔输送路径上的特殊导线、提交之前看保护线、
//! 提交之后把电流报给检测线和保护线。
//! Java: IndependentSiEnergy.java `settlePlan` 里的 `detectorDeliveries`、`deliveryGuards`、
//!       `voltageTrips`、`throughOpenGuard`、`protectionHolds`
//!
//! 和 Java 的差别：Java 给每条路径留一份 `PathProfile`（路径上的特殊导线、最弱的线缆……），这里每个
//! 窗口沿路径现找；电网里没有已发布的特殊导线时第一步直接返回，后两步不会被调用。

use crate::core::platform::energy::independent::{IndependentSpecialCable, Report};
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::topology::Chunk;
use crate::core::runtime::energy::topology::linked_map::LinkedMap;

use super::super::effects::{ConductorLimits, EffectState};
use super::{Element, GridError, Workspace};

/// 一次结算要从世界读的东西。
pub(in crate::core::runtime::energy::independent_si_energy) trait SettleWorld {
    /// 这个区块现在能不能参加（已加载、在 tick 方块、拓扑里就绪）。
    fn chunk_ok(&mut self, chunk: Chunk) -> bool;
    /// `at` 的特殊导线的状态对象。
    fn special(&mut self, at: Position) -> Option<&mut IndependentSpecialCable>;
    /// `at` 旁边普通线缆最低的包上限（没有是 `i64::MAX`）。
    fn line_limit(&mut self, at: Position) -> i64;
    /// 登记号是 `block` 的那种导线的过压上限。
    fn limits(&mut self, block: u32) -> ConductorLimits;
    /// 盒子里活着的、不是旁观者的活物，句柄追加到 `out`。
    /// Java: `level.getEntitiesOfClass(LivingEntity.class, box, e -> e.isAlive() && !e.isSpectator())`
    fn living_in(&mut self, min: [f64; 3], max: [f64; 3], out: &mut Vec<u64>);
}

/// 一笔输送的路径上的一根特殊导线。
#[derive(Clone, Copy, Debug)]
pub(super) struct SpecialHit {
    delivery: u32,
    at: Position,
}

/// 特殊导线在一个窗口的结算里要用到的那部分电网状态。
pub(in crate::core::runtime::energy::independent_si_energy) struct Specials<'a> {
    pub(super) cables: &'a LinkedMap<Position, Element>,
    pub(super) reports: &'a mut Vec<(Position, Report)>,
    pub(super) holds: &'a mut u64,
    /// 过压效果的状态（提交之后往里记计划）。
    pub(super) effects: &'a mut EffectState,
}

impl Workspace {
    /// 找出每笔输送的路径上的特殊导线（按输送的顺序、路径的顺序），记进 `self.hits`。
    /// 电网里没有已发布的特殊导线时什么都不做。
    /// Java: `settlePlan` 里 `path.visit(position -> { … grid.specialCables.get(at) … })`
    pub(super) fn collect_special_hits(
        &mut self,
        cables: &LinkedMap<Position, Element>,
    ) -> Result<(), GridError> {
        self.hits.clear();
        if cables.is_empty() {
            return Ok(());
        }
        for (index, delivery) in self.round.deliveries().iter().enumerate() {
            let Some(&(start, _)) = self.ranges.get(delivery.domain as usize) else {
                continue;
            };
            let row = self.table_rows[(start + delivery.entry) as usize];
            // 直连的输送没有路径。
            let Some((origin, vertex)) = self.table.via(row, delivery.receiver) else {
                continue;
            };
            let Some(routes) = self
                .origin_routes
                .get(origin as usize)
                .and_then(Option::as_ref)
            else {
                continue;
            };
            let path = routes.path(vertex).map_err(GridError::of)?;
            let hits = &mut self.hits;
            let visited = path.visit(|at| {
                if cables.contains_key(&at) {
                    hits.push(SpecialHit {
                        delivery: index as u32,
                        at,
                    });
                }
            });
            visited.map_err(GridError::of)?;
        }
        Ok(())
    }

    /// 0.1.10.22（G5）/ 0.1.11.34（W5）：提交之前看每笔输送路径上的保护线。路径上第一根被这个包
    /// 超过额定电压的保护线立即断开；经过一根已经断开的保护线（这个 tick 早些时候断的，拓扑下个
    /// tick 开始才跟上）的输送也一样。只要有一笔这样的输送，整个窗口这个 tick 什么都不过，返回 `true`。
    /// Java: `settlePlan` 的 `voltageTrips` / `throughOpenGuard` 和 “protectionHolds++; return true;”
    pub(super) fn held_by_protection(
        &mut self,
        world: &mut dyn SettleWorld,
        specials: &mut Specials<'_>,
        now: i64,
    ) -> bool {
        self.trips.clear();
        let mut through_open = false;
        let (mut current, mut guarded) = (u32::MAX, false);
        for hit in &self.hits {
            if hit.delivery != current {
                current = hit.delivery;
                guarded = false;
            }
            if guarded {
                continue;
            }
            let voltage = self.round.deliveries()[hit.delivery as usize].voltage;
            let Some(open) = world
                .special(hit.at)
                .and_then(|cable| cable.relay().map(|relay| !relay.conducts()))
            else {
                continue;
            };
            if open {
                guarded = true;
                through_open = true;
                continue;
            }
            // 线路电压最多每秒重新看一次；到时候了才去读旁边的线缆。
            let due = world
                .special(hit.at)
                .is_some_and(|cable| cable.line_voltage_due(now));
            let limit = if due {
                world.line_limit(hit.at)
            } else {
                i64::MAX
            };
            let exceeded = world
                .special(hit.at)
                .is_some_and(|cable| cable.voltage_exceeded(voltage, now, || limit));
            if exceeded {
                if !self.trips.contains(&hit.at) {
                    self.trips.push(hit.at);
                }
                guarded = true;
            }
        }
        if self.trips.is_empty() && !through_open {
            return false;
        }
        for &at in &self.trips {
            let report = world
                .special(at)
                .and_then(|cable| cable.trip_for_voltage(now));
            if let Some(report) = report {
                specials.reports.push((at, report));
            }
        }
        *specials.holds += 1;
        true
    }

    /// 提交成功之后：路径上的检测线记下“这个 tick 有电流过”，保护线记下经过它的能量和包。
    /// Java: `settlePlan` 提交之后的 `detector.delivered()` 和 `guard.carry(received, voltage)`
    pub(super) fn feed_specials(&mut self, world: &mut dyn SettleWorld, now: i64) {
        for hit in &self.hits {
            let delivery = &self.round.deliveries()[hit.delivery as usize];
            if let Some(cable) = world.special(hit.at) {
                if cable.detector() {
                    cable.delivered(now);
                }
                cable.carry(now, delivery.credit.to_double(), delivery.voltage);
            }
        }
    }
}
