//! Java: core/prefab/inventory

pub mod consts;
pub mod item_port;
pub mod machine_item_handler;
pub mod sided_item_rules;
pub mod slot_layout;
pub mod slot_type;

pub use machine_item_handler::{MachineItemHandler, MachineStack, SlotItemRules};
pub use sided_item_rules::SidedItemRules;
pub use slot_layout::{SlotLayout, SlotLayoutBuilder, SlotRange};
pub use slot_type::SlotType;
