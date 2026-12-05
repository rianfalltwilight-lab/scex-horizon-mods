//! 过压效果在世界里的那一半：引擎排出来的 [`Effect`] 怎么变成对世界的改动。
//! Java: IndependentSiEnergy.java 的 `fuseConductors`、`stripInsulation`、`settlePlan` 里处理
//!       `receiverPlan` 的循环、`applySmallEntityBlast`、`applySmallBlockBlast`，以及 `settle` 的
//!       `finally` 里的电击；core/runtime/energy/OverloadBlastLog.java
//!
//! 分三步（锁的规矩见 `hooks.rs`：拿着锁只读世界，不写世界）：
//! 1. 拿着锁（[`EnergyGlue::collect_effects`]）：把引擎的效果取出来，对着世界核对（那个位置还是
//!    不是那种方块、那个方块实体），核对不过的让拓扑重新观察；把要用到的登记表读数（剥皮之后的
//!    方块、爆炸波及的邻居里哪些是“实测过”的线缆）都查好，变成 [`EffectJob`]。
//! 2. 放开锁（[`apply_effects`]）：经 [`EffectWorld`] 改世界。拿掉方块会派发 `block_changed` /
//!    `neighbor_notify`，它们要胶水的锁。
//! 3. 再拿锁（[`EnergyGlue::finish_effects`]）：爆炸波及的邻居立刻从电网里拿掉，没做成的位置让
//!    拓扑重新观察，把爆炸记进 [`OverloadBlastLog`]。
//!
//! 逻辑都在这个文件里，用替身的 [`EffectWorld`] 测；Horizon 的实现（`effect_host.rs`）只过了编译。
//!
//! 没搬：粒子（`ParticleOptions` 要注册时发的 `ParticleKey`）、进度（`MioAchievements`）、告警
//! （`GridAlarms`）、熔断时留下脚手架 / 泡沫墙（`ICableBlock.meltDrops`，随线缆方块在阶段 3.1 做）、
//! `IOverloadHandler` / `IExplosionPowerOverride`。

use std::collections::VecDeque;

use mod_api::{EntityRef, LevelRef};

use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::independent_si_energy::Effect;
use crate::ids::sounds::CABLE_BREAK;

use super::glue::EnergyGlue;
use super::levels::LevelId;
use super::small_blast_field::SmallBlastField;
use super::world::WorldReads;

/// 电击的伤害类型。Java: `level.damageSources().lightningBolt()`
pub const SHOCK_DAMAGE_TYPE: &str = "minecraft:lightning_bolt";
/// 爆炸的伤害类型。Java: `level.damageSources().explosion(null, null)`
pub const BLAST_DAMAGE_TYPE: &str = "minecraft:explosion";
/// 受电端爆炸的声音、音量、音高。
// Java: IndependentSiEnergy.java settlePlan `level.playSound(null, at, SoundEvents.GENERIC_EXPLODE.value(),
//       SoundSource.BLOCKS, 1.2F, 1.0F)`
pub const BLAST_SOUND: (&str, f32, f32) = ("minecraft:entity.generic.explode", 1.2, 1.0);
/// 导线熔断 / 绝缘烧掉的声音的音量和音高。
// Java: fuseConductors `level.playSound(null, at, cableBreakSound, SoundSource.BLOCKS, 1.0F, 1.0F)`；
//       AbstractWireBlockEntity.spawnBurnoutEffects 相同
pub const BURN_SOUND: (&str, f32, f32) = (CABLE_BREAK, 1.0, 1.0);
/// 爆炸伤到的实体的查询范围：爆心 ± 6.5 格。
// Java: applySmallEntityBlast `new AABB(origin.x - 6.5, …, origin.x + 6.5, …)`
pub const BLAST_ENTITY_REACH: f64 = 6.5;
/// 每点伤害推开实体的速度。
// Java: applySmallEntityBlast `direction.scale(damage * 0.021875)`
pub const BLAST_PUSH_PER_DAMAGE: f64 = 0.021875;
/// 波及的邻居方块的爆炸抗性上限（含）。
// Java: applySmallBlockBlast `resistance < 0 || resistance > 1.0F` → 不动
pub const BLAST_RESISTANCE_LIMIT: f32 = 1.0;
/// 波及的邻居方块的掉落物，每个按 3/4 的概率留下。
// Java: applySmallBlockBlast `if (blockDropRandom.nextInt(4) != 0) popResource(…)`
pub const BLAST_DROP_ODDS: u32 = 4;
/// 记多少次爆炸。Java: OverloadBlastLog.LIMIT
pub const BLAST_LOG_LIMIT: usize = 64;

