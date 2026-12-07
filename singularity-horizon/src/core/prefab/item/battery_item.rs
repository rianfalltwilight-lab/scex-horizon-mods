//! 电池物品接到 Horizon 上的部分：数据组件的读写、`ITEM_ENERGY` capability、电量条。
//! Java: core/prefab/item/AbstractBattery.java（组件读写、`isBarVisible` / `getBarWidth` / `getBarColor`）、
//!       core/runtime/energy/BatteryFeCapability.java、
//!       common/registry/mio_icif_capacities.java registerBatteryItemCapabilities
//!       （`event.registerItem(Capabilities.EnergyStorage.ITEM, (stack, ctx) -> BatteryFeCapability.create(stack), item)`）
//!
//! 规则都在 [`BatterySpec`]（`abstract_battery.rs`）和 `battery_fe_capability.rs` 里，这里只做胶水：
//! - [`HostBatteryStack`] 让 Horizon 的 `ItemStack` 按 Java `ItemStack` 的组件规则读写
//!   （自己的值、物品的默认值、显式去掉）。
//! - [`BatteryItemEnergy`] 回答 `horizon:item_energy`。Horizon 的处理器不持有物品堆：每次调用从
//!   物品所在的位置读出来，算完用 `ItemPlace::exchange` 换回去，写操作在调用方的事务里，事务回滚
//!   时物品恢复原样（Java 的 `simulate = true`）。
//! - [`BatteryPart`] 画电量条。
//!
//! Java 版有、这里还没有的行为见 PORTING.md“电池物品基类”：按电量变化的堆叠上限、读档整理、
//! 提示文字、右键给装备充电、自动充电。

use mod_api::{
    ClientHost, Component, Compound, EnergyHandler, Host, ITEM_ENERGY, ItemBarEvent, ItemPart,
    ItemPlace, ItemResource, ItemStack, Registrar, ServerHost, Tag, Transaction,
};

use crate::core::api::item::BatteryEnergy;
use crate::core::platform::nbt;
use crate::core::runtime::energy::battery_fe_capability;
use crate::ids;

use super::abstract_battery::{BatterySpec, BatteryStack};
use super::consts::{CUSTOM_DATA_COMPONENT, LEGACY_ENERGY_KEY};

/// 数据组件 `mio_icif:battery_energy` 的描述：`stack.get(&BATTERY_ENERGY)` 读这一堆自己的值。
// Java: core/platform/neoforge/CoreDataComponents.java BATTERY_ENERGY
pub const BATTERY_ENERGY: BatteryEnergyComponent = BatteryEnergyComponent;

/// 见 [`BATTERY_ENERGY`]。
#[derive(Clone, Copy, Debug, Default)]
pub struct BatteryEnergyComponent;

impl Component for BatteryEnergyComponent {
    type Value = BatteryEnergy;

    fn id(&self) -> &str {
        ids::components::BATTERY_ENERGY
    }

    fn decode(&self, value: &Tag) -> Option<BatteryEnergy> {
        BatteryEnergy::from_tag(value)
    }

    fn encode(&self, value: BatteryEnergy) -> Tag {
        value.to_tag()
    }
}

/// 原版的 `minecraft:custom_data`，按原样的 NBT 读写。
struct CustomData;

impl Component for CustomData {
    type Value = Compound;

    fn id(&self) -> &str {
        CUSTOM_DATA_COMPONENT
    }

    fn decode(&self, value: &Tag) -> Option<Compound> {
        match value {
            Tag::Compound(value) => Some(value.clone()),
            _ => None,
        }
    }

    fn encode(&self, value: Compound) -> Tag {
        Tag::Compound(value)
    }
}

/// 一堆物品加上能查物品默认组件的 host：[`BatteryStack`] 在 Horizon 上的实现。
pub struct HostBatteryStack<'a, H: Host + ?Sized> {
    host: &'a H,
    stack: ItemStack,
}

impl<'a, H: Host + ?Sized> HostBatteryStack<'a, H> {
    /// 包住一堆物品。改动只发生在这份副本上，用 [`Self::into_stack`] 取回。
    #[inline]
    pub fn new(host: &'a H, stack: ItemStack) -> Self {
        Self { host, stack }
    }

    /// 这一堆物品现在的样子。
    #[inline]
    pub fn stack(&self) -> &ItemStack {
        &self.stack
    }

