//! 过压效果在电网里的那一半：每种导线的上限、每个岛的最低上限、计划好的效果和等世界去做的事。
//! Java: IndependentSiEnergy.java 的 `IslandFacts` / `islandFacts`、`conductorTypes`、
//!       `effectEndpoints` / `effectPauseFrame`、`fuseConductors` / `stripInsulation` /
//!       `settlePlan` 提交之后处理 `receiverPlan` 的那一段里**改电网自己状态**的部分、`shocks`
//!
//! 一笔输送的“电压”是源为它发的包（见 `FairShareDistributor.Delivery.voltage`）。提交成功之后：
//! - 包大于路径上某根导线的导体击穿上限：那根导线熔断（方块被拿掉）；
//! - 包大于某根导线的绝缘击穿上限：烧掉一层绝缘（换成少一层的方块）；
//! - 包大于某根导线的绝缘吸收值：导线 1.5 格内的活物受电击，一次结算结束时一起算伤害；
//! - 包大于受电端的包上限，而且路径上没有比它更弱的导线：受电端爆炸。
//!
//! # 和 Java 的差别
//!
//! Java 的引擎当场改世界（`level.removeBlock`、`entity.hurt`）。这里引擎不碰世界：它当场改自己的
//! 索引（熔掉的导线、炸掉的端点立刻从路由里拿掉，和 Java 一样），世界那一半排进 [`Effect`] 队列，
//! 由适配层在这次引擎调用返回、放开锁之后去做（`platform/energy/effects.rs`）。所以：
//! - 引擎假定世界那一半会成功。适配层发现做不成（方块已经换了）时要让拓扑重新观察那个位置。
//! - 爆炸波及的邻居方块由适配层算，拿掉之后再告诉引擎（[`WorldGrid::forget_positions`]）；
//!   Java 是在同一次结算里拿掉的，这里晚到这次引擎调用结束。
//! - `IOverloadHandler` / `IExplosionPowerOverride`（附属模组可以拦下或改掉爆炸）没搬：本体没有任何
//!   方块实现它们。
//! - 每根导线的上限按方块种类问世界（[`ConductorLimits`]）。Java 每次从方块实体读，但那些值只由
//!   方块种类决定（`mio_icif_wire` 的构造参数）。换了方块的导线要等新条目发布（晚一帧）才用新的上限，
//!   Java 的路径档案当场重读。
//! - Java 的 `PathProfile`（按路径缓存）没搬，只搬了按岛的 `IslandFacts`：包不超过整个岛最低的上限
//!   时不沿路径走。超过的输送每次沿路径现查。
//! - 线缆“通电”的显示状态（`IEnergyConductor.onEnergyPass`）、计量、`GridAlarms`、进度
//!   （`MioAchievements`）没搬。

use crate::core::runtime::energy::engine::conductor_registry::{IslandRef, Position};
use crate::core::runtime::energy::engine::hash::{FastMap, FastSet};
use crate::core::runtime::energy::engine::shock_accumulator::ShockAccumulator;

use super::frame::affected_endpoints;
use super::{GridError, WorldGrid};

/// 一根线缆的绝缘。Java: `IEnergyConductor` 的 `getInsulationBreakdownEnergy` /
/// `getInsulationEnergyAbsorption` / `showsPower`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insulation {
    /// 包大于它就烧掉一层绝缘。
    pub breakdown: f64,
    /// 包大于它就电到旁边的活物；超出的部分是电击的能量。
    pub absorption: f64,
    /// 通电时会不会让玩家看出来（裸线）。Java: `showsPower()`
    pub shows_power: bool,
}

/// 一种导线方块的过压上限。Java: `tierFuseLimit(type)` / `EnergyNodeRegistry.fuseLimit(type)`
/// 和方块实体的 `IEnergyConductor` 那一面
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConductorLimits {
    /// 导体击穿上限（EU / 包）：包大于它导线就熔断。没有上限是 `None`。
    pub fuse: Option<i64>,
    /// 方块实体是 `IEnergyConductor` 才有；特殊导线、无线节点没有。
    pub insulation: Option<Insulation>,
}

impl ConductorLimits {
    /// 没有任何上限的导线。
    pub const NONE: Self = Self {
        fuse: None,
        insulation: None,
    };
}