/// 一件核对过、要对世界做的事。
#[derive(Clone, Debug, PartialEq)]
pub enum EffectJob {
    /// 拿掉熔断的导线。
    Melt {
        level: LevelRef,
        id: LevelId,
        at: Position,
    },
    /// 把线缆换成少一层绝缘的那种（方块 id `bare`）；剥到裸线时颜色清掉。
    Strip {
        level: LevelRef,
        id: LevelId,
        at: Position,
        bare: String,
        clear_color: bool,
    },
    /// 受电端爆炸。`measured` 的第 n 位：第 n 个波及的邻居（[`blast_neighbours`] 的次序）是
    /// “实测过”的线缆。`time` 是世界时间（记进爆炸记录）。
    Explode {
        level: LevelRef,
        id: LevelId,
        at: Position,
        measured: u32,
        time: i64,
    },
    /// 电击一个实体。
    Shock { entity: EntityRef, damage: i32 },
}

/// 波及的邻居方块：能不能被拿掉。`None`（[`EffectWorld::blast_target`]）是空气或者没加载。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlastTarget {
    /// Java: `state.getBlock().getExplosionResistance()`
    pub resistance: f32,
    /// 挖得动。Java: `state.getDestroySpeed(level, at) >= 0`
    pub breakable: bool,
}

/// 过压效果要对世界做的读写。实现里每个方法是一两行 Horizon API（`effect_host.rs`）。
pub trait EffectWorld {
    /// 拿掉 `at` 的方块，不掉落。Java: `level.removeBlock(at, false)`
    fn remove_block(&mut self, level: LevelRef, at: [i32; 3]) -> bool;
    /// 拿掉 `at` 的方块；它的掉落物（游戏规则不让掉就没有）每个问一次 `keep`，答 true 的掉在原地。
    /// Java: `Block.getDrops(…)` + `level.removeBlock(at, false)` + `Block.popResource(level, at, drop)`
    fn remove_with_drops(
        &mut self,
        level: LevelRef,
        at: [i32; 3],
        keep: &mut dyn FnMut() -> bool,
    ) -> bool;
    /// 把 `at` 的线缆换成方块 `bare`，方块状态的属性和存档数据照搬（`clear_color` 时去掉颜色）。
    /// Java: `mio_icif_wire.changeInsulation(replacement)`
    fn strip(&mut self, level: LevelRef, at: [i32; 3], bare: &str, clear_color: bool) -> bool;
    /// `at` 挡不挡爆炸（不是空气，或者没加载）。
    /// Java: `chunk == null || !chunk.getBlockState(pos).isAir()`
    fn blocks_blast(&mut self, level: LevelRef, at: [i32; 3]) -> bool;
    /// `at` 的方块的爆炸抗性和挖不挖得动；空气或者没加载是 `None`。
    fn blast_target(&mut self, level: LevelRef, at: [i32; 3]) -> Option<BlastTarget>;
    /// 盒子里活着的、不是旁观者的活物和它们的位置。
    fn living_in(
        &mut self,
        level: LevelRef,
        min: [f64; 3],
        max: [f64; 3],
        out: &mut Vec<(EntityRef, [f64; 3])>,
    );
    /// 伤害一个活着的实体；它受了伤返回 true。Java: `entity.isAlive() && entity.hurt(source, amount)`
    fn hurt(&mut self, entity: EntityRef, damage_type: &str, amount: f32) -> bool;
    /// 给实体的速度加上 `push`。Java: `entity.setDeltaMovement(entity.getDeltaMovement().add(push))`
    fn push(&mut self, entity: EntityRef, push: [f64; 3]);
    fn play_sound(&mut self, level: LevelRef, sound: &str, at: [f64; 3], volume: f32, pitch: f32);
}

