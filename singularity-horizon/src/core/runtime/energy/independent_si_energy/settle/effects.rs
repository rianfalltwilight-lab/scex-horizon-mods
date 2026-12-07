//! 一个窗口提交之后：沿每笔输送的路径找过压效果（熔线、剥绝缘、电击、受电端爆炸）。
//! Java: IndependentSiEnergy.java `settlePlan` 里“Trace each delivery along its path”的那个循环
//!       （`fusePlan`、`stripPlan`、`shockPlan`、`receiverPlan`、`weakestMeasuredLimit`）、
//!       `islandFacts`、`livingNear`、`collectShockDamage`
//!
//! 这里只做计划：结果记进 [`EffectState`]，改电网和排世界效果在 `effects.rs` 的
//! `apply_planned_effects`（要等调用方放开导线快照）。和 Java 的差别见 `effects.rs` 开头。
//!
//! Java 在提交**之前**做这一步，并且拿它的合计和分配结果对一次账；这里放在提交之后（它没有副作用，
//! 被保护线拦下、没提交的窗口本来就不产生任何效果），对账那一步没搬。
//! 保护线拦下的输送（`guarded`）在这里不用再看：只要有一笔输送被拦，整个窗口就不提交。

use crate::core::runtime::energy::engine::conductor_registry::{Path, Position};
use crate::core::runtime::energy::engine::energy_mode::OverloadSwitches;
use crate::core::runtime::energy::engine::fair_share::Delivery;
use crate::core::runtime::energy::engine::hash::FastMap;

use super::super::effects::{EffectState, IslandFacts};
use super::super::window::Window;
use super::{GridError, Pass, SettleWorld, Workspace};

/// 导线的电击范围：中心 ± 1.5 格。
// Java: IndependentSiEnergy.java collectShockDamage `new AABB(origin.x - 1.5, …, origin.x + 1.5, …)`
const SHOCK_REACH: f64 = 1.5;

/// 一个窗口的过压效果用到的缓冲，跨 tick 重复使用。
#[derive(Debug, Default)]
pub(super) struct Scratch {
    /// （源，汇，导线）→ 包超过那根导线吸收值的部分。Java: `shockPlan`
    shock_plan: FastMap<(Position, Position, Position), f64>,
    shock_list: Vec<(Position, Position, Position, f64)>,
    entities: Vec<u64>,
}

/// `at` 这根导线的电击范围。
fn shock_box(at: Position) -> ([f64; 3], [f64; 3]) {
    let center = [
        f64::from(at.x) + 0.5,
        f64::from(at.y) + 0.5,
        f64::from(at.z) + 0.5,
    ];
    (
        center.map(|axis| axis - SHOCK_REACH),
        center.map(|axis| axis + SHOCK_REACH),
    )
}

/// 记一个计划（同一个位置只记一次）。
fn plan(list: &mut Vec<(Position, u32)>, at: Position, block: u32) {
    if !list.iter().any(|&(known, _)| known == at) {
        list.push((at, block));
    }
}

impl Workspace {
    /// 一笔输送走的路径；直连的输送没有路径。Java: `effectPaths.get(domain).get(entry)[receiver]`
    pub(super) fn delivery_path(&self, delivery: &Delivery) -> Result<Option<Path>, GridError> {
        let Some(&(start, _)) = self.ranges.get(delivery.domain as usize) else {
            return Ok(None);
        };
        let row = self.table_rows[(start + delivery.entry) as usize];
        let Some((origin, vertex)) = self.table.via(row, delivery.receiver) else {
            return Ok(None);
        };
        let Some(routes) = self
            .origin_routes
            .get(origin as usize)
            .and_then(Option::as_ref)
        else {
            return Ok(None);
        };
        routes.path(vertex).map(Some).map_err(GridError::of)
    }

