//! Java: core/runtime/upgrade。目前只有标准加工机的计时；`MachineUpgradeStats`（从升级槽统计
//! 各种升级）还没搬，要等升级物品。

pub mod consts;
pub mod standard_processing_timing;

pub use standard_processing_timing::{ProcessCost, StandardProcessingTiming};