/// 爆炸波及的 18 个邻居：面邻居和棱邻居（距离的平方是 1 或 2），按 Java 的三重循环的次序。
// Java: applySmallBlockBlast `for dx, dy, dz in -1..=1 { if (d2 == 0 || d2 > 2) continue; … }`
pub fn blast_neighbours(center: Position) -> impl Iterator<Item = Position> {
    (-1..=1).flat_map(move |dx| {
        (-1..=1).flat_map(move |dy| {
            (-1..=1).filter_map(move |dz| {
                let squared = dx * dx + dy * dy + dz * dz;
                (squared == 1 || squared == 2)
                    .then(|| Position::new(center.x + dx, center.y + dy, center.z + dz))
            })
        })
    })
}

/// 决定掉落物留不留的随机数（splitmix64）。Java 用 `SplittableRandom(selectionSeed ^ …)`，序列
/// 不一样；规则（每个掉落物 3/4 留下）一样。
#[derive(Clone, Copy, Debug)]
pub struct DropRandom(u64);

impl Default for DropRandom {
    fn default() -> Self {
        // Java: `new SplittableRandom(selectionSeed ^ 0x5343455844524f50L)` 的那个常数。
        Self(0x5343_4558_4452_4f50)
    }
}

impl DropRandom {
    /// `[0, bound)` 里的一个数。
    pub fn next_below(&mut self, bound: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        ((mixed >> 32) as u32) % bound.max(1)
    }
}

/// 一次过压爆炸。Java: `OverloadBlastLog.Blast`（维度记成 [`LevelId`]，不是名字）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blast {
    pub level: LevelId,
    pub at: Position,
    pub game_time: i64,
}

/// 最近的过压爆炸（反应堆事故审计要读）。Java: `OverloadBlastLog`
#[derive(Clone, Debug, Default)]
pub struct OverloadBlastLog {
    blasts: VecDeque<Blast>,
}

impl OverloadBlastLog {
    /// Java: `record(dimension, x, y, z, gameTime)`：满了就丢掉最早的一条。
    pub fn record(&mut self, blast: Blast) {
        if self.blasts.len() == BLAST_LOG_LIMIT {
            self.blasts.pop_front();
        }
        self.blasts.push_back(blast);
    }

    /// `level` 里离 `at` 不超过 `radius` 格、不早于 `since` 的爆炸。Java: `near(…)`
    pub fn near(
        &self,
        level: LevelId,
        at: Position,
        radius: i32,
        since: i64,
    ) -> impl Iterator<Item = &Blast> {
        let reach = i64::from(radius) * i64::from(radius);
        self.blasts.iter().filter(move |blast| {
            let offset = [blast.at.x - at.x, blast.at.y - at.y, blast.at.z - at.z];
            let squared: i64 = offset.iter().map(|&axis| i64::from(axis).pow(2)).sum();
            blast.level == level && blast.game_time >= since && squared <= reach
        })
    }

    pub fn len(&self) -> usize {
        self.blasts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blasts.is_empty()
    }

    /// Java: `clear()`
    pub fn clear(&mut self) {
        self.blasts.clear();
    }
}