    /// 取回物品堆。
    #[inline]
    pub fn into_stack(self) -> ItemStack {
        self.stack
    }

    /// 这一堆自己的组件补丁。
    #[inline]
    fn patch(&self) -> Option<&Compound> {
        self.stack
            .components()
            .map(|components| components.as_nbt())
    }

    /// 物品的默认电量组件。
    fn default_energy(&self) -> Option<BatteryEnergy> {
        self.host
            .item_default_component(self.stack.item(), ids::components::BATTERY_ENERGY)
            .as_ref()
            .and_then(BatteryEnergy::from_tag)
    }

    /// `minecraft:custom_data` 里的内容。
    fn custom_data(&self) -> Option<&Compound> {
        match self.patch()?.get(&CUSTOM_DATA_COMPONENT.into()) {
            Some(Tag::Compound(data)) => Some(data),
            _ => None,
        }
    }
}

impl<H: Host + ?Sized> BatteryStack for HostBatteryStack<'_, H> {
    fn count(&self) -> u32 {
        self.stack.count()
    }

    fn battery_energy(&self) -> Option<BatteryEnergy> {
        if let Some(patch) = self.patch() {
            if let Some(own) = patch.get(&ids::components::BATTERY_ENERGY.into()) {
                return BatteryEnergy::from_tag(own);
            }
            if patch.contains_key(&ids::components::BATTERY_ENERGY_REMOVED.into()) {
                return None;
            }
        }
        self.default_energy()
    }

    fn set_battery_energy(&mut self, value: BatteryEnergy) {
        // Java 的 `PatchedDataComponentMap.set`：新值等于物品的默认值时，补丁里不留这一项。
        // 这样充回默认电量的电池和一堆新物品相同，能叠在一起。
        if self.default_energy() == Some(value) {
            self.stack.remove(&BATTERY_ENERGY);
        } else {
            // 只有 `minecraft:damage` 会被拒绝，这个组件不会。
            let _ = self.stack.set(&BATTERY_ENERGY, value);
        }
    }

    fn remove_battery_energy(&mut self) {
        if self.default_energy().is_some() {
            // Java 的 `PatchedDataComponentMap.remove`：物品有默认值时补丁里记一条“已去掉”。
            let mut removal = Compound::new();
            removal.insert(
                ids::components::BATTERY_ENERGY_REMOVED.into(),
                Tag::Compound(Compound::new()),
            );
            let _ = self.stack.apply_components(&removal);
        } else {
            self.stack.remove(&BATTERY_ENERGY);
        }
    }

    fn legacy_energy(&self) -> Option<i64> {
        let data = self.custom_data()?;
        data.contains_key(&LEGACY_ENERGY_KEY.into())
            .then(|| nbt::get_long(data, LEGACY_ENERGY_KEY))
    }

    fn drop_legacy_energy(&mut self) {
        let Some(data) = self.custom_data() else {
            return;
        };
        if !data.contains_key(&LEGACY_ENERGY_KEY.into()) {
            return;
        }
        // Java: `CustomData.update(DataComponents.CUSTOM_DATA, stack, tag -> tag.remove("energy"))`。
        // 原版在更新后的标签为空时去掉整个组件（本仓库不能带原版源码，这一条没有对照源码核对）。
        let mut data = data.clone();
        data.remove(&LEGACY_ENERGY_KEY.into());
        if data.is_empty() {
            self.stack.remove(&CustomData);
        } else {
            let _ = self.stack.set(&CustomData, data);
        }
    }

    fn damage(&self) -> i64 {
        i64::from(self.stack.damage())
    }

    fn base_max_stack_size(&self) -> u32 {
        // 和 `inventory::item_port::max_stack_size` 相同的规则：这一堆自己的
        // `minecraft:max_stack_size`，否则物品的默认值，都没有时是 1。
        const COMPONENT: &str = "minecraft:max_stack_size";
        const REMOVED: &str = "!minecraft:max_stack_size";
        if let Some(patch) = self.patch() {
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
        self.host.max_stack_size(self.stack.item()).unwrap_or(1)
    }
}

/// 一个位置上的电池的 FE 接口。Java: `BatteryFeCapability`
///
/// FE 数量在 Horizon 是 `u32`，Java 是 `int`：超过 `Integer.MAX_VALUE` 的请求按
/// `Integer.MAX_VALUE` 处理；读数和 Java 一样最多是 2147483644。
pub struct BatteryItemEnergy {
    place: ItemPlace,
    spec: BatterySpec,
}

