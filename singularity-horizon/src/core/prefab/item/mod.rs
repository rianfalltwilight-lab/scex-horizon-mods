//! Java: core/prefab/item。目前只有电池物品基类；电动工具、电力护甲基类还没搬。

pub mod abstract_battery;
pub mod battery_item;
pub mod consts;

pub use abstract_battery::{BatterySpec, BatteryStack, format_eu};
pub use battery_item::{
    BATTERY_ENERGY, BatteryItemEnergy, BatteryPart, HostBatteryStack, register_battery,
};
