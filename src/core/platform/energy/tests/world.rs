//! 胶水测试用的世界替身（从 `tests.rs` 拆出来的）。维度句柄、“这个位置有没有方块实体”和播出去的
//! 声音来自 `testing::FakeHost`（真的调了 Horizon 的 `LevelRef::play_sound`）；别的读写 FakeHost
//! 不支持（调用会 panic），由替身自己的表回答。

use std::collections::BTreeMap;

use mod_api::prelude::{BlockEntitiesHost, EntitiesHost};
use mod_api::testing::FakeHost;
use mod_api::{Compound, EntityRef, LevelRef, SoundSource, WorldEpoch};

use super::super::effects::{BlastTarget, EffectWorld};
use super::super::*;
use crate::core::platform::nbt;
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::topology::Chunk;

/// 测试世界里的一个活物。
pub(super) struct Mob {
    pub(super) entity: EntityRef,
    pub(super) at: [f64; 3],
    pub(super) health: f32,
    pub(super) velocity: [f64; 3],
    /// 受过的伤害：（伤害类型，数值）。
    pub(super) hits: Vec<(String, f32)>,
}

#[derive(Default)]
pub(super) struct TestWorld {
    pub(super) host: FakeHost,
    pub(super) blocks: BTreeMap<[i32; 3], &'static str>,
    pub(super) tiles: BTreeMap<[i32; 3], u64>,
    pub(super) saved: BTreeMap<[i32; 3], Compound>,
    pub(super) next_tile: u64,
    pub(super) idle_chunks: Vec<Chunk>,
    pub(super) time: i64,
    /// `block_entities` 被调用的次数（整区块扫描）。
    pub(super) scans: u32,
    /// 有红石信号的位置。
    pub(super) powered: Vec<[i32; 3]>,
    /// 活物。
    pub(super) mobs: Vec<Mob>,
    /// `living_in` 被调用的次数（Horizon 的这个读数每次都走一遍所有实体）。
    pub(super) entity_queries: u32,
    /// 不是登记方块的普通方块：（爆炸抗性，硬度，掉落物个数）。
    pub(super) terrain: BTreeMap<[i32; 3], (f32, f32, u32)>,
    /// 掉在地上的掉落物个数，按位置。
    pub(super) dropped: BTreeMap<[i32; 3], u32>,
    /// 被剥过皮的位置：（换成的方块，是不是清了颜色）。
    pub(super) stripped: Vec<([i32; 3], String, bool)>,
}

impl TestWorld {
    pub(super) fn put(&mut self, pos: [i32; 3], block: &'static str) {
        self.blocks.insert(pos, block);
        self.host.level.block_entity(pos);
        self.next_tile += 1;
        self.tiles.insert(pos, self.next_tile);
    }

    pub(super) fn clear(&mut self, pos: [i32; 3]) {
        self.blocks.remove(&pos);
        self.host.level.remove_block_entity(pos);
        self.tiles.remove(&pos);
        self.saved.remove(&pos);
    }

    pub(super) fn saved_energy(&self, pos: [i32; 3]) -> i64 {
        nbt::get_long(&self.saved[&pos], "energy")
    }

    /// 放一个 20 点生命的活物（牛）。
    pub(super) fn spawn(&mut self, at: [f64; 3]) -> usize {
        // 句柄只当身份用（FakeHost 没有实体表）。
        let entity = EntityRef::new(WorldEpoch::new(1), 100 + self.mobs.len() as u32);
        self.mobs.push(Mob {
            entity,
            at,
            health: 20.0,
            velocity: [0.0; 3],
            hits: Vec::new(),
        });
        self.mobs.len() - 1
    }

    fn mobs_in(&self, min: [f64; 3], max: [f64; 3]) -> impl Iterator<Item = &Mob> {
        // 实体当成一个点（Java 用实体的碰撞箱和盒子相交；测试里的活物离边界都远）。
        self.mobs.iter().filter(move |mob| {
            mob.health > 0.0 && (0..3).all(|axis| (min[axis]..=max[axis]).contains(&mob.at[axis]))
        })
    }
}

impl WorldReads for TestWorld {
    fn level(&mut self, name: &str) -> Option<LevelRef> {
        self.host.level(name)
    }

    fn dimension_name(&mut self, _: LevelRef) -> Option<String> {
        panic!("a vanilla dimension is known without asking the host")
    }

    fn height(&mut self, _: LevelRef) -> Option<(i32, i32)> {
        Some((-64, 384))
    }

    fn game_time(&mut self, _: LevelRef) -> i64 {
        self.time
    }

    fn ticks_blocks(&mut self, _: LevelRef, at: [i32; 3]) -> bool {
        !self.idle_chunks.contains(&(at[0] >> 4, at[2] >> 4))
    }

