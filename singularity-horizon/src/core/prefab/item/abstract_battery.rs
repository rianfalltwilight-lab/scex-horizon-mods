//! 电池物品基类的规则：电量怎么存、怎么充放、能不能堆叠、电量条怎么画。
//! Java: core/prefab/item/AbstractBattery.java（实现 core/api/item/IBatteryItem.java）
//!
//! 这里是纯逻辑，不依赖 host。物品堆怎么读写组件由 [`BatteryStack`] 决定：真实环境的实现在
//! `battery_item.rs`（Horizon 的 `ItemStack`），测试里是一个普通结构体。
//!
//! 电量存在数据组件 `mio_icif:battery_energy`（[`BatteryEnergy`]）里，每堆物品各存各的。
//! - **不可堆叠的电池**（`maxStackSize == 1`）：物品的默认组件里带着初始电量，所以一堆新的物品
//!   不带自己的组件值也有电量。
//! - **可堆叠的电池**（`maxStackSize > 1`）：没有默认组件；空电池不带电量组件，所以新的、合成的、
//!   放完电的电池是同一种物品堆，可以叠在一起。
//!
//! 和 Java 的一处写法不同：Java 的 `getEnergy(stack)` 在读到旧存档数据时会顺手把它搬进组件
//! （读操作有副作用）。Horizon 的物品堆是值，读不能改它。所以这里分成两个函数：
//! [`BatterySpec::energy`] 只读，[`BatterySpec::migrate_legacy`] 做搬迁。两者读出的电量相同；
//! 所有会改电量的函数先搬迁再算，和 Java 的调用顺序一致。

use crate::core::api::item::BatteryEnergy;
use crate::core::platform::java_math;

use super::consts::{BAR_COLOR_FULL, BAR_FULL_WIDTH, EMPTY_STACK_SIZE_MAX, EMPTY_STACK_SIZE_MIN};

/// 一堆电池物品：数量、电量组件、旧存档数据。
pub trait BatteryStack {
    /// 这一堆有几个。Java: `stack.getCount()`
    fn count(&self) -> u32;

    /// 生效的电量组件：这一堆自己的值；没有就用物品的默认值；被显式去掉或者都没有时为 `None`。
    /// Java: `stack.get(CoreDataComponents.BATTERY_ENERGY.get())`
    fn battery_energy(&self) -> Option<BatteryEnergy>;

    /// 设电量组件。值和物品的默认值相同时，这一堆不再带自己的值（和一堆新物品相同）。
    /// Java: `stack.set(CoreDataComponents.BATTERY_ENERGY.get(), value)`
    fn set_battery_energy(&mut self, value: BatteryEnergy);

    /// 去掉电量组件。物品有默认值时要记下“已去掉”，否则默认值会重新生效。
    /// Java: `stack.remove(CoreDataComponents.BATTERY_ENERGY.get())`
    fn remove_battery_energy(&mut self);

    /// 旧版可堆叠电池存在 `minecraft:custom_data` 里的电量。没有这个键时为 `None`。
    /// Java: `customData.contains("energy")` 时的 `customData.copyTag().getLong("energy")`
    fn legacy_energy(&self) -> Option<i64>;

    /// 删掉 `minecraft:custom_data` 里的旧电量键。
    /// Java: `AbstractBattery.dropLegacyEnergyKey(stack)`
    fn drop_legacy_energy(&mut self);

    /// 耐久损耗。更早的不可堆叠电池用它表示用掉的电量。Java: `stack.getDamageValue()`
    fn damage(&self) -> i64;

    /// 不看电量时这一堆的堆叠上限（物品的 `max_stack_size` 组件）。
    /// Java: `Item.getMaxStackSize(stack)`（`super.getMaxStackSize(stack)`）
    fn base_max_stack_size(&self) -> u32;
}

/// 一种电池的参数。Java: `AbstractBattery` 的构造函数实参和由它们算出的字段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatterySpec {
    /// Java: `maxEnergy` = `Math.max(0, maxEnergy)`
    max_energy: i64,
    /// Java: `chargeRate`
    charge_rate: i64,
    /// Java: `stackable` = `maxStackSize > 1`
    stackable: bool,
    /// Java: `emptyStackSize`
    empty_stack_size: u32,
    /// 物品声明里的堆叠上限。Java: `properties.stacksTo(…)` 的实参
    item_max_stack_size: u32,
    /// 物品的默认电量组件；可堆叠的电池没有。Java: `buildProperties` 里的 `.component(…)`
    default_energy: Option<BatteryEnergy>,
    /// 能不能给机器和别的物品供电。电池能；电动工具不能。
    provides_energy: bool,
}

