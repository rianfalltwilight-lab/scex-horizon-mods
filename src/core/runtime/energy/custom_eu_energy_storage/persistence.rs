//! 从 `custom_eu_energy_storage.rs` 拆出来的“存档”一段（每个文件不超过 600 行），内容没有变。
//! Java: core/runtime/energy/CustomEUEnergyStorage.java 的余额在
//!       core/prefab/blockentity/AbstractEnergyBlockEntity.java、core/prefab/component/EnergyComponent.java、
//!       core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java 里的读写

use mod_api::{Compound, Tag};

use crate::core::platform::nbt;
use crate::core::runtime::energy::consts::{NBT_CABLE_TIER, NBT_ENERGY, NBT_ENERGY_FRACTION};

use super::{CustomEuEnergyStorage, EuStorageError, SavedEnergyTag};

impl CustomEuEnergyStorage {
    // ------------------------------------------------------------ 存档

    /// 写余额的两个键：`energy`（long）和 `scex_energy_fraction`（long）。有托管未结算时不能存。
    // Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
    // Java: core/prefab/component/EnergyComponent.java save
    pub fn save_balance(&self, tag: &mut Compound) -> Result<(), EuStorageError> {
        let fraction = self.saved_fraction()?;
        tag.insert(NBT_ENERGY.into(), Tag::Long(self.amount()));
        tag.insert(NBT_ENERGY_FRACTION.into(), Tag::Long(fraction));
        Ok(())
    }

    /// 写 `cable_tier`（等级的内部名）。Java 只写不读：等级由方块类型决定。
    // Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
    pub fn save_cable_tier(&self, tag: &mut Compound) {
        tag.insert(
            NBT_CABLE_TIER.into(),
            Tag::String(self.cable_tier.name().into()),
        );
    }

    /// 读余额：先 `energy`（没有这个键就不动余额），再 `scex_energy_fraction`（没有就是 0）。
    /// 容量要在调用前设好：不归电网管的储能会把余额夹到容量以内。
    // Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java loadAdditional（`SavedEnergyTag::LongOrInt`）
    // Java: core/prefab/component/EnergyComponent.java load（`SavedEnergyTag::AnyNumeric`）
    pub fn load_balance(
        &mut self,
        tag: &Compound,
        accepted: SavedEnergyTag,
    ) -> Result<(), EuStorageError> {
        if let Some(energy) = saved_energy(tag, accepted) {
            self.set_energy(energy)?;
        }
        self.load_fraction(nbt::get_long(tag, NBT_ENERGY_FRACTION))
    }

    /// 加工机的读法：`energy` 是任何数值标签都认，超过容量的余额保留（见
    /// [`Self::set_energy_keeping_excess`]）。要在升级算完、容量定下来之后调用。
    // Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java loadAdditional 末尾
    pub fn load_balance_keeping_excess(&mut self, tag: &Compound) -> Result<(), EuStorageError> {
        if let Some(saved) = saved_energy(tag, SavedEnergyTag::AnyNumeric) {
            self.set_energy_keeping_excess(saved)?;
        }
        self.load_fraction(nbt::get_long(tag, NBT_ENERGY_FRACTION))
    }
}

/// 存档里的 `energy`，按 `accepted` 认标签类型；不认的类型和不存在都是 `None`（余额不动）。
fn saved_energy(tag: &Compound, accepted: SavedEnergyTag) -> Option<i64> {
    let value = tag.get(&NBT_ENERGY.into())?;
    match (accepted, value) {
        (SavedEnergyTag::LongOrInt, Tag::Long(energy)) => Some(*energy),
        (SavedEnergyTag::LongOrInt, Tag::Int(energy)) => Some(i64::from(*energy)),
        (SavedEnergyTag::LongOrInt, _) => None,
        (SavedEnergyTag::AnyNumeric, value) => nbt::numeric_as_long(value),
    }
}
