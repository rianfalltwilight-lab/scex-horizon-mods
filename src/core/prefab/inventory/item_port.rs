//! 机器物品栏对外的 `ITEMS` capability（`horizon:items`）：管道、漏斗、别的模组从某个面放入、取出。
//! Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java
//!       （内部类 `SidedItemHandler`，由 `getItemHandlerCapability(side)` 给出）、
//!       common/registry/mio_icif_capacities.java（`Capabilities.ItemHandler.BLOCK` 的注册）
//!
//! Horizon 的 capability 处理器不持有游戏状态（`docs/modding/src/concepts/capabilities.md`）：每次
//! 调用拿到 `host`，物品放在方块实体的槽位里，写操作在事务里做，事务回滚时游戏把槽位恢复原样。
//! 所以 [`MachineItems`] 每次调用都是“读一个槽 → 用 [`MachineItemHandler`] 的纯函数算 → 写回这个槽”。
//!
//! 槽位怎么读写由 [`MachineSlots`] 决定。真实环境用 [`BlockEntitySlots`]（方块实体的内部槽位，
//! `BlockEntityRef::item_slot` / `set_item_slot`，不经过游戏自己的自动化规则）。
//!
//! 游戏对声明了 `block_container` 的方块有自己的 `ITEMS` 处理器（按 `ModContainer` 的面、输入、
//! 输出表）。那张表表达不了“这个槽只收电池”“这个槽最多 1 个”，所以机器要用
//! [`register_machine_items`] 把这里的处理器注册在游戏的前面。

use std::sync::Arc;

use mod_api::{
    BlockEntityTypeKey, BlockSide, Compound, Direction, Host, ITEMS, ItemResource, ItemStack,
    Registrar, ResourceHandler, ServerHost, Transaction,
};

use crate::core::platform::nbt;

use super::machine_item_handler::MachineItemHandler;
use super::sided_item_rules::SidedItemRules;

/// 规则判断物品种类时用的上下文：能查注册表的 host。
pub struct HostCx<'a>(pub &'a dyn Host);

/// 一堆物品的堆叠上限，含这一堆自己的组件覆盖。没有这个组件时是 1。
/// Java: `ItemStack.getMaxStackSize()` = `getOrDefault(DataComponents.MAX_STACK_SIZE, 1)`
pub fn max_stack_size(host: &dyn Host, stack: &ItemStack) -> u32 {
    const COMPONENT: &str = "minecraft:max_stack_size";
    const REMOVED: &str = "!minecraft:max_stack_size";
    // 绝大多数物品堆没有组件补丁，这时不分配。
    if let Some(patch) = stack.components().map(|components| components.as_nbt()) {
        if let Some(own) = patch.get(&COMPONENT.into()) {
            return nbt::numeric_as_int(own)
                .and_then(|size| u32::try_from(size).ok())
                .filter(|size| *size > 0)
                .unwrap_or(1);
        }
        if patch.contains_key(&REMOVED.into()) {
            return 1;
        }
    }
    host.max_stack_size(stack.item()).unwrap_or(1)
}

/// 机器的槽位放在哪、怎么读写。
pub trait MachineSlots {
    /// 槽位现在的内容。
    fn stack(&self, host: &mut dyn ServerHost, slot: usize) -> Option<ItemStack>;

    /// 在事务 `tx` 里把槽位换成 `stack`。写不进去时返回 false，处理器就当这次没动。
    fn set_stack(
        &self,
        host: &mut dyn ServerHost,
        tx: &Transaction,
        slot: usize,
        stack: Option<ItemStack>,
    ) -> bool;

    /// 槽位真的变了之后的通知。Java: `ItemStackHandler.onContentsChanged(slot)`
    /// （机器在里面 `setChanged()`）。
    fn contents_changed(&self, _host: &mut dyn ServerHost, _slot: usize) {}
}

/// 方块实体的内部槽位（方块用 `Registrar::block_container` 声明的那些）。
pub struct BlockEntitySlots(pub BlockSide);

impl MachineSlots for BlockEntitySlots {
    fn stack(&self, host: &mut dyn ServerHost, slot: usize) -> Option<ItemStack> {
        let entity = host.block_entity(self.0.level, self.0.pos)?;
        let slot = u32::try_from(slot).ok()?;
        entity.item_slot(&*host, slot).ok().flatten()
    }

    fn set_stack(
        &self,
        host: &mut dyn ServerHost,
        tx: &Transaction,
        slot: usize,
        stack: Option<ItemStack>,
    ) -> bool {
        let Some(entity) = host.block_entity(self.0.level, self.0.pos) else {
            return false;
        };
        let Ok(slot) = u32::try_from(slot) else {
            return false;
        };
        // Ok(false) 是“内容本来就一样”，也算写成了。
        entity.set_item_slot(host, tx, slot, stack).is_ok()
    }

    fn contents_changed(&self, host: &mut dyn ServerHost, _slot: usize) {
        if let Some(entity) = host.block_entity(self.0.level, self.0.pos) {
            // 内部槽位的写入是静默的；标记区块、通知比较器要自己发。
            let _ = entity.set_changed(host);
        }
    }
}

/// 一台机器的一个面上的物品处理器。Java: `AbstractProcessingMachineBlockEntity.SidedItemHandler`
pub struct MachineItems<Slots, Rules> {
    /// 槽位的读写。
    pub slots: Slots,
    /// 布局和槽位规则。
    pub handler: Arc<MachineItemHandler>,
    /// 这台机器的物品规则和自动化规则。
    pub rules: Rules,
    /// 被访问的面；`None` 是不分面的访问。Java: `SidedItemHandler.side`
    pub side: Option<Direction>,
}