impl BatterySpec {
    /// 不可堆叠的电池。
    /// Java: `AbstractBattery(properties, maxEnergy, initialEnergy, chargeRate)`
    #[inline]
    pub const fn single(max_energy: i64, initial_energy: i64, charge_rate: i64) -> Self {
        Self::stacking(max_energy, initial_energy, charge_rate, 1)
    }

    /// Java: `AbstractBattery(properties, maxEnergy, initialEnergy, chargeRate, maxStackSize)`
    #[inline]
    pub const fn stacking(
        max_energy: i64,
        initial_energy: i64,
        charge_rate: i64,
        max_stack_size: i32,
    ) -> Self {
        Self::stacking_when_empty(
            max_energy,
            initial_energy,
            charge_rate,
            max_stack_size,
            max_stack_size,
        )
    }

    /// 只有空的时候能堆叠到 `empty_stack_size` 的电池（0.1.10.3）。`max_stack_size` 为 1 时仍按
    /// 不可堆叠的方式存电量：默认组件带着 `initial_energy`，旧存档里的电量不丢。
    /// Java: `AbstractBattery(properties, maxEnergy, initialEnergy, chargeRate, maxStackSize, emptyStackSize)`
    pub const fn stacking_when_empty(
        max_energy: i64,
        initial_energy: i64,
        charge_rate: i64,
        max_stack_size: i32,
        empty_stack_size: i32,
    ) -> Self {
        let capacity = if max_energy < 0 { 0 } else { max_energy };
        let stackable = max_stack_size > 1;
        // Java: `Math.clamp(Math.max(maxStackSize, emptyStackSize), 1, 99)`
        let wanted = if max_stack_size > empty_stack_size {
            max_stack_size
        } else {
            empty_stack_size
        };
        let empty = if wanted < EMPTY_STACK_SIZE_MIN as i32 {
            EMPTY_STACK_SIZE_MIN
        } else if wanted > EMPTY_STACK_SIZE_MAX as i32 {
            EMPTY_STACK_SIZE_MAX
        } else {
            wanted as u32
        };
        // Java: buildProperties。可堆叠：`stacksTo(maxStackSize)`，没有默认组件。
        // 不可堆叠：`stacksTo(1)`，默认组件 `new BatteryEnergy(clamp(initialEnergy, 0, max(0, maxEnergy)), maxEnergy)`
        // （第二个实参是没有夹过的 maxEnergy）。
        let default_energy = if stackable {
            None
        } else {
            let initial = if initial_energy < 0 {
                0
            } else if initial_energy > capacity {
                capacity
            } else {
                initial_energy
            };
            Some(BatteryEnergy::new(initial, max_energy))
        };
        Self {
            max_energy: capacity,
            charge_rate,
            stackable,
            empty_stack_size: empty,
            item_max_stack_size: if stackable { max_stack_size as u32 } else { 1 },
            default_energy,
            provides_energy: true,
        }
    }

    /// 同样的参数，但不对外供电：电动工具（Java `IElectricToolItem`）。
    // Java: core/api/item/BatteryTransfer.java canProvideExternally / isEquipment；
    //       core/prefab/item/BatteryElectricAdapter.java ElectricItemWrapper.canProvideEnergy
    //       （0.1.11.194：工具从不给机器和别的物品供电）
    #[inline]
    pub const fn not_providing(mut self) -> Self {
        self.provides_energy = false;
        self
    }

    // ------------------------------------------------------------ 参数

    /// 容量，EU。Java: `getMaxEnergy()` / `getMaxEnergy(stack)`
    #[inline]
    pub const fn max_energy(&self) -> i64 {
        self.max_energy
    }

    /// 充放电速率，EU/t。Java: `getChargeRate()` / `getChargeRate(stack)`
    #[inline]
    pub const fn charge_rate(&self) -> i64 {
        self.charge_rate
    }