/// 一批效果和做完之后的结果。从胶水里取出来（放开锁）、做完再还回去，缓冲重复使用。
#[derive(Debug, Default)]
pub struct EffectBatch {
    pub jobs: Vec<EffectJob>,
    /// 效果拿掉的方块（爆炸波及的邻居）：要立刻从电网里拿掉。
    pub removed: Vec<(LevelId, Position)>,
    /// 没做成的效果：让拓扑重新观察这些位置。
    pub resync: Vec<(LevelRef, Position)>,
    pub blasts: Vec<Blast>,
    pub random: DropRandom,
    living: Vec<(EntityRef, [f64; 3])>,
}

impl EffectBatch {
    fn reset(&mut self) {
        self.jobs.clear();
        self.removed.clear();
        self.resync.clear();
        self.blasts.clear();
    }
}

fn pos(at: Position) -> [i32; 3] {
    [at.x, at.y, at.z]
}

fn center(at: Position) -> [f64; 3] {
    [
        f64::from(at.x) + 0.5,
        f64::from(at.y) + 0.5,
        f64::from(at.z) + 0.5,
    ]
}

/// 把一批效果做到世界上。**不要拿着胶水的锁调用。**
pub fn apply_effects(world: &mut dyn EffectWorld, batch: &mut EffectBatch) {
    let jobs = std::mem::take(&mut batch.jobs);
    for job in &jobs {
        match job {
            // Java: `fuseConductors`
            EffectJob::Melt { level, at, .. } => {
                if world.remove_block(*level, pos(*at)) {
                    let (sound, volume, pitch) = BURN_SOUND;
                    world.play_sound(*level, sound, center(*at), volume, pitch);
                } else {
                    batch.resync.push((*level, *at));
                }
            }
            // Java: `stripInsulation` → `mio_icif_wire.removeInsulation()`
            EffectJob::Strip {
                level,
                at,
                bare,
                clear_color,
                ..
            } => {
                if world.strip(*level, pos(*at), bare, *clear_color) {
                    let (sound, volume, pitch) = BURN_SOUND;
                    world.play_sound(*level, sound, center(*at), volume, pitch);
                } else {
                    batch.resync.push((*level, *at));
                }
            }
            EffectJob::Explode {
                level,
                id,
                at,
                measured,
                time,
            } => explode(world, batch, *level, *id, *at, *measured, *time),
            // Java: `if (entity.isAlive()) entity.hurt(level.damageSources().lightningBolt(), damage)`
            EffectJob::Shock { entity, damage } => {
                world.hurt(*entity, SHOCK_DAMAGE_TYPE, *damage as f32);
            }
        }
    }
    batch.jobs = jobs;
}

/// 受电端爆炸：拿掉方块，伤到并推开附近的活物，带走旁边不结实的方块。
/// Java: `settlePlan` 里 `if (level.removeBlock(at, false)) { … }` 的那一段
fn explode(
    world: &mut dyn EffectWorld,
    batch: &mut EffectBatch,
    level: LevelRef,
    id: LevelId,
    at: Position,
    measured: u32,
    time: i64,
) {
    if !world.remove_block(level, pos(at)) {
        batch.resync.push((level, at));
        return;
    }
    let origin = center(at);
    let (sound, volume, pitch) = BLAST_SOUND;
    world.play_sound(level, sound, origin, volume, pitch);
    // Java: `applySmallEntityBlast`：先量伤害场（旁边的玻璃这时还在、还挡着），再拿掉邻居方块。
    let mut living = std::mem::take(&mut batch.living);
    living.clear();
    let min = origin.map(|axis| axis - BLAST_ENTITY_REACH);
    let max = origin.map(|axis| axis + BLAST_ENTITY_REACH);
    world.living_in(level, min, max, &mut living);
    if !living.is_empty()
        && let Ok(field) =
            SmallBlastField::new(origin, |x, y, z| world.blocks_blast(level, [x, y, z]))
    {
        for &(entity, feet) in &living {
            let damage = field.damage_at(feet).unwrap_or(0);
            if damage == 0 || !world.hurt(entity, BLAST_DAMAGE_TYPE, damage as f32) {
                continue;
            }
            // Java: `entity.position().subtract(origin).normalize()`（长度不到 1e-4 时是零向量）
            let offset = [
                feet[0] - origin[0],
                feet[1] - origin[1],
                feet[2] - origin[2],
            ];
            let length = offset.iter().map(|axis| axis * axis).sum::<f64>().sqrt();
            if length >= 1.0e-4 {
                let scale = f64::from(damage) * BLAST_PUSH_PER_DAMAGE / length;
                world.push(entity, offset.map(|axis| axis * scale));
            }
        }
    }
    batch.living = living;
    // Java: `applySmallBlockBlast`
    let random = &mut batch.random;
    for (index, next) in blast_neighbours(at).enumerate() {
        let Some(target) = world.blast_target(level, pos(next)) else {
            continue;
        };
        if !target.breakable {
            continue;
        }
        let weak = target.resistance.is_finite()
            && (0.0..=BLAST_RESISTANCE_LIMIT).contains(&target.resistance);
        if measured & (1 << index) == 0 && !weak {
            continue;
        }
        let mut keep = || random.next_below(BLAST_DROP_ODDS) != 0;
        if world.remove_with_drops(level, pos(next), &mut keep) {
            batch.removed.push((id, next));
        }
    }
    batch.blasts.push(Blast {
        level: id,
        at,
        game_time: time,
    });
}

