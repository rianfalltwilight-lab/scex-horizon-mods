//! `core/prefab/inventory` 的常量。每个常量注明 Java 来源。

// ---------------------------------------------------------------- 槽位上限

/// 普通槽位的堆叠上限。
// Java: core/prefab/inventory/MachineItemHandler.java getSlotLimit（末尾的 `return 64;`）
// Java GameTest: ResinCollectorGameTests.extraSlotRejectsOtherItemsSimulatesAndSurvivesSaveLoad
//       （EXTRA 槽 `items.getSlotLimit(0) == 64`）
pub const DEFAULT_SLOT_LIMIT: u32 = 64;

/// 只放一个物品的槽位（反应堆元件、RTG 燃料、热交换器、涡轮、线圈、扫描、存储、工具，以及放着
/// 普通电池的电池槽）。
// Java: core/prefab/inventory/MachineItemHandler.java getSlotLimit（各个 `return 1;`）
pub const SINGLE_ITEM_SLOT_LIMIT: u32 = 1;

/// 电池槽里放着应急燃料（默认红石）时的堆叠上限。
// Java: core/prefab/item/EmergencyChargePolicy.java DEFAULT_STACK_LIMIT
pub const EMERGENCY_CHARGE_STACK_LIMIT: u32 = 64;

// ---------------------------------------------------------------- 存档键名

/// 方块实体数据里放物品栏的键。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java saveAdditional
//       `tag.put("inventory", itemHandler.serializeNBT(registries))`
pub const NBT_INVENTORY: &str = "inventory";

/// 物品栏的槽位数，int。
// Java: core/prefab/inventory/MachineItemHandler.java serializeNBT `tag.putInt("Size", getSlots())`
pub const NBT_SIZE: &str = "Size";

/// 非空槽位的列表，每项是 `{Slot, Item}`。
// Java: core/prefab/inventory/MachineItemHandler.java serializeNBT `tag.put("Items", list)`
pub const NBT_ITEMS: &str = "Items";

/// 列表项里的槽位下标，int（原版容器用的是 byte，这里不是）。
// Java: core/prefab/inventory/MachineItemHandler.java serializeNBT `itemTag.putInt("Slot", i)`
pub const NBT_SLOT: &str = "Slot";

/// 列表项里的物品（`ItemStack.save` 的结果：`{id, count, components}`）。
// Java: core/prefab/inventory/MachineItemHandler.java serializeNBT `itemTag.put("Item", stack.save(provider))`
pub const NBT_ITEM: &str = "Item";
