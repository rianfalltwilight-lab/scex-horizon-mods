//! 机器物品栏的规则：每种槽位收什么、最多放多少，以及放入、取出、原子替换的算术。
//! Java: core/prefab/inventory/MachineItemHandler.java（它继承的 NeoForge `ItemStackHandler`）、
//!       ISlotValidator.java、SlotItemPredicates.java、core/prefab/item/EmergencyChargePolicy.java
//!
//! 和 Java 版的差别：
//! - Java 的 `MachineItemHandler` 自己拿着物品（`ItemStackHandler.stacks`）。在 Horizon 上物品放在
//!   方块实体的槽位里（`ModBlockEntityFields::items`），所以这里的 [`MachineItemHandler`] 只有布局和
//!   规则，物品由调用方以 `&mut [Option<S>]`（方块实体 tick 里就是 `event.entity.items`）或单个槽位
//!   `&mut Option<S>` 的形式交进来。空槽是 `None`，对应 Java 的 `ItemStack.EMPTY`。
//! - 判断“这个物品是不是电池 / 升级 / 反应堆元件……”在 Java 里走 `MioIcifAPI`、静态的
//!   `SlotItemPredicates` 和 `ISlotValidator`。这里合成一个 [`SlotItemRules`] trait，由具体机器实现。
//!   规则要查注册表时需要 host，所以每个方法带一个上下文参数 `cx`；纯测试里上下文是 `()`。
//! - Java 的 `onContentsChanged(slot)` 回调（机器靠它标记升级变了、唤醒自动化、`setChanged`）没有
//!   放进来：这些函数在真的改了槽位时由返回值看得出来，通知由调用方发。
//!
//! `insertItem` / `extractItem` 的算术来自 NeoForge 21.1 的 `ItemStackHandler`。本机没有 NeoForge
//! 源码可以对照，是凭对那份源码的了解写的（上限 = `min(getSlotLimit(slot), stack.getMaxStackSize())`；
//! 取出量 = `min(amount, existing.getMaxStackSize())`）。有 GameTest 覆盖的部分见测试。

use mod_api::{Compound, ItemStack, Tag};

use crate::core::platform::nbt;

use super::consts::{
    DEFAULT_SLOT_LIMIT, EMERGENCY_CHARGE_STACK_LIMIT, NBT_ITEM, NBT_ITEMS, NBT_SIZE, NBT_SLOT,
    SINGLE_ITEM_SLOT_LIMIT,
};
use super::slot_layout::SlotLayout;
use super::slot_type::SlotType;

/// 规则和算术需要知道的关于一堆物品的事。个数恒大于 0：空堆用 `Option::None` 表示。
pub trait MachineStack: Clone {
    /// Java: `ItemStack.getCount()`
    fn count(&self) -> u32;

    /// 同样的物品和组件、个数换成 `count`（大于 0）。Java: `ItemStack.copyWithCount(count)`
    fn with_count(&self, count: u32) -> Self;

    /// 物品相同，不看组件和个数。Java: `ItemStack.isSameItem(a, b)`
    fn same_item(&self, other: &Self) -> bool;

    /// 物品和组件都相同，不看个数。Java: `ItemStack.isSameItemSameComponents(a, b)`
    fn same_item_same_components(&self, other: &Self) -> bool;
}

impl MachineStack for ItemStack {
    #[inline]
    fn count(&self) -> u32 {
        ItemStack::count(self)
    }

    #[inline]
    fn with_count(&self, count: u32) -> Self {
        debug_assert!(count > 0);
        let mut copy = self.clone();
        // 只有 count == 0 会失败；调用方保证大于 0。
        let _ = copy.set_count(count);
        copy
    }

    #[inline]
    fn same_item(&self, other: &Self) -> bool {
        ItemStack::same_item(self, other)
    }

    #[inline]
    fn same_item_same_components(&self, other: &Self) -> bool {
        self.is_stackable_with(other)
    }
}

