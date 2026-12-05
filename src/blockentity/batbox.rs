//! BatBox 的 Part：方块（放下时的朝向、连接纹理、被拆时告诉电网）和方块实体（每 tick 和电网对账）。
//! Java: common/blockentity/batbox/mio_icif_batbox_entity.java、
//!       core/prefab/blockentity/AbstractEnergyStorageBlockEntity.java `tick`、
//!       common/block/energycontainer/mio_icif_bat_box.java
//!
//! 每 tick 按“端点要守的规矩”（PORTING.md“引擎胶水”）：
//! 1. 从存档数据读出状态（存档数据是唯一的真相：胶水的写回、对外端口、`/data` 都只改它），
//!    `hooks::take_delta` 取电网的进出，记进储能；
//! 2. 读红石、定输出开关（Java `updateRedstoneInput` + `updateEnergyOutput`）；
//! 3. `hooks::publish` 报余额和端口参数；
//! 4. 状态变了才写回存档数据，没变回答 `Unchanged`（区块不变脏）。
//!
//! 被拆时（`affect_neighbors_after_removal`，事件带维度）`hooks::forget_removed`；这时方块实体已经
//! 不在了，最后一个 tick 没对账的进出记成丢失（PORTING.md 缺口 13）。区块卸载由胶水按区块写回。
//!
//! **这个文件只过了编译**：`testing::FakeHost` 跑不了方块实体 tick 里的读数。逻辑在
//! `core/prefab/blockentity/energy_storage.rs`（有测试）。

use mod_api::{
    AffectNeighborsAfterRemovalEvent, BlockEntityEvent, BlockEntityPart, BlockEntityTickEvent,
    BlockEntityTickReply, BlockEntityTicksEvent, BlockEntityUpdateTagEvent, BlockPart, BlockState,
    Compound, Host, HostSide, LevelHost, LevelSide, LevelTicksHost, OnChunkUnloadedEvent,
    ServerHost, StateForPlacementEvent, UpdateShapeEvent,
};

use super::consts::BATBOX;
use crate::block::bat_box::{facing_name, links, placement_facing};
use crate::block::consts::FACE_NAMES;
use crate::core::platform::energy::hooks;
use crate::core::prefab::blockentity::storage_port::{self, STATE_FACING, facing_at};
use crate::core::prefab::blockentity::{EnergyStorageBlock, StorageTickInput};

/// BatBox 的方块和方块实体。Java: `mio_icif_bat_box` + `mio_icif_batbox_entity`
pub struct BatBoxPart;

/// 把 `state` 朝 `face` 那一面的连接纹理属性设成和邻居 `neighbour` 一致。
/// Java: `ConnectedFaces.update(state, direction, neighbour)`
fn link_face(
    level: &dyn LevelHost,
    state: BlockState,
    face: u8,
    neighbour: BlockState,
) -> BlockState {
    let linked = links(level.state_block(neighbour));
    let value = if linked { "true" } else { "false" };
    level
        .state_with_property(state, FACE_NAMES[usize::from(face)], value)
        .unwrap_or(state)
}

/// 面序号 → 那一侧的邻居位置。
fn adjacent(pos: [i32; 3], face: u8) -> [i32; 3] {
    let [x, y, z] = pos;
    match face {
        0 => [x, y - 1, z],
        1 => [x, y + 1, z],
        2 => [x, y, z - 1],
        3 => [x, y, z + 1],
        4 => [x - 1, y, z],
        _ => [x + 1, y, z],
    }
}