    /// Java: `isStackable()`
    #[inline]
    pub const fn is_stackable(&self) -> bool {
        self.stackable
    }

    /// 空电池的堆叠上限（1 = 从不堆叠）。Java: `getEmptyStackSize()`
    #[inline]
    pub const fn empty_stack_size(&self) -> u32 {
        self.empty_stack_size
    }

    /// 物品声明里要写的堆叠上限（`minecraft:max_stack_size`）。
    #[inline]
    pub const fn item_max_stack_size(&self) -> u32 {
        self.item_max_stack_size
    }

    /// 物品声明里要写的默认电量组件；可堆叠的电池没有。
    #[inline]
    pub const fn default_energy(&self) -> Option<BatteryEnergy> {
        self.default_energy
    }

    /// 能不能给机器和别的物品供电。
    #[inline]
    pub const fn provides_energy(&self) -> bool {
        self.provides_energy
    }

    // ------------------------------------------------------------ 读

    /// 这一堆存着的电量，夹在 `0..=max_energy`。只读，不搬迁旧数据。Java: `getEnergy(stack)`
    pub fn energy<S: BatteryStack + ?Sized>(&self, stack: &S) -> i64 {
        // Java: `Math.clamp(readStoredEnergy(stack), 0L, Math.max(0, getMaxEnergy(stack)))`
        self.read_stored(stack).clamp(0, self.max_energy)
    }

    /// Java: `readStoredEnergy(stack)` 去掉搬迁的部分。
    fn read_stored<S: BatteryStack + ?Sized>(&self, stack: &S) -> i64 {
        match stack.battery_energy() {
            Some(data) => data.energy,
            None => self.legacy_energy(stack),
        }
    }

    /// 旧存档的电量。Java: `readLegacyEnergy(stack)` 的返回值。
    fn legacy_energy<S: BatteryStack + ?Sized>(&self, stack: &S) -> i64 {
        if self.stackable {
            // Java: 没有 CUSTOM_DATA 或者里面没有 "energy" 键时是 0。
            stack.legacy_energy().unwrap_or(0)
        } else {
            // Java: `maxEnergy - Math.max(0, stack.getDamageValue())`
            self.max_energy - stack.damage().max(0)
        }
    }

    /// 把旧存档的电量搬进组件（只在没有电量组件、旧电量大于 0 时）。返回有没有改动这一堆。
    /// Java: `readLegacyEnergy` 里的 `if (legacy > 0) migrateLegacyEnergy(stack, legacy)`
    pub fn migrate_legacy<S: BatteryStack + ?Sized>(&self, stack: &mut S) -> bool {
        if stack.battery_energy().is_some() {
            return false;
        }
        let legacy = self.legacy_energy(stack);
        if legacy <= 0 {
            return false;
        }
        // Java: migrateLegacyEnergy
        let migrated = legacy.clamp(0, self.max_energy);
        stack.set_battery_energy(BatteryEnergy::new(migrated, self.max_energy));
        // 不删这个键的话，电量放到 0、组件被去掉以后，旧电量会回来。
        if self.stackable {
            stack.drop_legacy_energy();
        }
        true
    }

    /// 先搬迁旧数据再读电量：Java 的 `getEnergy(stack)` 连同它的副作用。
    fn energy_migrating<S: BatteryStack + ?Sized>(&self, stack: &mut S) -> i64 {
        self.migrate_legacy(stack);
        self.energy(stack)
    }

    /// Java: `isFull(stack)`
    #[inline]
    pub fn is_full<S: BatteryStack + ?Sized>(&self, stack: &S) -> bool {
        self.energy(stack) >= self.max_energy
    }

    /// Java: `isEmpty(stack)`
    #[inline]
    pub fn is_empty<S: BatteryStack + ?Sized>(&self, stack: &S) -> bool {
        self.energy(stack) <= 0
    }

    /// 没充满就算“有损耗”。Java: `isDamaged(stack)`
    #[inline]
    pub fn is_damaged<S: BatteryStack + ?Sized>(&self, stack: &S) -> bool {
        self.energy(stack) < self.max_energy
    }