/// 一台机器的槽位规则：物品的种类判断和机器自己的额外限制。
///
/// `S` 是物品堆的类型，`C` 是判断时需要的上下文（查注册表用的 host；纯逻辑测试里是 `()`）。
///
/// 默认实现对应 Java 里“没有装校验器”（`validator == null`）和 `SlotItemPredicates` 的初始值
/// （三个谓词都是 `stack -> false`）。
pub trait SlotItemRules<S, C: ?Sized = ()> {
    /// 这种物品一堆最多多少个（含这一堆自己的组件覆盖）。Java: `ItemStack.getMaxStackSize()`
    fn max_stack_size(&self, cx: &C, stack: &S) -> u32;

    /// 是本模组的电池（可放电的电力物品）。Java: `MioIcifAPI.instance().getItemAPI().isBattery(stack)`
    fn is_si_battery(&self, cx: &C, stack: &S) -> bool;

    /// 是应急燃料（默认红石：放进电池槽一次性换成 EU）。Java: `EmergencyChargePolicy.applies(stack)`
    fn is_emergency_charge(&self, cx: &C, stack: &S) -> bool;

    /// 是别的模组的、可以放电的 FE 物品。Java: `FeMachineBridge.dischargeable(stack)`
    fn is_fe_dischargeable(&self, cx: &C, stack: &S) -> bool;

    /// 能放进电池槽：上面三种之一。Java: `MachineItemHandler.isBattery(stack)`
    fn is_battery(&self, cx: &C, stack: &S) -> bool {
        self.is_si_battery(cx, stack)
            || self.is_emergency_charge(cx, stack)
            || self.is_fe_dischargeable(cx, stack)
    }

    /// 是升级。Java: `MioIcifAPI.instance().getItemAPI().isUpgrade(stack)`
    fn is_upgrade(&self, cx: &C, stack: &S) -> bool;

    /// 是反应堆元件。Java: `SlotItemPredicates.reactor(stack)`（初始值恒为 false）
    fn is_reactor_component(&self, _cx: &C, _stack: &S) -> bool {
        false
    }

    /// 是 RTG 燃料。Java: `SlotItemPredicates.pellet(stack)`（初始值恒为 false）
    fn is_rtg_pellet(&self, _cx: &C, _stack: &S) -> bool {
        false
    }

    /// 是涡轮。Java: `SlotItemPredicates.turbine(stack)`（初始值恒为 false）
    fn is_turbine(&self, _cx: &C, _stack: &S) -> bool {
        false
    }

    /// 机器自己对这个槽位的限制（比如“有配方才收”）。
    /// Java: `ISlotValidator.isValidForSlot(slot, stack, type)`；没有校验器时为 true
    fn is_valid_for_slot(&self, _cx: &C, _slot: usize, _stack: &S, _kind: SlotType) -> bool {
        true
    }

    /// 升级槽收不收这种升级（已经确认是升级）。
    /// Java: `ISlotValidator.acceptsUpgrade(slot, stack)`，默认 true
    fn accepts_upgrade(&self, _cx: &C, _slot: usize, _stack: &S) -> bool {
        true
    }

    /// 电池槽里放着应急燃料时的堆叠上限。Java: `EmergencyChargePolicy.stackLimit()`
    fn emergency_charge_stack_limit(&self) -> u32 {
        EMERGENCY_CHARGE_STACK_LIMIT
    }
}

/// 机器物品栏的规则对象：一份布局。Java: `MachineItemHandler`（不含物品）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineItemHandler {
    layout: SlotLayout,
}

impl MachineItemHandler {
    /// Java: `new MachineItemHandler(layout)`
    #[inline]
    pub fn new(layout: SlotLayout) -> Self {
        Self { layout }
    }

    /// Java: `getLayout()`
    #[inline]
    pub fn layout(&self) -> &SlotLayout {
        &self.layout
    }

    /// Java: `getSlots()`
    #[inline]
    pub fn slots(&self) -> usize {
        self.layout.total_slots()
    }

    // ------------------------------------------------------------ 规则

