//! `blockentity` 的常量。每个常量注明 Java 来源。

use crate::core::api::energy::storage::CableTier;
use crate::core::prefab::blockentity::{StandardMachineSpec, StorageSpec};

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

// ---------------------------------------------------------------- 打粉机

/// 打粉机的参数：基础缓冲 600 EU，输入 32 EU/t，不输出，基础周期 300 tick，2 EU/t，LV，归电网管。
// Java: common/blockentity/producer/mio_icif_powder_elc.java DEFAULT_CAPACITY 600、DEFAULT_MAX_RECEIVE 32、
//       DEFAULT_MAX_EXTRACT 0、DEFAULT_WORK_TIME 300、DEFAULT_ENERGY_PER_TICK 2、`CableTier.LV`；
//       `IndependentSiEnergy.controls(state)` 对它为真（BuiltinEnergyProfiles 的准入策略）
pub const POWDER_ELC: StandardMachineSpec = StandardMachineSpec {
    capacity: 600,
    max_receive: 32,
    max_extract: 0,
    duration: 300,
    energy_per_tick: 2,
    cable_tier: CableTier::Lv,
    network_controlled: true,
};

/// 最难的常见操作（沙砾，约 1191 EU）的能量，定缓冲的大小：缓冲 = 600 + 1200 = 1800 EU。
// Java: mio_icif_powder_elc.MAX_OPERATION_ENERGY
pub const POWDER_ELC_MAX_OPERATION_ENERGY: i64 = 1200;

/// 打粉机的槽位：输入 0、电池 1、输出 2、升级 3–6。
// Java: mio_icif_powder_elc INPUT_SLOT / BATTERY_SLOT / OUTPUT_SLOT / UPGRADE_SLOT_START、
//       LAYOUT = `input(1).battery().output(1).upgrade(4)`
pub const POWDER_ELC_INPUT_SLOT: usize = 0;
/// 见 [`POWDER_ELC_INPUT_SLOT`]。
pub const POWDER_ELC_BATTERY_SLOT: usize = 1;
/// 见 [`POWDER_ELC_INPUT_SLOT`]。
pub const POWDER_ELC_OUTPUT_SLOT: usize = 2;
/// 升级槽的个数。见 [`POWDER_ELC_INPUT_SLOT`]。
pub const POWDER_ELC_UPGRADE_SLOTS: usize = 4;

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