/// 胶水里和过压效果有关的状态。
#[derive(Debug, Default)]
pub struct EffectQueue {
    /// 一次引擎调用里 [`WorldReads::living_in`] 给过的实体：引擎拿到的句柄是下标 + 1。
    pub(super) entities: Vec<EntityRef>,
    raw: Vec<Effect>,
    batch: EffectBatch,
    /// 上一批做完之后还回来的缓冲。
    spare: Option<EffectBatch>,
    pub(super) log: OverloadBlastLog,
}

impl EffectQueue {
    pub(super) fn clear(&mut self) {
        self.entities.clear();
        self.raw.clear();
        self.batch.reset();
    }
}

impl EnergyGlue {
    /// 一次引擎调用之后：把这个维度的引擎排出来的效果取出来，核对并变成 [`EffectJob`]。
    pub(super) fn collect_effects(&mut self, reads: &mut dyn WorldReads, level: LevelId) {
        let (Some(engine), Some(handle)) = (self.engine.as_mut(), self.levels.handle(level)) else {
            self.effects.entities.clear();
            return;
        };
        if !engine.has_effects(level) {
            self.effects.entities.clear();
            return;
        }
        let mut raw = std::mem::take(&mut self.effects.raw);
        raw.clear();
        engine.drain_effects(level, |effect| raw.push(effect));
        self.check_effects(reads, level, handle, &mut raw);
        self.effects.raw = raw;
        self.effects.entities.clear();
    }

    /// 测试用：把引擎的效果直接交给核对那一步。
    #[cfg(test)]
    pub(super) fn queue_effects_for_test(
        &mut self,
        reads: &mut dyn WorldReads,
        level: LevelId,
        effects: &[Effect],
    ) {
        let handle = self.levels.handle(level).unwrap();
        self.check_effects(reads, level, handle, &mut effects.to_vec());
    }