    /// 这个槽位收不收这种物品（不看槽里现在有什么）。越界的槽位是 false。
    /// Java: `isItemValid(slot, stack)`（空堆在 Java 里是 true；这里空堆不会传进来）
    pub fn is_item_valid<S, C: ?Sized>(
        &self,
        rules: &(impl SlotItemRules<S, C> + ?Sized),
        cx: &C,
        slot: usize,
        stack: &S,
    ) -> bool {
        let Some(kind) = self.layout.slot_type(slot) else {
            return false;
        };
        match kind {
            SlotType::Input => {
                !rules.is_battery(cx, stack)
                    && !rules.is_upgrade(cx, stack)
                    && rules.is_valid_for_slot(cx, slot, stack, kind)
            }
            SlotType::Output => false,
            SlotType::Battery => rules.is_battery(cx, stack),
            SlotType::Upgrade => {
                rules.is_upgrade(cx, stack) && rules.accepts_upgrade(cx, slot, stack)
            }
            SlotType::Reactor => rules.is_reactor_component(cx, stack),
            SlotType::RtgPellet => rules.is_rtg_pellet(cx, stack),
            SlotType::Turbine => rules.is_turbine(cx, stack),
            // FLUID_INPUT、FLUID_OUTPUT、EXTRA 和其余类型：只问机器自己的校验。
            _ => rules.is_valid_for_slot(cx, slot, stack, kind),
        }
    }

    /// 这个槽位的堆叠上限。越界的槽位是 0。`current` 是槽里现在的物品。
    /// Java: `getSlotLimit(slot)`
    ///
    /// 电池槽的上限看槽里**现在**放着什么：放着应急燃料是 64，否则（包括空着）是 1。所以往空的
    /// 电池槽放红石，第一次只进 1 个，之后才能叠到 64。Java 版就是这样。
    pub fn slot_limit<S, C: ?Sized>(
        &self,
        rules: &(impl SlotItemRules<S, C> + ?Sized),
        cx: &C,
        slot: usize,
        current: Option<&S>,
    ) -> u32 {
        let Some(kind) = self.layout.slot_type(slot) else {
            return 0;
        };
        match kind {
            SlotType::Reactor
            | SlotType::RtgPellet
            | SlotType::HeatConductor
            | SlotType::Turbine
            | SlotType::Coil
            | SlotType::Scanner
            | SlotType::Memory
            | SlotType::Tool => SINGLE_ITEM_SLOT_LIMIT,
            // Java: `EmergencyChargePolicy.stackLimitFor(getStackInSlot(slot), 1)`
            SlotType::Battery => {
                if current.is_some_and(|held| rules.is_emergency_charge(cx, held)) {
                    rules.emergency_charge_stack_limit()
                } else {
                    SINGLE_ITEM_SLOT_LIMIT
                }
            }
            _ => DEFAULT_SLOT_LIMIT,
        }
    }

    /// 自动化能不能从“只开放 `allowed` 类型”的面往这个槽放这种物品。
    /// Java: `MachineItemHandler.canInsertFromSide(handler, slot, stack, allowedType)`
    pub fn can_insert_from_side<S, C: ?Sized>(
        &self,
        rules: &(impl SlotItemRules<S, C> + ?Sized),
        cx: &C,
        slot: usize,
        stack: &S,
        allowed: SlotType,
    ) -> bool {
        self.layout.slot_type(slot) == Some(allowed) && self.is_item_valid(rules, cx, slot, stack)
    }

    /// 自动化能不能从“只开放 `allowed` 这些类型”的面取这个槽。
    /// Java: `MachineItemHandler.canExtractFromSide(handler, slot, allowedTypes...)`
    pub fn can_extract_from_side(&self, slot: usize, allowed: &[SlotType]) -> bool {
        self.layout
            .slot_type(slot)
            .is_some_and(|kind| allowed.contains(&kind))
    }

    // ------------------------------------------------------------ 放入、取出