    /// 提交成功之后：给这一轮的每笔输送找过压效果，记进 `fx` 的三张计划表；电击当场问世界旁边有
    /// 谁，记进 `fx.shocks`（结算结束时一起算伤害）。
    pub(super) fn trace_effects(
        &mut self,
        window: &Window,
        pass: &Pass<'_>,
        world: &mut dyn SettleWorld,
        fx: &mut EffectState,
    ) -> Result<(), GridError> {
        // 0.1.10.7：开关每个窗口读一次。
        let switches = pass.mode.switches;
        if !(switches.meltdown || switches.shock || switches.explosions) {
            return Ok(());
        }
        self.scratch.shock_plan.clear();
        for index in 0..self.round.deliveries().len() {
            let delivery = self.round.deliveries()[index];
            let (_, source) = self.source_port(window, delivery.source as usize);
            let sink = self.ports[self.window_sinks[delivery.receiver as usize] as usize];
            // 效果按源在这条路径上推的包算，不是按源的等级：不满一包的输送电压更低。
            // 0.1.10.11：调试电源（创造发电机）的包不引起任何过压效果。
            let voltage = if source.spec.overload_free {
                0.0
            } else {
                delivery.voltage
            };
            // 路径上最低的导体击穿上限和绝缘击穿上限。包超过它时受电端不炸（线先断）；
            // 这一条不看 `enetCableMeltdown` 开关。直连的输送没有导线。
            let mut weakest = f64::INFINITY;
            if let Some(path) = self.delivery_path(&delivery)? {
                let route = (source.at, sink.at);
                weakest = self.trace_path(&path, voltage, route, switches, world, fx)?;
            }
            let limit = sink.spec.packet_limit;
            if switches.explosions && limit > 0 && voltage <= weakest && voltage > limit as f64 {
                // Java: `receiverPlan.merge(sink, deliveryVoltage, Math::max)`
                match fx.receiver_plan.iter_mut().find(|(at, _)| *at == sink.at) {
                    Some(slot) => slot.1 = slot.1.max(voltage),
                    None => fx.receiver_plan.push((sink.at, voltage)),
                }
            }
        }
        // Java: `stripPlan.keySet().removeAll(fusePlan.keySet())`
        let fuse = &fx.fuse_plan;
        fx.strip_plan
            .retain(|(at, _)| !fuse.iter().any(|(melted, _)| melted == at));
        self.collect_shocks(world, fx);
        Ok(())
    }

    /// 一笔过导线的输送：返回路径上最低的击穿上限，顺带把熔断、剥皮、电击记下来。
    fn trace_path(
        &mut self,
        path: &Path,
        voltage: f64,
        route: (Position, Position),
        switches: OverloadSwitches,
        world: &mut dyn SettleWorld,
        fx: &mut EffectState,
    ) -> Result<f64, GridError> {
        let island = path.island().map_err(GridError::of)?;
        let facts = match fx.facts.get(&island) {
            Some(facts) => *facts,
            None => {
                let facts = island_facts(path, &fx.kinds, world)?;
                fx.facts.insert(island.clone(), facts);
                facts
            }
        };
        // 0.1.11.283：包不超过整个岛最低的上限，这个岛上的任何路径都没有效果，不用沿路径走。
        let breaks = voltage > facts.weakest;
        let shocks = switches.shock && voltage > facts.min_absorption;
        if !breaks && !shocks {
            fx.counters.quiet_deliveries += 1;
            return Ok(facts.weakest);
        }
        if !breaks {
            // 0.1.10.44（P-1）：只可能电到人。岛的电击范围里一个活物都没有就不用走；每次结算每个岛
            // 只问一次。
            let living = if facts.living_serial == fx.serial {
                facts.living
            } else {
                self.scratch.entities.clear();
                world.living_in(facts.shock_min, facts.shock_max, &mut self.scratch.entities);
                let living = !self.scratch.entities.is_empty();
                if let Some(known) = fx.facts.get_mut(&island) {
                    known.living_serial = fx.serial;
                    known.living = living;
                }
                living
            };
            if !living {
                fx.counters.quiet_deliveries += 1;
                return Ok(facts.weakest);
            }
        }
        fx.counters.path_visits += 1;
        let (meltdown, shocking) = (switches.meltdown, switches.shock);
        let (mut weakest, mut unknown) = (f64::INFINITY, None);
        let shock_plan = &mut self.scratch.shock_plan;
        let (kinds, fuse_plan, strip_plan) = (&fx.kinds, &mut fx.fuse_plan, &mut fx.strip_plan);
        let visited = path.visit(|at| {
            let Some(&block) = kinds.get(&at) else {
                unknown = Some(at);
                return;
            };
            let limits = world.limits(block);
            let mut melts = false;
            if let Some(fuse) = limits.fuse {
                weakest = weakest.min(fuse as f64);
                melts = meltdown && voltage > fuse as f64;
                if melts {
                    plan(fuse_plan, at, block);
                }
            }
            if let Some(insulation) = limits.insulation {
                weakest = weakest.min(insulation.breakdown);
                if meltdown && !melts && voltage > insulation.breakdown {
                    plan(strip_plan, at, block);
                }
                if shocking && voltage > insulation.absorption {
                    // Java: `shockPlan.computeIfAbsent(route, …).merge(at, shockEnergy, Math::max)`
                    let energy = voltage - insulation.absorption;
                    let slot = shock_plan.entry((route.0, route.1, at)).or_insert(0.0);
                    *slot = slot.max(energy);
                }
            }
        });
        visited.map_err(GridError::of)?;
        match unknown {
            // Java: `throw new IllegalStateException("Published conductor has no material identity")`
            Some(at) => Err(GridError(format!(
                "Published conductor has no material identity at {at:?}"
            ))),
            None => Ok(weakest),
        }
    }

