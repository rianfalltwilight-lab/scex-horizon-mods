//! `blockentity` 的常量。每个常量注明 Java 来源。

use crate::core::api::energy::storage::CableTier;
use crate::core::prefab::blockentity::StorageSpec;

/// BatBox 的参数：40000 EU，输入 / 输出各是 LV 的额定电压（32 EU/t），LV；用经典红石阈值。
// Java: common/blockentity/batbox/mio_icif_batbox_entity.java
//       `super(pos, state, BATBOX, 40000L, LV_IO_RATE, LV_IO_RATE, CableTier.LV)`，
//       `LV_IO_RATE = CableTier.LV.powerRating`，`usesClassicRedstoneThresholds()` 对 BATBOX 类型为真
pub const BATBOX: StorageSpec = StorageSpec {
    capacity: 40_000,
    max_receive: CableTier::Lv.power_rating(),
    max_extract: CableTier::Lv.power_rating(),
    tier: CableTier::Lv,
    classic_thresholds: true,
};

/// 锡线的电压等级。
// Java: mio_icif_block_entities.WIRE_LV_ENTITY_TYPE / WIRE_ISOLATION_LV_ENTITY_TYPE
//       `new mio_icif_wire(pos, state, CableTier.LV[, true])`
pub const TIN_CABLE_TIER: CableTier = CableTier::Lv;

/// 锡线每格的损耗（毫 EU），裸线和绝缘线一样。
// Java: common/energy/BuiltinEnergyProfiles.java CONDUCTORS（`block_tin_cable`、`block_tin_cable_1` → 200L）
pub const TIN_CABLE_LOSS_MILLI: i64 = 200;

#[cfg(test)]
mod tests {
    use super::*;

    // Java GameTest: FairGridGameTests.seriesFurnacesGetEqualShares（BatBox 每 tick 送 32 EU）、
    //   Round111276GameTests.storageGetsItsShareBeforeALoadsBuffer（BatBox 的额定输入 32）。
    #[test]
    fn a_batbox_holds_40000_eu_at_32_eu_per_tick() {
        assert_eq!(BATBOX.capacity, 40_000);
        assert_eq!(BATBOX.max_receive, 32);
        assert_eq!(BATBOX.max_extract, 32);
    }
}