    /// 往一个槽位放 `stack`，`existing` 是这个槽现在的内容。返回放不下的部分（`None` 表示全放进去了）。
    /// `simulate` 为真时不改 `existing`。不看朝向：这是机器内部和菜单用的入口，自动化另有
    /// [`SidedItemRules`](super::sided_item_rules::SidedItemRules)。
    /// Java: `MachineItemHandler.insertItem(slot, stack, simulate)` → `ItemStackHandler.insertItem`
    pub fn insert_into<S: MachineStack, C: ?Sized>(
        &self,
        rules: &(impl SlotItemRules<S, C> + ?Sized),
        cx: &C,
        slot: usize,
        existing: &mut Option<S>,
        stack: S,
        simulate: bool,
    ) -> Option<S> {
        // 越界的槽位：is_item_valid 是 false，原样退回（Java: `if (!isValidSlotIndex(slot)) return stack;`）。
        if !self.is_item_valid(rules, cx, slot, &stack) {
            return Some(stack);
        }
        // Java: `getStackLimit(slot, stack)` = `Math.min(getSlotLimit(slot), stack.getMaxStackSize())`
        let mut limit = self
            .slot_limit(rules, cx, slot, existing.as_ref())
            .min(rules.max_stack_size(cx, &stack));
        if let Some(held) = existing.as_ref() {
            if !stack.same_item_same_components(held) {
                return Some(stack);
            }
            limit = limit.saturating_sub(held.count());
        }
        if limit == 0 {
            return Some(stack);
        }
        let offered = stack.count();
        let accepted = offered.min(limit);
        if !simulate {
            let total = existing.as_ref().map_or(0, MachineStack::count) + accepted;
            *existing = Some(stack.with_count(total));
        }
        (offered > accepted).then(|| stack.with_count(offered - accepted))
    }

    /// 从一个槽位取最多 `amount` 个。返回取出的物品。`simulate` 为真时不改 `existing`。
    /// 不看槽位类型和朝向。
    /// Java: `MachineItemHandler.extractItem(slot, amount, simulate)` → `ItemStackHandler.extractItem`
    pub fn extract_from<S: MachineStack, C: ?Sized>(
        &self,
        rules: &(impl SlotItemRules<S, C> + ?Sized),
        cx: &C,
        slot: usize,
        existing: &mut Option<S>,
        amount: u32,
        simulate: bool,
    ) -> Option<S> {
        if slot >= self.slots() || amount == 0 {
            return None;
        }
        let held = existing.as_ref()?;
        // Java: `int toExtract = Math.min(amount, existing.getMaxStackSize());`
        let to_extract = amount.min(rules.max_stack_size(cx, held));
        if to_extract == 0 {
            return None;
        }
        if held.count() <= to_extract {
            return if simulate {
                Some(held.clone())
            } else {
                existing.take()
            };
        }
        let taken = held.with_count(to_extract);
        if !simulate {
            *existing = Some(held.with_count(held.count() - to_extract));
        }
        Some(taken)
    }

    /// [`Self::insert_into`] 的整个物品栏版本。`slot` 超出 `stacks` 时原样退回。
    pub fn insert_item<S: MachineStack, C: ?Sized>(
        &self,
        rules: &(impl SlotItemRules<S, C> + ?Sized),
        cx: &C,
        stacks: &mut [Option<S>],
        slot: usize,
        stack: S,
        simulate: bool,
    ) -> Option<S> {
        match stacks.get_mut(slot) {
            Some(existing) => self.insert_into(rules, cx, slot, existing, stack, simulate),
            None => Some(stack),
        }
    }

    /// [`Self::extract_from`] 的整个物品栏版本。`slot` 超出 `stacks` 时什么都取不出。
    pub fn extract_item<S: MachineStack, C: ?Sized>(
        &self,
        rules: &(impl SlotItemRules<S, C> + ?Sized),
        cx: &C,
        stacks: &mut [Option<S>],
        slot: usize,
        amount: u32,
        simulate: bool,
    ) -> Option<S> {
        let existing = stacks.get_mut(slot)?;
        self.extract_from(rules, cx, slot, existing, amount, simulate)
    }