    /// 每根露出来的导线 1.5 格内的活物记一次电击。同一根导线在一个窗口里只问一次世界。
    /// Java: `collectShockDamage(level, grid, route, exposures)`
    fn collect_shocks(&mut self, world: &mut dyn SettleWorld, fx: &mut EffectState) {
        let Scratch {
            shock_plan,
            shock_list,
            entities,
        } = &mut self.scratch;
        if shock_plan.is_empty() {
            return;
        }
        shock_list.clear();
        shock_list.extend(
            shock_plan
                .drain()
                .map(|((source, sink, at), energy)| (at, source, sink, energy)),
        );
        shock_list.sort_unstable_by_key(|&(at, source, sink, _)| (at, source, sink));
        let mut asked = None;
        for &(at, source, sink, energy) in shock_list.iter() {
            if asked != Some(at) {
                asked = Some(at);
                entities.clear();
                let (min, max) = shock_box(at);
                world.living_in(min, max, entities);
            }
            for &entity in entities.iter() {
                fx.shocks.add((source, sink), entity, energy);
            }
        }
    }
}

/// 读一个岛的最低上限。Java: `islandFacts(level, grid, snapshot, path)`
fn island_facts(
    path: &Path,
    kinds: &FastMap<Position, u32>,
    world: &mut dyn SettleWorld,
) -> Result<IslandFacts, GridError> {
    let (mut weakest, mut min_absorption) = (f64::INFINITY, f64::INFINITY);
    let (mut low, mut high) = ([i32::MAX; 3], [i32::MIN; 3]);
    let mut unknown = None;
    let visited = path.visit_component(|at, _| {
        let Some(&block) = kinds.get(&at) else {
            unknown = Some(at);
            return;
        };
        let limits = world.limits(block);
        if let Some(fuse) = limits.fuse {
            weakest = weakest.min(fuse as f64);
        }
        if let Some(insulation) = limits.insulation {
            weakest = weakest.min(insulation.breakdown);
            min_absorption = min_absorption.min(insulation.absorption);
        }
        for (axis, value) in [at.x, at.y, at.z].into_iter().enumerate() {
            low[axis] = low[axis].min(value);
            high[axis] = high[axis].max(value);
        }
    });
    visited.map_err(GridError::of)?;
    if let Some(at) = unknown {
        return Err(GridError(format!(
            "Published conductor has no material identity at {at:?}"
        )));
    }
    // Java: PathProfile 的 `shockBox`：`new AABB(minX - 1.0, …, maxX + 2.0, …)`
    // （每根导线的中心 ± 1.5 格合起来）。
    Ok(IslandFacts {
        weakest,
        min_absorption,
        shock_min: low.map(|axis| f64::from(axis) - 1.0),
        shock_max: high.map(|axis| f64::from(axis) + 2.0),
        living_serial: 0,
        living: false,
    })
}
