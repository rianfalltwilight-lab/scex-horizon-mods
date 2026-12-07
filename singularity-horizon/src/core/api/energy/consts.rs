//! `core/api/energy` 的常量。EU 数量一律用 `i64`，和 Java 的 `long`、NBT 的 long 一一对应。

/// “没有上限”的哨兵值，等于 Java 的 `Long.MAX_VALUE`。
// Java: core/api/energy/storage/CableTier.java UNLIMITED（powerRating、两个击穿能量）
// Java: core/api/energy/EnergyPacketPolicy.java maximumTransfer（饱和上限）
pub const EU_UNLIMITED: i64 = i64::MAX;

/// 不电人的等级（`electricDamage <= 0`）的绝缘吸收阈值，等于 Java 的 `Integer.MAX_VALUE`。
// Java: core/api/energy/storage/CableTier.java 构造函数
//       `electricDamage <= 0 ? Integer.MAX_VALUE : insulationEnergyAbsorption`
pub const NO_SHOCK_ABSORPTION: f64 = i32::MAX as f64;

/// 一个源每次结算最多发的包数。
// Java: core/api/energy/EnergyPacketPolicy.java MAX_PACKETS_PER_ROUND
pub const MAX_PACKETS_PER_ROUND: i32 = 64;

/// 1 EU = 4 FE，双向相同。
// Java: core/api/energy/storage/ILongEnergyStorage.java FE_PER_EU
// Java GameTest: Round1139GameTests.feRatioIsOneLosslessConstant（断言 ratio == 4）
pub const FE_PER_EU: i64 = 4;

/// 分面的 EU 储能 capability 的名字。
// Java: core/api/energy/storage/EUApi.java SIDED = `BlockCapability.createSided(id("sided_eu_energy_storage"), …)`
pub const SIDED_EU_ENERGY_STORAGE: &str = "mio_icif:sided_eu_energy_storage";

/// long 能量储能 capability 的名字。
// Java: core/api/energy/storage/ILongEnergyStorage.java BLOCK =
//       `BlockCapability.createSided(EUApi.id("long_energy_storage"), …)`
pub const LONG_ENERGY_STORAGE: &str = "mio_icif:long_energy_storage";