impl BatteryItemEnergy {
    /// `place` 上那个电池的 FE 接口。
    #[inline]
    pub fn new(place: ItemPlace, spec: BatterySpec) -> Self {
        Self { place, spec }
    }

    /// 读出这个位置上的电池。位置空了、或者变成了一堆多个时为 `None`
    /// （Java 的 `BatteryFeCapability.create` 只给单个物品）。
    fn single(&self, host: &mut dyn ServerHost) -> Option<ItemStack> {
        self.place.stack(host).filter(|stack| stack.count() == 1)
    }

    /// 在这个位置的电池上做一次充或放，改了就在事务 `tx` 里把物品换回去。返回动了多少 FE。
    fn transfer(
        &self,
        host: &mut dyn ServerHost,
        tx: &Transaction,
        amount: u32,
        receive: bool,
    ) -> u32 {
        let Some(stack) = self.single(host) else {
            return 0;
        };
        let requested = i32::try_from(amount).unwrap_or(i32::MAX);
        let (moved, changed) = {
            let mut battery = HostBatteryStack::new(&*host, stack);
            let moved = if receive {
                battery_fe_capability::receive_energy(&self.spec, &mut battery, requested, false)
            } else {
                battery_fe_capability::extract_energy(&self.spec, &mut battery, requested, false)
            };
            (moved, battery.into_stack())
        };
        if moved <= 0 {
            return 0;
        }
        if self
            .place
            .exchange(host, tx, &ItemResource::of(&changed), 1)
            != 1
        {
            return 0;
        }
        moved.unsigned_abs()
    }
}

impl EnergyHandler for BatteryItemEnergy {
    /// Java: `getEnergyStored()`
    fn amount(&self, host: &mut dyn ServerHost) -> u32 {
        let Some(stack) = self.single(host) else {
            return 0;
        };
        let battery = HostBatteryStack::new(&*host, stack);
        battery_fe_capability::energy_stored(&self.spec, &battery).unsigned_abs()
    }

    /// Java: `getMaxEnergyStored()`
    fn capacity(&self, _: &mut dyn ServerHost) -> u32 {
        battery_fe_capability::max_energy_stored(&self.spec).unsigned_abs()
    }

    /// Java: `receiveEnergy(maxReceive, false)`
    fn insert(&self, host: &mut dyn ServerHost, tx: &Transaction, amount: u32) -> u32 {
        self.transfer(host, tx, amount, true)
    }

    /// Java: `extractEnergy(maxExtract, false)`
    fn extract(&self, host: &mut dyn ServerHost, tx: &Transaction, amount: u32) -> u32 {
        self.transfer(host, tx, amount, false)
    }
}

/// 电池物品的 Part：电量条。
pub struct BatteryPart {
    /// 这种电池的参数。
    pub spec: BatterySpec,
}

#[mod_api::horizon_part]
impl ItemPart for BatteryPart {
    /// 电量条一直显示，宽度和颜色按电量算。
    /// Java: `isBarVisible` = true、`getBarWidth`、`getBarColor`
    fn item_bar(&self, host: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        let battery = HostBatteryStack::new(host, event.stack.clone());
        *event.bar = Some((self.spec.bar_width(&battery), self.spec.bar_color(&battery)));
    }
}

/// 把一种物品注册成电池：电量条，以及对外的 FE 接口（`horizon:item_energy`）。
/// 在 `Hooks::register` 里调用。物品本身的声明（堆叠上限、不可堆叠电池的默认电量组件）在
/// `data/` 里，要和 [`BatterySpec::item_max_stack_size`]、[`BatterySpec::default_energy`] 一致。
// Java: common/registry/mio_icif_capacities.java registerBatteryItemCapabilities
pub fn register_battery(registrar: &mut dyn Registrar, item: &str, spec: BatterySpec) {
    let key = registrar.item_key(item);
    registrar.item_part(key, BatteryPart { spec });
    registrar.item_capability(&ITEM_ENERGY, item, move |host, place| {
        // Java: `BatteryFeCapability.create(stack)`：一堆多个时没有这个 capability。
        let stack = place.stack(host)?;
        if stack.count() != 1 {
            return None;
        }
        let handler: Box<dyn EnergyHandler> = Box::new(BatteryItemEnergy::new(place.clone(), spec));
        Some(handler)
    });
}

#[cfg(test)]
mod tests;