#[mod_api::horizon_part]
impl BlockPart for BatBoxPart {
    /// 正面对着玩家，六个面的连接纹理按周围的方块。
    /// Java: `getStateForPlacement` = `ConnectedFaces.of(defaultBlockState().setValue(FACING,
    /// nearestLookingDirection.getOpposite()), level, pos)`
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let context = event.context;
        let facing = facing_name(placement_facing(context.yaw, context.pitch));
        let mut state = level
            .state_with_property(event.state, STATE_FACING, facing)
            .unwrap_or(event.state);
        let pos = [context.pos.x, context.pos.y, context.pos.z];
        for face in 0..6u8 {
            if let Some(neighbour) = level.block_state(adjacent(pos, face)) {
                state = link_face(level, state, face, neighbour);
            }
        }
        Some(Some(state))
    }

    /// 邻居变了：朝它那一面的连接纹理跟着变。Java: `updateShape` → `ConnectedFaces.update`
    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        let face = event.direction as u8;
        let next = link_face(&*level, event.state, face, event.neighbour);
        (next != event.state).then_some(next)
    }

    /// 方块被拆：电网忘掉这个端点，丢掉它的 FE 额度计数。（“端点要守的规矩”第 5 条）
    fn affect_neighbors_after_removal(
        &self,
        _: &dyn LevelHost,
        event: &mut AffectNeighborsAfterRemovalEvent<'_>,
    ) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        if let Some(level) = hooks::forget_removed(event.dimension, pos) {
            storage_port::forget_ledger(level, pos);
        }
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for BatBoxPart {
    /// 新放下的 BatBox：空的，红石模式 0。Java: `mio_icif_batbox_entity` 的构造 + `saveAdditional`
    /// （物品栏的 `Items` 键没写：充电槽没搬）
    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        EnergyStorageBlock::new(BATBOX).save(&mut tag).ok()?;
        Some(tag)
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    /// Java: `AbstractEnergyStorageBlockEntity.tick` 的电网那部分（电池组、充放电、红石输出没搬）
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let pos = event.pos;
        // 1. 存档数据赢，再记电网的进出。
        let Ok(mut block) = EnergyStorageBlock::from_saved(BATBOX, &event.entity.nbt) else {
            *event.reply = BlockEntityTickReply::Unchanged;
            return;
        };
        let delta = hooks::take_delta(level, pos);
        let facing = facing_at(&*host, level, pos);
        let signal = block.needs_signal() && level.has_neighbor_signal(&*host, pos);
        let input = StorageTickInput {
            facing,
            signal,
            delta,
        };
        // 2. 干活。
        let Ok((spec, unapplied)) = block.tick(input) else {
            *event.reply = BlockEntityTickReply::Unchanged;
            return;
        };
        hooks::record_loss(unapplied);
        if let Ok(credited) = delta.credit.try_sub(unapplied.credit) {
            storage_port::count_native_input(level, pos, &event.entity.nbt, &mut block, credited);
        }
        // 3. 报状态。
        if let Some(spec) = spec {
            hooks::publish(&*host, level, pos, spec, block.balance());
        }
        // 4. 先比较，真的不同才写（写会让 Horizon 复制整份方块实体数据）。
        let wrote = block.differs_from(&event.entity.nbt).unwrap_or(false)
            && block.save(&mut event.entity.nbt).unwrap_or(false);
        if !wrote {
            *event.reply = BlockEntityTickReply::Unchanged;
        }
    }

    /// Java: `AbstractEnergyStorageBlockEntity.getUpdateTag`
    fn block_entity_update_tag(
        &self,
        event: &mut BlockEntityUpdateTagEvent<'_>,
    ) -> Option<Compound> {
        let block = EnergyStorageBlock::from_saved(BATBOX, &event.entity.nbt).ok()?;
        let mut tag = Compound::new();
        block.write_update_tag(&mut tag).ok()?;
        Some(tag)
    }

    /// 区块卸载：丢掉它的 FE 额度计数（电网的账由胶水按区块写回）。
    fn on_chunk_unloaded(&self, host: HostSide, event: &mut OnChunkUnloadedEvent<'_>) {
        let level = match host {
            HostSide::Server(host) => event.block_entity.level(&*host),
            HostSide::Client(_) => None,
        };
        if let Some(level) = level {
            storage_port::forget_ledger(level, event.pos);
        }
    }
}