/// 引擎要世界做的一件事。适配层在引擎调用返回之后按顺序做。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    /// 导线熔断：拿掉 `at` 的方块（只在它还是 `block` 这种方块时）。Java: `fuseConductors`
    Melt { at: Position, block: u32 },
    /// 烧掉一层绝缘。Java: `stripInsulation` → `IEnergyConductor.removeInsulation()`
    Strip { at: Position, block: u32 },
    /// 受电端爆炸（只在那里还是同一个方块实体时）。`voltage` 是炸掉它的包。
    /// Java: `settlePlan` 里处理 `receiverPlan` 的循环
    Explode {
        at: Position,
        block: u32,
        tile: u64,
        voltage: f64,
    },
    /// 电击：`entity` 是世界在 `living_in` 里给的句柄。Java: `settle` 的 `finally` 里的
    /// `entity.hurt(level.damageSources().lightningBolt(), damage)`
    Shock { entity: u64, damage: i32 },
}

/// 过压效果的计数。Java: `fusedWires`、`destroyedReceivers`、`quietIslandDeliveries`、`pathSlowVisits`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectCounters {
    pub fused_wires: u64,
    pub stripped_wires: u64,
    pub destroyed_receivers: u64,
    /// 不用沿路径走的输送（包不超过整个岛最低的上限）。
    pub quiet_deliveries: u64,
    /// 沿路径逐根看的输送。
    pub path_visits: u64,
}

/// 一个导线岛的最低上限。Java: `IslandFacts`（`plain` 没搬：特殊导线另有一套，见 `settle/special.rs`）
#[derive(Clone, Copy, Debug)]
pub(super) struct IslandFacts {
    /// 岛里最低的导体击穿上限和绝缘击穿上限（没有是正无穷）。
    pub(super) weakest: f64,
    /// 岛里最低的绝缘吸收值（没有是正无穷）。
    pub(super) min_absorption: f64,
    /// 岛里所有导线的电击范围合起来的盒子（每根导线的中心 ± 1.5 格）。
    pub(super) shock_min: [f64; 3],
    pub(super) shock_max: [f64; 3],
    /// 第几次结算时看过“盒子里有没有活物”，和结果。
    pub(super) living_serial: u64,
    pub(super) living: bool,
}

/// 过压效果在一张电网里的状态。
#[derive(Debug, Default)]
pub(super) struct EffectState {
    /// 每根已发布的导线是哪种方块。Java: `conductorTypes`
    pub(super) kinds: FastMap<Position, u32>,
    /// Java: `islandFacts`
    pub(super) facts: FastMap<IslandRef, IslandFacts>,
    /// 有拓扑改动：下次结算前把已经结束的岛的条目清掉。
    pub(super) facts_stale: bool,
    /// 等适配层取走的效果。
    pub(super) queue: Vec<Effect>,
    /// 一次结算里收集的电击。键是（源，汇）。Java: `shocks`
    pub(super) shocks: ShockAccumulator<(Position, Position), u64>,
    /// 效果附近的端点，下一帧的 END 暂停它们。Java: `effectEndpoints`
    pub(super) endpoints: FastSet<Position>,
    /// 哪一帧的 END 暂停 `endpoints`；没有是 -1。Java: `effectPauseFrame`
    pub(super) pause_frame: i64,
    pub(super) counters: EffectCounters,
    /// 结算的序号（“盒子里有没有活物”每次结算每个岛只问一次）。
    pub(super) serial: u64,
    /// 一个窗口计划的效果，等放开导线快照之后由 [`WorldGrid::apply_planned_effects`] 处理。
    /// Java: `fusePlan`、`stripPlan`、`receiverPlan`
    pub(super) fuse_plan: Vec<(Position, u32)>,
    pub(super) strip_plan: Vec<(Position, u32)>,
    pub(super) receiver_plan: Vec<(Position, f64)>,
    /// 这次结算里炸掉的端点：结算结束时丢掉它们的端口状态。
    pub(super) exploded: Vec<Position>,
}

impl EffectState {
    pub(super) fn new() -> Self {
        Self {
            pause_frame: -1,
            ..Self::default()
        }
    }

    /// 这个窗口有没有计划要改电网的效果。
    pub(super) fn planned(&self) -> bool {
        !(self.fuse_plan.is_empty() && self.strip_plan.is_empty() && self.receiver_plan.is_empty())
    }

    pub(super) fn clear(&mut self) {
        self.kinds.clear();
        self.facts.clear();
        self.queue.clear();
        self.shocks.clear();
        self.endpoints.clear();
        self.pause_frame = -1;
        self.fuse_plan.clear();
        self.strip_plan.clear();
        self.receiver_plan.clear();
        self.exploded.clear();
    }
}

impl WorldGrid {
    /// 过压效果的计数。
    pub fn effect_counters(&self) -> EffectCounters {
        self.effects.counters
    }

    /// 有没有等世界去做的效果。
    pub fn has_effects(&self) -> bool {
        !self.effects.queue.is_empty()
    }

    /// 取走等世界去做的效果，按产生的顺序。
    pub fn drain_effects(&mut self, mut sink: impl FnMut(Effect)) {
        for effect in self.effects.queue.drain(..) {
            sink(effect);
        }
    }

