//! [`EffectWorld`] 在游戏里的实现：过压效果对世界的读写，每个方法几行 Horizon API。
//!
//! **只过了编译。**`testing::FakeHost` 对这里用的大部分调用（`remove_block`、`block_drops`、
//! `entities_in`、`hurt`、`set_velocity`、`set_block`、`merge_data`）会 panic，所以效果的逻辑用
//! `effects.rs` 的替身测；这里的每一行都列在 PORTING.md 的“进游戏待验证清单”里。

use mod_api::{
    BlockState, BlockUpdateFlags, EntityRef, Host, HostBlockStates, LevelRef, ServerHost,
    SoundSource,
};

use crate::core::platform::nbt;

use super::effects::{BlastTarget, EffectWorld};

/// 线缆颜色在存档数据里的键。Java: common/blockentity/mio_icif_wire.java `saved.remove("CableColor")`
const NBT_CABLE_COLOR: &str = "CableColor";

/// [`EffectWorld`] 在游戏里的实现。
pub struct HostEffects<'a>(pub &'a mut dyn ServerHost);

impl EffectWorld for HostEffects<'_> {
    fn remove_block(&mut self, level: LevelRef, at: [i32; 3]) -> bool {
        level.remove_block(self.0, at, false)
    }

    fn remove_with_drops(
        &mut self,
        level: LevelRef,
        at: [i32; 3],
        keep: &mut dyn FnMut() -> bool,
    ) -> bool {
        // Java: `level.getGameRules().getBoolean(RULE_DOBLOCKDROPS) ? Block.getDrops(…) : List.of()`
        // （`block_drops` 自己看不看这条游戏规则没查到，进游戏验证。）
        let drops = level
            .block_drops(self.0, at, None, None)
            .ok()
            .flatten()
            .unwrap_or_default();
        if !level.remove_block(self.0, at, false) {
            return false;
        }
        for drop in drops {
            if keep() {
                let _ = level.pop_resource(self.0, at, drop);
            }
        }
        true
    }

    fn strip(&mut self, level: LevelRef, at: [i32; 3], bare: &str, clear_color: bool) -> bool {
        let Some(state) = level.block_state(&*self.0, at) else {
            return false;
        };
        let Some(block) = self.0.block_key(bare) else {
            return false;
        };
        let next = {
            let states = self.0.block_states();
            let Ok(mut next) = BlockState::of(&states, block, &[]) else {
                return false;
            };
            // Java: `for (var property : getBlockState().getProperties()) state = copyProperty(…)`
            for property in states.definition(state.block()).unwrap_or_default() {
                if let Ok(Some(value)) = state.property(&states, &property.name)
                    && let Ok(copied) = next.with(&states, &property.name, value)
                {
                    next = copied;
                }
            }
            next
        };
        let saved = self
            .0
            .block_entity(level, at)
            .and_then(|entity| entity.data(&*self.0));
        // Java: `level.setBlockAndUpdate(worldPosition, state)`
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        if !level.set_block(self.0, at, next, flags).unwrap_or(false) {
            return false;
        }
        // Java: `wire.loadAdditional(saved, …)`：新的方块实体接着用原来的存档数据。
        if let (Some(mut saved), Some(entity)) = (saved, self.0.block_entity(level, at)) {
            if clear_color {
                saved.remove(&nbt::key(NBT_CABLE_COLOR));
            }
            let _ = entity.merge_data(self.0, saved);
        }
        true
    }

    fn blocks_blast(&mut self, level: LevelRef, at: [i32; 3]) -> bool {
        // 没加载的位置读不到方块状态：算挡住。
        match level.block_state(&*self.0, at) {
            Some(state) => !is_air(&*self.0, state),
            None => true,
        }
    }

    fn blast_target(&mut self, level: LevelRef, at: [i32; 3]) -> Option<BlastTarget> {
        let state = level.block_state(&*self.0, at)?;
        if is_air(&*self.0, state) {
            return None;
        }
        let states = self.0.block_states();
        Some(BlastTarget {
            resistance: states.explosion_resistance(state)?,
            breakable: states.destroy_speed(state)? >= 0.0,
        })
    }

    fn living_in(
        &mut self,
        level: LevelRef,
        min: [f64; 3],
        max: [f64; 3],
        out: &mut Vec<(EntityRef, [f64; 3])>,
    ) {
        let host: &dyn Host = &*self.0;
        let Some(found) = level.entities_in(host, min, max) else {
            return;
        };
        for entity in found {
            let alive = host
                .living(entity)
                .is_some_and(|living| living.alive(host) == Some(true));
            if alive
                && entity.spectator(host) != Some(true)
                && let Some(position) = entity.position(host)
            {
                out.push((entity, position));
            }
        }
    }

    fn hurt(&mut self, entity: EntityRef, damage_type: &str, amount: f32) -> bool {
        let alive = self
            .0
            .living(entity)
            .is_some_and(|living| living.alive(&*self.0) == Some(true));
        alive && entity.hurt(self.0, damage_type, amount, None, None) == Some(true)
    }

    fn push(&mut self, entity: EntityRef, push: [f64; 3]) {
        // 玩家的速度由它的客户端管，`EntityRef::set_velocity` 对玩家返回 false（SDK 文档）；
        // Java 用 `hurtMarked = true` 把速度发给玩家。玩家被推开这一点没做。
        if let Some(velocity) = entity.velocity(&*self.0) {
            let next = [
                velocity[0] + push[0],
                velocity[1] + push[1],
                velocity[2] + push[2],
            ];
            entity.set_velocity(self.0, next);
        }
    }

    fn play_sound(&mut self, level: LevelRef, sound: &str, at: [f64; 3], volume: f32, pitch: f32) {
        level.play_sound(self.0, sound, at, SoundSource::Blocks, volume, pitch);
    }
}

/// 这个方块状态是空气。Horizon 没有 `isAir` 的读数：空气不挡路、没有硬度，这里按方块 id 认原版的
/// 三种空气。
fn is_air(host: &dyn Host, state: BlockState) -> bool {
    matches!(
        state.block().id(host).as_str(),
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    )
}