    /// 剩余电量的比例，0.0 到 1.0。Java: `getDurabilityPercent(stack)`
    #[inline]
    pub fn durability_percent<S: BatteryStack + ?Sized>(&self, stack: &S) -> f32 {
        if self.max_energy <= 0 {
            0.0
        } else {
            self.energy(stack) as f32 / self.max_energy as f32
        }
    }

    // ------------------------------------------------------------ 写

    /// 直接设电量，夹在 `0..=max_energy`。几个空电池叠在一起时不能充成有电的（否则每个都
    /// 得到这些电）。Java: `setEnergy(stack, energy)`
    pub fn set_energy<S: BatteryStack + ?Sized>(&self, stack: &mut S, energy: i64) {
        let energy = energy.min(self.max_energy).max(0);
        if energy > 0 && self.empty_stack_size > 1 && stack.count() > 1 {
            return;
        }
        self.write_stored(stack, energy);
    }

    /// Java: `writeStoredEnergy(stack, energy)`
    fn write_stored<S: BatteryStack + ?Sized>(&self, stack: &mut S, energy: i64) {
        if self.stackable && energy <= 0 {
            // 0.1.10.3：空的可堆叠电池不带电量数据，这样才能和新电池叠在一起。
            stack.remove_battery_energy();
            stack.drop_legacy_energy();
            return;
        }
        stack.set_battery_energy(BatteryEnergy::new(energy, self.max_energy));
    }

    /// 充电，返回实际充进去的量。一堆多于一个时不充。Java: `addEnergy(stack, amount)`
    pub fn add_energy<S: BatteryStack + ?Sized>(&self, stack: &mut S, amount: i64) -> i64 {
        if stack.count() != 1 || amount <= 0 {
            return 0;
        }
        let current = self.energy_migrating(stack);
        let accepted = amount.min((self.max_energy - current).max(0));
        if accepted == 0 {
            return 0;
        }
        self.set_energy(stack, current + accepted);
        self.energy(stack) - current
    }

    /// 放电，返回实际放出的量。一堆多于一个时不放。Java: `extractEnergy(stack, amount)`
    pub fn extract_energy<S: BatteryStack + ?Sized>(&self, stack: &mut S, amount: i64) -> i64 {
        if stack.count() != 1 || amount <= 0 {
            return 0;
        }
        let current = self.energy_migrating(stack);
        let extracted = amount.min(current);
        if extracted == 0 {
            return 0;
        }
        self.set_energy(stack, current - extracted);
        current - self.energy(stack)
    }

    /// 合成出来的电池：已经有电的不动，否则写成 0（可堆叠的就是不带电量组件）。
    /// Java: `onCraftedBy(stack, level, player)`
    pub fn on_crafted<S: BatteryStack + ?Sized>(&self, stack: &mut S) {
        if self.energy_migrating(stack) > 0 {
            return;
        }
        self.set_energy(stack, 0);
    }

    /// 创造模式物品栏、配方查看器里的那一个：电量为 0。传进来的应该是一堆新的物品。
    /// Java: `getDefaultInstance()` = `new ItemStack(this)` 之后 `setEnergy(stack, 0)`
    #[inline]
    pub fn make_default_instance<S: BatteryStack + ?Sized>(&self, stack: &mut S) {
        self.set_energy(stack, 0);
    }

    /// 物品堆读档、收到、复制之后的整理：旧版本给可堆叠电池写过显式的 0 电量，这样的电池和新的
    /// 叠不到一起，这里把它去掉；已经搬迁过的、或者是 0 的旧电量键也删掉。
    /// Java: `verifyComponentsAfterLoad(stack)`
    pub fn verify_components_after_load<S: BatteryStack + ?Sized>(&self, stack: &mut S) {
        if !self.stackable {
            return;
        }
        let mut data = stack.battery_energy();
        if data.is_some_and(|data| data.energy <= 0) {
            stack.remove_battery_energy();
            data = None;
        }
        if let Some(legacy) = stack.legacy_energy()
            && (data.is_some() || legacy <= 0)
        {
            stack.drop_legacy_energy();
        }
    }

    // ------------------------------------------------------------ 堆叠和电量条

