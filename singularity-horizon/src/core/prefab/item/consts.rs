//! `core/prefab/item` 的常量。每个常量注明 Java 来源。

/// 旧版可堆叠电池在 `minecraft:custom_data` 里存电量的键。
// Java: core/prefab/item/AbstractBattery.java LEGACY_ENERGY_KEY
pub const LEGACY_ENERGY_KEY: &str = "energy";

/// 原版放自定义 NBT 的组件。旧版可堆叠电池的电量在这里面。
// Java: core/prefab/item/AbstractBattery.java readLegacyEnergy `stack.get(DataComponents.CUSTOM_DATA)`
pub const CUSTOM_DATA_COMPONENT: &str = "minecraft:custom_data";

/// 空电池堆叠数的下限和上限。
// Java: core/prefab/item/AbstractBattery.java 构造函数
//       `Math.clamp(Math.max(maxStackSize, emptyStackSize), 1, 99)`
pub const EMPTY_STACK_SIZE_MIN: u32 = 1;
/// 见 [`EMPTY_STACK_SIZE_MIN`]。
pub const EMPTY_STACK_SIZE_MAX: u32 = 99;

/// 电量条满格的宽度（像素）。
// Java: core/prefab/item/AbstractBattery.java getBarWidth `Math.round(13.0 * currentEnergy / max)`
pub const BAR_FULL_WIDTH: f64 = 13.0;

/// 电量条颜色分量的满值。
// Java: core/prefab/item/AbstractBattery.java getBarColor `Math.round(255 * ratio)`
pub const BAR_COLOR_FULL: f32 = 255.0;

/// 应急燃料（默认红石）每个能放出的电量，EU。
// Java: core/prefab/item/EmergencyChargePolicy.java DEFAULT_ENERGY_VALUE
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java REDSTONE_ENERGY_VALUE
pub const EMERGENCY_CHARGE_ENERGY_VALUE: i64 = 800;