    /// 这些位置的方块没了（爆炸波及的邻居）：立刻从观察、发布和路由里拿掉，端点的状态一起丢。
    /// Java: `grid.apply(grid.forget(removedByEffects::contains))`
    pub fn forget_positions(&mut self, gone: &[Position]) -> Result<(), GridError> {
        if gone.is_empty() {
            return Ok(());
        }
        let mut changes = std::mem::take(&mut self.work.changes);
        changes.clear();
        self.special
            .forget_if(|at| gone.contains(&at), &mut changes);
        let forgotten = self
            .entries
            .forget_if(|at| gone.contains(at), &mut changes)
            .map_err(GridError::of)
            .and_then(|()| self.apply(&changes));
        changes.clear();
        self.work.changes = changes;
        for &at in gone {
            self.forget_port(at);
        }
        forgotten
    }

    /// 处理一个窗口计划的效果：记下附近的端点（下一帧暂停），把世界那一半排进队列，把熔掉 / 剥掉 /
    /// 炸掉的位置立刻从路由里拿掉。调用时不能借着导线快照。`now` 是现在的服务器 tick。
    /// Java: `settlePlan` 提交之后从 `effectPositions` 到 `grid.effectPauseFrame = ticks + 2` 的那一段
    pub(super) fn apply_planned_effects(&mut self, now: i64) -> Result<(), GridError> {
        if !self.effects.planned() {
            return Ok(());
        }
        let fuse = std::mem::take(&mut self.effects.fuse_plan);
        let strip = std::mem::take(&mut self.effects.strip_plan);
        let receivers = std::mem::take(&mut self.effects.receiver_plan);
        let mut positions = FastSet::default();
        positions.extend(fuse.iter().map(|&(at, _)| at));
        positions.extend(strip.iter().map(|&(at, _)| at));
        positions.extend(receivers.iter().map(|&(at, _)| at));
        // 用熔断之前的拓扑找附近的端点。
        let affected = affected_endpoints(self, &positions)?;
        self.effects.endpoints.extend(affected);
        let mut gone: Vec<Position> = Vec::with_capacity(positions.len());
        for &(at, block) in &fuse {
            self.effects.queue.push(Effect::Melt { at, block });
            self.effects.counters.fused_wires += 1;
            gone.push(at);
        }
        for &(at, block) in &strip {
            self.effects.queue.push(Effect::Strip { at, block });
            self.effects.counters.stripped_wires += 1;
            gone.push(at);
        }
        for &(at, voltage) in &receivers {
            // 已经不是已发布的端点（同一次结算里先被别的窗口炸掉了）：不再炸一次。
            let Some(element) = self.machines.get(&at).copied() else {
                continue;
            };
            self.effects.queue.push(Effect::Explode {
                at,
                block: element.block,
                tile: element.tile,
                voltage,
            });
            self.effects.counters.destroyed_receivers += 1;
            self.effects.exploded.push(at);
            gone.push(at);
        }
        // 0.1.10.7：熔掉或剥掉一根导线，经过它的每条路径的上限都变了。
        if !fuse.is_empty() || !strip.is_empty() {
            self.effects.facts.clear();
        }
        let (mut fuse, mut strip, mut receivers) = (fuse, strip, receivers);
        fuse.clear();
        strip.clear();
        receivers.clear();
        self.effects.fuse_plan = fuse;
        self.effects.strip_plan = strip;
        self.effects.receiver_plan = receivers;
        // 端点的端口状态留到结算结束再丢（这次结算的端口表还指着它的 cell）。
        let mut changes = std::mem::take(&mut self.work.changes);
        changes.clear();
        self.special
            .forget_if(|at| gone.contains(&at), &mut changes);
        let forgotten = self
            .entries
            .forget_if(|at| gone.contains(at), &mut changes)
            .map_err(GridError::of)
            .and_then(|()| self.apply(&changes));
        changes.clear();
        self.work.changes = changes;
        // 爆炸发生在 START 补结算里时，暂停也排到下一帧的 END。
        self.effects.pause_frame = now + 2;
        forgotten
    }

    /// 一次结算结束：丢掉炸掉的端点的状态（它们没对账的进出随方块一起没了），把收集的电击算成伤害
    /// 排进队列。出错的结算也要调用（Java 在 `finally` 里做）。
    pub(super) fn finish_effects(&mut self) {
        let mut exploded = std::mem::take(&mut self.effects.exploded);
        for at in exploded.drain(..) {
            self.forget_port(at);
        }
        self.effects.exploded = exploded;
        let EffectState { shocks, queue, .. } = &mut self.effects;
        shocks.apply(|entity, damage| queue.push(Effect::Shock { entity, damage }));
    }
}