    /// 这一堆的堆叠上限：空电池能叠到 [`Self::empty_stack_size`]；有电的不能再变多，所以两个有电
    /// 的电池（即使电量相同）不会合并。Java: `getMaxStackSize(stack)`
    pub fn max_stack_size<S: BatteryStack + ?Sized>(&self, stack: &S) -> u32 {
        let base = stack.base_max_stack_size();
        if self.empty_stack_size <= 1 {
            return base;
        }
        if self.energy(stack) > 0 {
            return base.min(stack.count()).max(1);
        }
        base.max(self.empty_stack_size)
    }

    /// 电量条的宽度，0 到 13。Java: `getBarWidth(stack)`
    pub fn bar_width<S: BatteryStack + ?Sized>(&self, stack: &S) -> i32 {
        if self.max_energy <= 0 {
            return 0;
        }
        // Java: `(int) Math.round(13.0 * currentEnergy / max)`
        java_math::round(BAR_FULL_WIDTH * self.energy(stack) as f64 / self.max_energy as f64) as i32
    }

    /// 电量条的颜色 `0xRRGGBB`：满电是绿，没电是红。Java: `getBarColor(stack)`
    pub fn bar_color<S: BatteryStack + ?Sized>(&self, stack: &S) -> u32 {
        // Java: `float ratio = max <= 0 ? 0.0F : (float) currentEnergy / max;`
        let ratio = self.durability_percent(stack);
        // Java: `Math.round(255 * (1.0F - ratio))`、`Math.round(255 * ratio)`
        let red = java_math::round_f32(BAR_COLOR_FULL * (1.0 - ratio)) as u32;
        let green = java_math::round_f32(BAR_COLOR_FULL * ratio) as u32;
        (red << 16) | (green << 8)
    }
}

/// 提示文字里的 EU 数量，三位一组用逗号分开。
/// Java: `AbstractBattery.formatEu(eu)` = `String.format(Locale.ROOT, "%,d", eu)`
pub fn format_eu(eu: i64) -> String {
    let digits = eu.unsigned_abs().to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if eu < 0 {
        text.push('-');
    }
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// 测试用的物品堆：按 Java `ItemStack` 的组件规则（自己的值、默认值、显式去掉）读写。
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Pile {
        pub count: u32,
        /// 这一堆自己的电量组件值。
        pub own: Option<BatteryEnergy>,
        /// 默认组件被显式去掉了（Java 组件补丁里的 `!mio_icif:battery_energy`）。
        pub removed: bool,
        /// 物品的默认电量组件。
        pub default: Option<BatteryEnergy>,
        /// `minecraft:custom_data` 里的旧电量键。
        pub custom_energy: Option<i64>,
        pub damage: i64,
        pub base_max_stack_size: u32,
    }

    impl Pile {
        /// 一堆新的物品。Java: `new ItemStack(item)`
        pub(crate) fn fresh(spec: &BatterySpec) -> Self {
            Self {
                count: 1,
                own: None,
                removed: false,
                default: spec.default_energy(),
                custom_energy: None,
                damage: 0,
                base_max_stack_size: spec.item_max_stack_size(),
            }
        }

        pub(crate) fn with_count(mut self, count: u32) -> Self {
            self.count = count;
            self
        }

        /// Java: `ItemStack.isSameItemSameComponents(a, b)`（同一种物品时比较组件补丁）。
        pub(crate) fn same_components(&self, other: &Self) -> bool {
            self.own == other.own
                && self.removed == other.removed
                && self.custom_energy == other.custom_energy
                && self.damage == other.damage
        }
    }

    impl BatteryStack for Pile {
        fn count(&self) -> u32 {
            self.count
        }
        fn battery_energy(&self) -> Option<BatteryEnergy> {
            if self.removed {
                return None;
            }
            self.own.or(self.default)
        }
        fn set_battery_energy(&mut self, value: BatteryEnergy) {
            self.removed = false;
            self.own = (self.default != Some(value)).then_some(value);
        }
        fn remove_battery_energy(&mut self) {
            self.own = None;
            self.removed = self.default.is_some();
        }
        fn legacy_energy(&self) -> Option<i64> {
            self.custom_energy
        }
        fn drop_legacy_energy(&mut self) {
            self.custom_energy = None;
        }
        fn damage(&self) -> i64 {
            self.damage
        }
        fn base_max_stack_size(&self) -> u32 {
            self.base_max_stack_size
        }
    }
}

#[cfg(test)]
mod tests;