    /// 对着世界核对引擎的效果，变成 [`EffectJob`]；核对不过的记进 `resync`。
    fn check_effects(
        &mut self,
        reads: &mut dyn WorldReads,
        level: LevelId,
        handle: LevelRef,
        raw: &mut Vec<Effect>,
    ) {
        let time = reads.game_time(handle);
        for effect in raw.drain(..) {
            let nodes = &mut self.nodes;
            let job = match effect {
                // Java: `BuiltInRegistries.BLOCK.getKey(chunk.getBlockState(at).getBlock()).equals(fuse.getValue())`
                Effect::Melt { at, block } => {
                    let same = reads.node_block(handle, pos(at), nodes) == Some(block);
                    same.then_some(EffectJob::Melt {
                        level: handle,
                        id: level,
                        at,
                    })
                }
                Effect::Strip { at, block } => {
                    let same = reads.node_block(handle, pos(at), nodes) == Some(block);
                    let bare = nodes.bare_counterpart(block).filter(|_| same);
                    bare.and_then(|bare| {
                        Some(EffectJob::Strip {
                            level: handle,
                            id: level,
                            at,
                            bare: nodes.name(bare)?.to_owned(),
                            clear_color: nodes.profile(bare)?.insulation_layers == 0,
                        })
                    })
                }
                // Java: `chunk.getBlockEntity(at) != sink.tile || !state.equals(sink.state)` → 不炸
                Effect::Explode {
                    at, block, tile, ..
                } => {
                    let same = reads.node_block(handle, pos(at), nodes) == Some(block)
                        && reads.tile(handle, pos(at)) == Some(tile);
                    let mut measured = 0u32;
                    if same {
                        for (index, next) in blast_neighbours(at).enumerate() {
                            let known = reads
                                .node_block(handle, pos(next), nodes)
                                .and_then(|block| nodes.profile(block));
                            if known.is_some_and(|profile| profile.measured_blast) {
                                measured |= 1 << index;
                            }
                        }
                    }
                    same.then_some(EffectJob::Explode {
                        level: handle,
                        id: level,
                        at,
                        measured,
                        time,
                    })
                }
                Effect::Shock { entity, damage } => {
                    let known = (entity as usize)
                        .checked_sub(1)
                        .and_then(|index| self.effects.entities.get(index));
                    known.map(|&entity| EffectJob::Shock { entity, damage })
                }
            };
            match (job, effect) {
                (Some(job), _) => self.effects.batch.jobs.push(job),
                // 核对不过（方块已经换了）：引擎已经把这个位置忘了，让拓扑重新看一次。
                (
                    None,
                    Effect::Melt { at, .. } | Effect::Strip { at, .. } | Effect::Explode { at, .. },
                ) => {
                    self.effects.batch.resync.push((handle, at));
                }
                (None, Effect::Shock { .. }) => {}
            }
        }
    }

    /// 有没有等着做到世界上的效果。
    pub fn has_effect_jobs(&self) -> bool {
        !self.effects.batch.jobs.is_empty() || !self.effects.batch.resync.is_empty()
    }

    /// 取走等着做的效果（放开锁之后交给 [`apply_effects`]）。
    pub fn take_effect_jobs(&mut self) -> EffectBatch {
        let next = self.effects.spare.take().unwrap_or_default();
        std::mem::replace(&mut self.effects.batch, next)
    }

    /// 做完了：波及的方块从电网里拿掉，没做成的位置重新观察，爆炸记下来；把缓冲还回来。
    pub fn finish_effects(&mut self, reads: &mut dyn WorldReads, mut batch: EffectBatch) {
        for &blast in &batch.blasts {
            self.effects.log.record(blast);
        }
        // 同一个维度的位置一起交给引擎。
        batch
            .removed
            .sort_unstable_by_key(|&(level, at)| (level, at));
        let mut gone: Vec<Position> = Vec::new();
        let mut start = 0;
        while start < batch.removed.len() {
            let level = batch.removed[start].0;
            gone.clear();
            while start < batch.removed.len() && batch.removed[start].0 == level {
                gone.push(batch.removed[start].1);
                start += 1;
            }
            if let Some((engine, mut view)) = self.parts(reads) {
                engine.effects_removed(&mut view, level, &gone);
            }
        }
        for &(handle, at) in &batch.resync {
            self.changed(reads, handle, pos(at));
        }
        // 这一批的随机数状态接着用。
        self.effects.batch.random = batch.random;
        batch.reset();
        self.effects.spare = Some(batch);
    }

    /// 最近的过压爆炸。Java: `OverloadBlastLog.near`
    pub fn blast_log(&self) -> &OverloadBlastLog {
        &self.effects.log
    }
}