    fn block_entities(
        &mut self,
        _: LevelRef,
        min: [i32; 3],
        max: [i32; 3],
        out: &mut Vec<Position>,
    ) {
        self.scans += 1;
        let inside =
            |pos: &[i32; 3]| (0..3).all(|axis| (min[axis]..max[axis]).contains(&pos[axis]));
        for pos in self.tiles.keys().filter(|pos| inside(pos)) {
            if self.host.level.block_entity_at(*pos).is_some() {
                out.push(Position::new(pos[0], pos[1], pos[2]));
            }
        }
    }

    fn node_block(&mut self, _: LevelRef, at: [i32; 3], nodes: &mut NodeRegistry) -> Option<u32> {
        self.blocks.get(&at).and_then(|id| nodes.by_name(id))
    }

    fn tile(&mut self, level: LevelRef, at: [i32; 3]) -> Option<u64> {
        self.host.block_entity(level, at)?;
        self.tiles.get(&at).copied()
    }

    fn neighbor_signal(&mut self, _: LevelRef, at: [i32; 3]) -> bool {
        self.powered.contains(&at)
    }

    fn saved(&mut self, level: LevelRef, at: [i32; 3]) -> Option<Compound> {
        self.host.block_entity(level, at)?;
        Some(self.saved.get(&at).cloned().unwrap_or_default())
    }

    fn living_in(&mut self, _: LevelRef, min: [f64; 3], max: [f64; 3], out: &mut Vec<EntityRef>) {
        self.entity_queries += 1;
        out.extend(self.mobs_in(min, max).map(|mob| mob.entity));
    }
}

impl WorldWrites for TestWorld {
    fn saved_data(&mut self, level: LevelRef, at: [i32; 3]) -> Option<Compound> {
        self.host.block_entity(level, at)?;
        Some(self.saved.get(&at).cloned().unwrap_or_default())
    }

    fn merge_saved(&mut self, level: LevelRef, at: [i32; 3], patch: Compound) -> bool {
        if self.host.block_entity(level, at).is_none() {
            return false;
        }
        let saved = self.saved.entry(at).or_default();
        for (key, value) in patch {
            saved.insert(key, value);
        }
        true
    }
}

impl EffectWorld for TestWorld {
    fn remove_block(&mut self, _: LevelRef, at: [i32; 3]) -> bool {
        let known = self.blocks.contains_key(&at) || self.terrain.contains_key(&at);
        self.clear(at);
        self.terrain.remove(&at);
        known
    }

    fn remove_with_drops(
        &mut self,
        level: LevelRef,
        at: [i32; 3],
        keep: &mut dyn FnMut() -> bool,
    ) -> bool {
        // 登记的方块（线缆）掉 1 个；普通方块按表。
        let drops = self.terrain.get(&at).map_or(1, |&(_, _, drops)| drops);
        if !self.remove_block(level, at) {
            return false;
        }
        let kept = (0..drops).filter(|_| keep()).count() as u32;
        *self.dropped.entry(at).or_insert(0) += kept;
        true
    }

    fn strip(&mut self, _: LevelRef, at: [i32; 3], bare: &str, clear_color: bool) -> bool {
        if !self.blocks.contains_key(&at) {
            return false;
        }
        self.stripped.push((at, bare.to_owned(), clear_color));
        true
    }

    fn blocks_blast(&mut self, _: LevelRef, at: [i32; 3]) -> bool {
        self.blocks.contains_key(&at) || self.terrain.contains_key(&at)
    }

    fn blast_target(&mut self, _: LevelRef, at: [i32; 3]) -> Option<BlastTarget> {
        if let Some(&(resistance, hardness, _)) = self.terrain.get(&at) {
            return Some(BlastTarget {
                resistance,
                breakable: hardness >= 0.0,
            });
        }
        // 登记的方块：结实（抗性 6），挖得动。
        self.blocks.contains_key(&at).then_some(BlastTarget {
            resistance: 6.0,
            breakable: true,
        })
    }

    fn living_in(
        &mut self,
        _: LevelRef,
        min: [f64; 3],
        max: [f64; 3],
        out: &mut Vec<(EntityRef, [f64; 3])>,
    ) {
        out.extend(self.mobs_in(min, max).map(|mob| (mob.entity, mob.at)));
    }

    fn hurt(&mut self, entity: EntityRef, damage_type: &str, amount: f32) -> bool {
        let Some(mob) = self.mobs.iter_mut().find(|mob| mob.entity == entity) else {
            return false;
        };
        if mob.health <= 0.0 {
            return false;
        }
        mob.health -= amount;
        mob.hits.push((damage_type.to_owned(), amount));
        true
    }

    fn push(&mut self, entity: EntityRef, push: [f64; 3]) {
        if let Some(mob) = self.mobs.iter_mut().find(|mob| mob.entity == entity) {
            for axis in 0..3 {
                mob.velocity[axis] += push[axis];
            }
        }
    }

    fn play_sound(&mut self, level: LevelRef, sound: &str, at: [f64; 3], volume: f32, pitch: f32) {
        // 真的经过 Horizon 的 API：FakeHost 把它记在 `host.sounds` 里。
        level.play_sound(
            &mut self.host,
            sound,
            at,
            SoundSource::Blocks,
            volume,
            pitch,
        );
    }
}
