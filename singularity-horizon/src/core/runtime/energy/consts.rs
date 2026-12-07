//! `core/runtime/energy`（引擎以外的部分）的常量。每个常量注明 Java 来源。

use crate::core::api::energy::consts::FE_PER_EU;

use super::engine::consts::UNITS;

// ---------------------------------------------------------------- 存档键名

/// 储能的整数 EU，存成 long。0.1.x 早期的存档里可能是 int，读档时两种都认。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional `tag.putLong("energy", …)`
// Java: core/prefab/component/EnergyComponent.java save
// Java GameTest: MachineRecoveryGameTests（扳手拆下的机器 `copyTag().getLong("energy") == 1234`）
pub const NBT_ENERGY: &str = "energy";

/// 储能不足 1 EU 的部分，单位 2^-52 EU，存成 long。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
//       `tag.putLong("scex_energy_fraction", energyStorage.scexSavedFraction())`
// Java GameTest: CoreGameTests.mixedInputSimulationPersistenceAndRemoval
//       （`saved.getLong("scex_energy_fraction") > 0`）
pub const NBT_ENERGY_FRACTION: &str = "scex_energy_fraction";

/// 已经从储能扣掉、但对方有没有收到还不确定的 FE，存成 int。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
//       `tag.putInt("scex_fe_uncertain_output", scexFe.uncertainOutput())`
// Java: core/prefab/component/EnergyComponent.java save
pub const NBT_FE_UNCERTAIN_OUTPUT: &str = "scex_fe_uncertain_output";

/// 电压等级的内部名（`"lv"`、`"mv"`……），存成字符串。Java 只写不读。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
//       `tag.putString("cable_tier", apiGetCableTier().name)`
pub const NBT_CABLE_TIER: &str = "cable_tier";

// ---------------------------------------------------------------- FE 换算

/// 1 FE（= 1/4 EU）对应的 `EnergyAmount` 单位数：2^50。
// Java: core/runtime/energy/FeLedger.java `EnergyAmount.UNITS / FE_PER_EU`
pub const UNITS_PER_FE: i64 = UNITS / FE_PER_EU;

/// 整数部分达到这个值的 EU 换成 FE 就超过 `Integer.MAX_VALUE`：536870912。
// Java: core/runtime/energy/FeLedger.java fe `(Integer.MAX_VALUE / FE_PER_EU) + 1L`
pub const WHOLE_EU_SATURATING_FE: i64 = (i32::MAX as i64 / FE_PER_EU) + 1;

// ---------------------------------------------------------------- 过载爆炸

/// 过载爆炸威力：`min(额定电压 / 1024, 2 + 等级下标 × 0.5)`。
// Java: core/runtime/energy/CustomEUEnergyStorage.java calculateExplosionPower
pub const EXPLOSION_POWER_RATING_DIVISOR: f64 = 1024.0;
/// 见 [`EXPLOSION_POWER_RATING_DIVISOR`]。
// Java: core/runtime/energy/CustomEUEnergyStorage.java calculateExplosionPower
pub const EXPLOSION_POWER_BASE: f64 = 2.0;
/// 见 [`EXPLOSION_POWER_RATING_DIVISOR`]。
// Java: core/runtime/energy/CustomEUEnergyStorage.java calculateExplosionPower
pub const EXPLOSION_POWER_PER_TIER: f64 = 0.5;