impl<Slots, Rules> ResourceHandler<ItemResource> for MachineItems<Slots, Rules>
where
    Slots: MachineSlots,
    Rules: for<'a> SidedItemRules<ItemStack, HostCx<'a>>,
{
    /// 每个面都露出全部槽位，靠放入、取出规则挡。Java: `getSlots()`
    fn size(&self, _: &mut dyn ServerHost) -> usize {
        self.handler.slots()
    }

    /// Java: `getStackInSlot(slot)`
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        let held = self.slots.stack(host, index)?;
        Some(ItemResource::of(&held))
    }

    /// Java: `getStackInSlot(slot).getCount()`
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u32 {
        self.slots.stack(host, index).map_or(0, |held| held.count())
    }

    /// 这个槽放这种物品时最多放多少：槽位上限和物品堆叠上限里小的那个。
    /// Java: `getSlotLimit(slot)`，以及 `ItemStackHandler.getStackLimit(slot, stack)`
    fn capacity(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> u32 {
        let held = self.slots.stack(host, index);
        let cx = HostCx(&*host);
        self.handler
            .slot_limit(&self.rules, &cx, index, held.as_ref())
            .min(self.rules.max_stack_size(&cx, resource.as_stack()))
    }

    /// 机器自己对这个槽位的校验（默认都收）。注意这**不是**能否放入：放入还要过
    /// `can_insert_item`。Java 的 `SidedItemHandler.isItemValid` 就只问 `isItemValidForSlot`。
    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> bool {
        let Some(kind) = self.handler.layout().slot_type(index) else {
            return false;
        };
        let cx = HostCx(&*host);
        self.rules
            .is_valid_for_slot(&cx, index, resource.as_stack(), kind)
    }

    /// Java: `insertItem(slot, stack, false)`：先 `canInsertItem(slot, stack, side)`，再
    /// `itemHandler.insertItem(slot, stack, false)`。返回放进去的个数。
    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &Transaction,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> u32 {
        let Some(offered) = resource.to_stack(amount) else {
            return 0;
        };
        let mut held = self.slots.stack(host, index);
        let rest = {
            let cx = HostCx(&*host);
            if !self.rules.can_insert_item(
                &cx,
                &self.handler,
                index,
                held.as_ref(),
                &offered,
                self.side,
            ) {
                return 0;
            }
            self.handler
                .insert_into(&self.rules, &cx, index, &mut held, offered, false)
        };
        let went = amount - rest.map_or(0, |rest| rest.count().min(amount));
        if went == 0 || !self.slots.set_stack(host, tx, index, held) {
            return 0;
        }
        self.slots.contents_changed(host, index);
        went
    }

    /// Java: `extractItem(slot, amount, false)`：先 `canExtractItem(slot, side)`，再
    /// `itemHandler.extractItem(slot, amount, false)`。槽里不是 `resource` 时取不出。
    /// 返回取出的个数。
    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &Transaction,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> u32 {
        if amount == 0 {
            return 0;
        }
        let mut held = self.slots.stack(host, index);
        if !held.as_ref().is_some_and(|held| resource.matches(held)) {
            return 0;
        }
        let taken = {
            let cx = HostCx(&*host);
            if !self
                .rules
                .can_extract_item(&cx, &self.handler, index, self.side)
            {
                return 0;
            }
            self.handler
                .extract_from(&self.rules, &cx, index, &mut held, amount, false)
        };
        let Some(taken) = taken else {
            return 0;
        };
        if !self.slots.set_stack(host, tx, index, held) {
            return 0;
        }
        self.slots.contents_changed(host, index);
        taken.count().min(amount)
    }
}

/// 给一种机器的方块实体注册 `ITEMS` capability，排在游戏自己的处理器前面。
/// 在 `Hooks::register` 里调用。方块自己还要用 `Registrar::block_container` 声明槽位。
// Java: common/registry/mio_icif_capacities.java
//       `event.registerBlockEntity(Capabilities.ItemHandler.BLOCK, type, (be, side) -> be.getItemHandlerCapability(side))`
pub fn register_machine_items<Rules>(
    registrar: &mut dyn Registrar,
    kind: &BlockEntityTypeKey,
    handler: Arc<MachineItemHandler>,
    rules: Rules,
) where
    Rules: for<'a> SidedItemRules<ItemStack, HostCx<'a>> + Clone + Send + Sync + 'static,
{
    registrar.block_entity_capability_before_game(&ITEMS, kind, move |_, at| {
        let items: Box<dyn ResourceHandler<ItemResource>> = Box::new(MachineItems {
            slots: BlockEntitySlots(at),
            handler: handler.clone(),
            rules: rules.clone(),
            side: at.side,
        });
        Some(items)
    });
}

/// 从方块实体数据里的 `inventory` compound 读回物品栏（旧存档就是这个格式）。
/// Java: `MachineItemHandler.deserializeNBT(provider, tag)`，物品用 `ItemStack.parse`
pub fn load_inventory(
    host: &dyn Host,
    handler: &MachineItemHandler,
    tag: &Compound,
    stacks: &mut [Option<ItemStack>],
) {
    handler.load_stacks(tag, stacks, |item| ItemStack::from_nbt(host, item));
}

/// 把物品栏写成 Java 格式的 `inventory` compound。有物品编码不了时为 `None`。
/// Java: `MachineItemHandler.serializeNBT(provider)`，物品用 `ItemStack.save`
pub fn save_inventory(
    host: &dyn Host,
    handler: &MachineItemHandler,
    stacks: &[Option<ItemStack>],
) -> Option<Compound> {
    handler.save_stacks(stacks, |stack| stack.to_nbt(host))
}

#[cfg(test)]
mod tests;