    /// 原子地替换若干槽位：每个 `indices[i]` 现在的内容必须等于 `expected[i]`，全部符合才把它们换成
    /// `replacement[i]`，否则什么都不改并返回 false。长度不一致、槽位越界或重复也是 false。
    /// 不检查槽位规则：这是机器自己提交一次加工结果用的。
    ///
    /// 相等是物品、个数、组件都相同（Java: `ItemStack.matches`）。
    /// Java: `scexCommitSlots(indices, expected, replacement, publishOwnerState)`。Java 在替换后先
    /// 调 `publishOwnerState`、再对每个槽调 `onContentsChanged`；这里返回 true 后由调用方做。
    pub fn commit_slots<S: Clone + PartialEq>(
        &self,
        stacks: &mut [Option<S>],
        indices: &[usize],
        expected: &[Option<S>],
        replacement: &[Option<S>],
    ) -> bool {
        if indices.len() != expected.len() || indices.len() != replacement.len() {
            return false;
        }
        let slots = self.slots().min(stacks.len());
        for (at, (&slot, wanted)) in indices.iter().zip(expected).enumerate() {
            if slot >= slots || stacks[slot] != *wanted || indices[..at].contains(&slot) {
                return false;
            }
        }
        for (&slot, next) in indices.iter().zip(replacement) {
            stacks[slot] = next.clone();
        }
        true
    }

    // ------------------------------------------------------------ 存档

