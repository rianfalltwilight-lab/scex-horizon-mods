//! `core/runtime/upgrade` 的常量。每个常量注明 Java 来源。

/// 每个超频升级把一次操作的时间乘以它。
// Java: core/runtime/upgrade/MachineUpgradeStats.java OVERCLOCKER_SPEED_MULTIPLIER
pub const OVERCLOCKER_SPEED_MULTIPLIER: f64 = 0.7;

/// 每个超频升级把功率乘以它。
// Java: core/runtime/upgrade/MachineUpgradeStats.java OVERCLOCKER_ENERGY_MULTIPLIER
pub const OVERCLOCKER_ENERGY_MULTIPLIER: f64 = 1.6;

/// 每个储能升级增加的缓冲，EU。
// Java: core/runtime/upgrade/MachineUpgradeStats.java ENERGY_STORAGE_BONUS
pub const ENERGY_STORAGE_BONUS: i64 = 10_000;

/// 一个周期最多做几次操作（一组物品）。
// Java: core/runtime/upgrade/StandardProcessingTiming.java operations `Math.min(64, …)`
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java MAX_OPERATIONS_PER_TICK
pub const MAX_OPERATIONS: i32 = 64;
