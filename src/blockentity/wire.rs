//! 普通线缆的方块实体 Part。
//! Java: common/blockentity/mio_icif_wire.java（`mio_icif_block_entities` 的 `wire_lv`、`wire_isolation_lv`）
//!
//! 线缆是电网里的导线，不是端点：它不向引擎报状态（Java 的 `IEnergyConductor` 端口不收不送），
//! 不 tick，也没有对外的能量 capability（Java `AbstractWireBlockEntity.scexFeCapability` 返回 `null`）。
//! 引擎从它的存档数据读面掩码（`platform/energy/world.rs`）。所以 Part 只给新放下的线缆写初始存档、
//! 给客户端发更新标签。状态和存档键在 `core/prefab/blockentity/wire.rs`。

use mod_api::{
    BlockEntityEvent, BlockEntityPart, BlockEntityUpdateTagEvent, BlockPart, Compound, LevelSide,
};

use crate::core::api::energy::storage::CableTier;
use crate::core::prefab::blockentity::wire;

/// 一种普通线缆的方块实体。
pub struct WirePart {
    /// 电压等级（存档的 `cable_tier`）。
    pub tier: CableTier,
}

/// 方块那一半（连接臂、外形）由模板 `minecraft:chorus_plant` 做，见 `src/block/wire.rs`。
#[mod_api::horizon_part]
impl BlockPart for WirePart {}

#[mod_api::horizon_part]
impl BlockEntityPart for WirePart {
    /// 新放下的线缆。Java: `mio_icif_wire` 的构造 + `saveAdditional`
    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(wire::initial_data(self.tier))
    }

    /// Java: `mio_icif_wire.getUpdateTag`
    fn block_entity_update_tag(
        &self,
        event: &mut BlockEntityUpdateTagEvent<'_>,
    ) -> Option<Compound> {
        Some(wire::update_tag(self.tier, &event.entity.nbt))
    }
}