    /// 存档里每一项要放进哪个槽、放什么：`(槽位, 物品的 compound)`，按存档里的顺序。
    /// 物品 compound 缺失时是 `None`，那个槽要清空（Java 的 `ItemStack.parse` 失败得到空堆）。
    /// 同一个槽出现多次时后面的覆盖前面的，调用方按顺序应用即可。
    ///
    /// 只读 `Slot < min(Size, 槽位数)` 的项；没有 `Size` 键时什么都不读（`getInt` 给 0）。
    /// Java: `deserializeNBT(provider, tag)` 里循环的部分
    pub fn saved_slots<'a>(
        &self,
        tag: &'a Compound,
    ) -> impl Iterator<Item = (usize, Option<&'a Compound>)> + use<'a> {
        // Java: `int loadCount = Math.min(savedSize, getSlots());`
        let load_count = i64::from(nbt::get_int(tag, NBT_SIZE)).min(self.slots() as i64);
        nbt::get_compound_list(tag, NBT_ITEMS)
            .iter()
            .filter_map(move |entry| {
                let entry = nbt::list_compound(entry);
                let slot = i64::from(entry.map_or(0, |entry| nbt::get_int(entry, NBT_SLOT)));
                (slot >= 0 && slot < load_count).then(|| {
                    let item = entry.and_then(|entry| nbt::get_compound(entry, NBT_ITEM));
                    (slot as usize, item)
                })
            })
    }

    /// 从 `inventory` compound 读回整个物品栏：先全部清空，再按 [`Self::saved_slots`] 放。
    /// `decode` 把物品 compound 变回物品堆（真实环境里是 `ItemStack::from_nbt(host, compound)`），
    /// 认不出来时返回 `None`，那个槽就是空的。
    /// Java: `deserializeNBT(provider, tag)`
    pub fn load_stacks<S>(
        &self,
        tag: &Compound,
        stacks: &mut [Option<S>],
        mut decode: impl FnMut(&Compound) -> Option<S>,
    ) {
        for stack in stacks.iter_mut() {
            *stack = None;
        }
        for (slot, item) in self.saved_slots(tag) {
            if let Some(target) = stacks.get_mut(slot) {
                *target = item.and_then(&mut decode);
            }
        }
    }

    /// 把整个物品栏写成 `inventory` compound：`{Size: int, Items: [{Slot: int, Item: {...}}, …]}`，
    /// 只列非空的槽。`encode` 把物品堆变成 compound（真实环境里是 `stack.to_nbt(host)`）；有一个
    /// 物品编码不了就整个返回 `None`，免得存出一份丢了东西的档。
    /// Java: `serializeNBT(provider)`
    pub fn save_stacks<S>(
        &self,
        stacks: &[Option<S>],
        mut encode: impl FnMut(&S) -> Option<Compound>,
    ) -> Option<Compound> {
        let slots = self.slots();
        let mut items = Vec::new();
        for (slot, stack) in stacks.iter().enumerate().take(slots) {
            let Some(stack) = stack else { continue };
            let mut entry = Compound::new();
            entry.insert(NBT_SLOT.into(), Tag::Int(i32::try_from(slot).ok()?));
            entry.insert(NBT_ITEM.into(), Tag::Compound(encode(stack)?));
            items.push(Tag::Compound(entry));
        }
        let mut tag = Compound::new();
        tag.insert(NBT_SIZE.into(), Tag::Int(i32::try_from(slots).ok()?));
        tag.insert(NBT_ITEMS.into(), Tag::List(items));
        Some(tag)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! 纯逻辑测试用的物品堆和规则：物品用名字表示，不需要 host。

    use super::*;

    /// 一堆名字是 `item` 的物品；`tag` 模拟组件（不同的 `tag` 不能叠在一起）。
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Pile {
        pub item: &'static str,
        pub count: u32,
        pub tag: u8,
    }

    pub(crate) fn stack(item: &'static str, count: u32) -> Pile {
        Pile {
            item,
            count,
            tag: 0,
        }
    }

    impl MachineStack for Pile {
        fn count(&self) -> u32 {
            self.count
        }
        fn with_count(&self, count: u32) -> Self {
            Pile {
                count,
                ..self.clone()
            }
        }
        fn same_item(&self, other: &Self) -> bool {
            self.item == other.item
        }
        fn same_item_same_components(&self, other: &Self) -> bool {
            self.item == other.item && self.tag == other.tag
        }
    }

    /// 按名字判断种类的规则；`extra` 是 EXTRA 槽唯一接受的物品（没有就都接受）。
    #[derive(Default)]
    pub(crate) struct Rules {
        pub extra: Option<&'static str>,
        pub upgrades_accepted: Option<&'static str>,
    }

    impl SlotItemRules<Pile> for Rules {
        fn max_stack_size(&self, _: &(), stack: &Pile) -> u32 {
            match stack.item {
                "battery" | "sword" | "fe_battery" => 1,
                "ender_pearl" => 16,
                _ => 64,
            }
        }
        fn is_si_battery(&self, _: &(), stack: &Pile) -> bool {
            stack.item == "battery"
        }
        fn is_emergency_charge(&self, _: &(), stack: &Pile) -> bool {
            stack.item == "redstone"
        }
        fn is_fe_dischargeable(&self, _: &(), stack: &Pile) -> bool {
            stack.item == "fe_battery"
        }
        fn is_upgrade(&self, _: &(), stack: &Pile) -> bool {
            stack.item.ends_with("_upgrade")
        }
        fn is_reactor_component(&self, _: &(), stack: &Pile) -> bool {
            stack.item == "uranium_rod"
        }
        fn is_rtg_pellet(&self, _: &(), stack: &Pile) -> bool {
            stack.item == "rtg_pellet"
        }
        fn is_turbine(&self, _: &(), stack: &Pile) -> bool {
            stack.item == "turbine"
        }
        fn is_valid_for_slot(&self, _: &(), _: usize, stack: &Pile, kind: SlotType) -> bool {
            match (kind, self.extra) {
                (SlotType::Extra, Some(only)) => stack.item == only,
                _ => true,
            }
        }
        fn accepts_upgrade(&self, _: &(), _: usize, stack: &Pile) -> bool {
            self.upgrades_accepted.is_none_or(|only| stack.item == only)
        }
    }
}

#[cfg(test)]
mod tests;
