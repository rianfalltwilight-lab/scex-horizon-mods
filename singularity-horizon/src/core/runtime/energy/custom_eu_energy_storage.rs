//! EU 储能：一个余额加上它的容量、输入输出速率和电压等级。
//! Java: core/runtime/energy/CustomEUEnergyStorage.java、core/runtime/energy/InternalPaymentLedger.java
//!
//! 纯数据，不依赖 host。和 Java 版的对应关系：
//! - 余额是 [`EnergyAmount`]（整数 EU + 52 位小数），对应 Java 的 `energy` 和 `scexFraction` 两个字段。
//!   整数接口（`receive`、`extract`、`consume_energy_internal`……）只动整数部分，小数部分原样保留。
//! - EU 数量一律 `i64`（Java 的 `long`）。Java 把不合法的请求量（`<= 0`）当成 0，这里也一样。
//! - Java 抛异常的地方返回 [`EuStorageError`]。
//! - Java 在余额变化时把所在区块标成未保存（`chunk.setUnsaved(true)`）。这里只记一个标志，
//!   由持有它的方块实体用 [`CustomEuEnergyStorage::take_dirty`] 取走后去通知 host。
//! - 线程检查没有搬：`&mut self` 已经保证同一时刻只有一个使用者。
//!
//! 没有搬的部分（属于电网引擎，随 `IndependentSiEnergy` 做）：`NetworkCell` 镜像、
//! `scexNetworkQuote`、`scexCommitNetwork`。“只读外壳”（`scexViewedStorage`）不需要：对外端口是
//! 单独的类型（`energy_port.rs`）。`triggerOverloadExplosion` 要动世界，随方块实体基类做，这里只有
//! 威力公式 [`CustomEuEnergyStorage::explosion_power`]。

use std::fmt;

use crate::core::api::energy::storage::CableTier;

use super::consts::{
    EXPLOSION_POWER_BASE, EXPLOSION_POWER_PER_TIER, EXPLOSION_POWER_RATING_DIVISOR,
};
use super::engine::{EnergyAmount, EnergyAmountError};

// 每个文件不超过 600 行：存档读写在 `persistence.rs`，整数 / 带小数的进出在 `transfer.rs`。
mod persistence;
mod transfer;

/// 有托管未结算时不允许做的操作。名字取自 Java 异常消息的前半句。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GuardedOperation {
    /// Java: `"Ownership change"`
    OwnershipChange,
    /// Java: `"Absolute balance replacement"`
    AbsoluteBalanceReplacement,
    /// Java: `"Save"`
    Save,
    /// Java: `"Fraction load"`
    FractionLoad,
}

impl GuardedOperation {
    const fn name(self) -> &'static str {
        match self {
            Self::OwnershipChange => "Ownership change",
            Self::AbsoluteBalanceReplacement => "Absolute balance replacement",
            Self::Save => "Save",
            Self::FractionLoad => "Fraction load",
        }
    }
}

/// Java 版抛出的几种异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EuStorageError {
    /// Java: `scexRequireNoPayment` 的 `IllegalStateException(operation + " during pending internal payment")`
    PendingPayment(GuardedOperation),
    /// Java: `scexGenerateEnergy` / `scexConsumeEnergy` 的
    /// `IllegalStateException("Fractional … requires independent ownership")`
    NotNetworkControlled,
    /// Java: `scexReserveInternal` 的 `IllegalArgumentException("Payment must be positive")`
    NonPositivePayment,
    /// Java: `scexTransferFe` 的 `IllegalStateException("FE input would consume internal payment escrow")`
    EscrowRoom,
    /// Java: `FeLedger.eu` 的 `IllegalArgumentException("Negative FE")`
    NegativeFe,
    /// `EnergyAmount` 的运算失败（溢出，或者扣成负数）。
    Amount(EnergyAmountError),
}

impl fmt::Display for EuStorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PendingPayment(operation) => {
                write!(f, "{} during pending internal payment", operation.name())
            }
            Self::NotNetworkControlled => {
                f.write_str("Fractional EU access requires independent ownership")
            }
            Self::NonPositivePayment => f.write_str("Payment must be positive"),
            Self::EscrowRoom => f.write_str("FE input would consume internal payment escrow"),
            Self::NegativeFe => f.write_str("Negative FE"),
            Self::Amount(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for EuStorageError {}

impl From<EnergyAmountError> for EuStorageError {
    fn from(error: EnergyAmountError) -> Self {
        Self::Amount(error)
    }
}

/// 一笔已经从余额里扣出、还没结算的内部托管。
/// Java: `CustomEUEnergyStorage.InternalPayment`（+ `InternalPaymentLedger.Ticket`）
///
/// 不能复制。[`CustomEuEnergyStorage::commit_payment`] 和
/// [`CustomEuEnergyStorage::cancel_payment`] 都消耗它，所以“只能结算一次”由类型保证
/// （Java 用 `Ticket` 的 PENDING / COMMITTED / CANCELLED 状态）。
#[derive(Debug, PartialEq, Eq)]
#[must_use = "托管必须 commit 或 cancel，否则这部分 EU 一直占着容量"]
pub struct InternalPayment {
    amount: i64,
}

impl InternalPayment {
    /// Java: `InternalPayment.amount()`
    #[inline]
    pub const fn amount(&self) -> i64 {
        self.amount
    }
}

/// 读档时接受哪些类型的 `energy` 标签。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SavedEnergyTag {
    /// 只认 long 和 int。
    // Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java loadAdditional
    //       `contains("energy", TAG_LONG)` … `else if contains("energy", TAG_INT)`
    LongOrInt,
    /// 任何数值标签。
    // Java: core/prefab/component/EnergyComponent.java load `contains("energy", Tag.TAG_ANY_NUMERIC)`
    AnyNumeric,
}

/// EU 储能。Java: `CustomEUEnergyStorage`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomEuEnergyStorage {
    /// Java: `energy`（整数部分）和 `scexFraction`（小数部分）
    energy: EnergyAmount,
    /// Java: `capacity`。标称容量；有托管时对外的容量见 [`Self::capacity`]。
    capacity: i64,
    /// Java: `maxReceive`
    max_receive: i64,
    /// Java: `maxExtract`
    max_extract: i64,
    /// Java: `scexPayments.reserved()`。托管中的整数 EU，恒不为负。
    reserved: i64,
    /// Java: `powerOutput`
    power_output: i64,
    /// Java: `cableTier`
    cable_tier: CableTier,
    /// Java: `isPowerSource`
    is_power_source: bool,
    /// Java: `outputEnabled`（红石控制的输出开关）
    output_enabled: bool,
    /// Java: `scexNetworkControlled`
    network_controlled: bool,
    /// 余额自上次 [`Self::take_dirty`] 以来变过。代替 Java 的 `chunk.setUnsaved(true)`。
    dirty: bool,
}

impl CustomEuEnergyStorage {
    /// Java: `new CustomEUEnergyStorage(capacity, maxReceive, maxExtract, cableTier)`。
    /// 和 Java 一样不检查参数。
    #[inline]
    pub const fn new(
        capacity: i64,
        max_receive: i64,
        max_extract: i64,
        cable_tier: CableTier,
    ) -> Self {
        Self {
            energy: EnergyAmount::ZERO,
            capacity,
            max_receive,
            max_extract,
            reserved: 0,
            power_output: 0,
            cable_tier,
            is_power_source: false,
            output_enabled: true,
            network_controlled: false,
            dirty: false,
        }
    }

    /// Java: `new CustomEUEnergyStorage(capacity, maxTransfer, cableTier)`
    #[inline]
    pub const fn with_max_transfer(
        capacity: i64,
        max_transfer: i64,
        cable_tier: CableTier,
    ) -> Self {
        Self::new(capacity, max_transfer, max_transfer, cable_tier)
    }

    // ------------------------------------------------------------ 读

    /// 整数 EU。Java: `getAmount()`
    #[inline]
    pub const fn amount(&self) -> i64 {
        self.energy.whole()
    }

    /// 精确余额（含小数部分）。Java: `scexExactAmount()`
    #[inline]
    pub const fn exact_amount(&self) -> EnergyAmount {
        self.energy
    }

    /// 对外的容量：标称容量减去托管中的 EU，不小于 0。
    /// Java: `getCapacity()` = `scexPayments.availableCapacity(capacity)`
    #[inline]
    pub const fn capacity(&self) -> i64 {
        if self.capacity <= self.reserved {
            0
        } else {
            self.capacity - self.reserved
        }
    }

    /// Java: `getMaxReceive()`
    #[inline]
    pub const fn max_receive(&self) -> i64 {
        self.max_receive
    }

    /// Java: `getMaxExtract()`
    #[inline]
    pub const fn max_extract(&self) -> i64 {
        self.max_extract
    }

    /// Java: `getCableTier()`
    #[inline]
    pub const fn cable_tier(&self) -> CableTier {
        self.cable_tier
    }

    /// Java: `getPowerRating()`
    #[inline]
    pub const fn power_rating(&self) -> i64 {
        self.cable_tier.power_rating()
    }

    /// Java: `isPowerSource()`
    #[inline]
    pub const fn is_power_source(&self) -> bool {
        self.is_power_source
    }

    /// 不是电源时为 0。Java: `getPowerOutput()`
    #[inline]
    pub const fn power_output(&self) -> i64 {
        if self.is_power_source {
            self.power_output
        } else {
            0
        }
    }

    /// Java: `isOutputEnabled()`
    #[inline]
    pub const fn is_output_enabled(&self) -> bool {
        self.output_enabled
    }

    /// Java: `canExtract()` = `maxExtract > 0`
    #[inline]
    pub const fn can_extract(&self) -> bool {
        self.max_extract > 0
    }

    /// Java: `canReceive()` = `maxReceive > 0`
    #[inline]
    pub const fn can_receive(&self) -> bool {
        self.max_receive > 0
    }

    /// 给菜单用的 int 视图，在 `Integer.MAX_VALUE` 饱和。
    /// Java: `getEnergyStored()` = `(int) Math.min(energy, Integer.MAX_VALUE)`
    #[inline]
    pub const fn energy_stored(&self) -> i32 {
        saturate_to_int(self.energy.whole())
    }

    /// Java: `getMaxEnergyStored()` = `(int) Math.min(getCapacity(), Integer.MAX_VALUE)`
    #[inline]
    pub const fn max_energy_stored(&self) -> i32 {
        saturate_to_int(self.capacity())
    }

    /// 能不能接这个等级的线：线的额定电压不超过本储能的等级。
    /// Java: `canConnect(CableTier)` = `cableTier.powerRating <= this.cableTier.powerRating`
    #[inline]
    pub const fn can_connect(&self, cable_tier: CableTier) -> bool {
        cable_tier.power_rating() <= self.cable_tier.power_rating()
    }

    /// 按等级名查。不认识的名字是 `false`。
    /// Java: `IEUEnergyStorage.canConnect(String)`（switch 列的就是注册表里的 14 个名字）
    #[inline]
    pub fn can_connect_name(&self, cable_tier: &str) -> bool {
        CableTier::by_name(cable_tier).is_some_and(|tier| self.can_connect(tier))
    }

    /// Java: `isOverloaded(gridPower)` = `gridPower > getPowerRating()`
    #[inline]
    pub const fn is_overloaded(&self, grid_power: i64) -> bool {
        grid_power > self.power_rating()
    }

    /// 过载爆炸的威力。Java: `calculateExplosionPower()` =
    /// `(float) Math.min(cableTier.powerRating / 1024.0D, 2.0D + cableTier.tierIndex * 0.5D)`
    #[inline]
    pub fn explosion_power(&self) -> f32 {
        let by_rating = self.cable_tier.power_rating() as f64 / EXPLOSION_POWER_RATING_DIVISOR;
        let by_tier = EXPLOSION_POWER_BASE
            + f64::from(self.cable_tier.tier_index()) * EXPLOSION_POWER_PER_TIER;
        by_rating.min(by_tier) as f32
    }

    /// 托管中的整数 EU。Java: `scexPayments.reserved()`
    #[inline]
    pub const fn reserved(&self) -> i64 {
        self.reserved
    }

    /// Java: `scexNetworkControlled()`
    #[inline]
    pub const fn network_controlled(&self) -> bool {
        self.network_controlled
    }

    /// 余额自上次调用以来有没有变过，并清掉标志。
    #[inline]
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    // ------------------------------------------------------------ 设置

    /// Java: `setAsPowerSource(powerOutput)`
    #[inline]
    pub fn set_as_power_source(&mut self, power_output: i64) {
        self.is_power_source = true;
        self.power_output = power_output;
    }

    /// Java: `setOutputEnabled(enabled)`
    #[inline]
    pub fn set_output_enabled(&mut self, enabled: bool) {
        self.output_enabled = enabled;
    }

    /// 改标称容量，不小于 0。**不会**删掉超出新容量的 EU：机器可以暂时存着比容量多的电，只是
    /// 在降到容量以下之前不再收电。
    /// Java: `setCapacity(capacity)`（注释：和 IC2 一样，拆掉储能升级不丢电）
    #[inline]
    pub fn set_capacity(&mut self, capacity: i64) {
        self.capacity = if capacity < 0 { 0 } else { capacity };
    }

    /// Java: `setMaxReceive(maxReceive)` = `Math.max(0, maxReceive)`
    #[inline]
    pub fn set_max_receive(&mut self, max_receive: i64) {
        self.max_receive = if max_receive < 0 { 0 } else { max_receive };
    }

    /// Java: `setMaxExtract(maxExtract)` = `Math.max(0, maxExtract)`
    #[inline]
    pub fn set_max_extract(&mut self, max_extract: i64) {
        self.max_extract = if max_extract < 0 { 0 } else { max_extract };
    }

    /// 归不归独立电网管。有托管未结算时不能改。
    /// Java: `scexSetNetworkControlled(controlled)`（Java 同时退掉 `NetworkCell`，那是引擎的事）
    pub fn set_network_controlled(&mut self, controlled: bool) -> Result<(), EuStorageError> {
        if controlled == self.network_controlled {
            return Ok(());
        }
        self.require_no_payment(GuardedOperation::OwnershipChange)?;
        self.network_controlled = controlled;
        Ok(())
    }

    /// 直接设余额（整数 EU），小数部分清零。不归电网管的储能夹到标称容量以内；归电网管的不夹。
    /// Java: `setEnergy(energy)` / `setStored(amount)`：
    /// `Math.max(0, scexNetworkControlled ? energy : Math.min(capacity, energy))`
    pub fn set_energy(&mut self, energy: i64) -> Result<(), EuStorageError> {
        self.require_no_payment(GuardedOperation::AbsoluteBalanceReplacement)?;
        let limited = if self.network_controlled {
            energy
        } else {
            self.capacity.min(energy)
        };
        self.replace_energy(EnergyAmount::of(limited.max(0))?);
        Ok(())
    }

    /// 读回存档里超过当前容量的余额：余额原样保留，容量不变，之后不再收电直到降到容量以下。
    /// 不超过容量时和 [`Self::set_energy`] 相同。
    // Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java loadAdditional
    //       `if (saved > cap) { api.setCapacity(saved); apiSetEnergy(saved); api.setCapacity(cap); }`
    pub fn set_energy_keeping_excess(&mut self, saved: i64) -> Result<(), EuStorageError> {
        let capacity = self.capacity();
        if saved > capacity {
            self.set_capacity(saved);
            let result = self.set_energy(saved);
            self.set_capacity(capacity);
            result
        } else {
            self.set_energy(saved)
        }
    }

    /// 读回小数部分。范围外的值当成 0（“格式不对的小数标签不能凭空造出 EU”）。
    /// Java: `scexLoadFraction(fraction)`
    pub fn load_fraction(&mut self, fraction: i64) -> Result<(), EuStorageError> {
        self.require_no_payment(GuardedOperation::FractionLoad)?;
        let fraction = if (0..EnergyAmount::UNITS).contains(&fraction) {
            fraction
        } else {
            0
        };
        self.replace_energy(EnergyAmount::new(self.energy.whole(), fraction)?);
        Ok(())
    }

    /// 存档用的小数部分。有托管未结算时不能存。Java: `scexSavedFraction()`
    pub fn saved_fraction(&self) -> Result<i64, EuStorageError> {
        self.require_no_payment(GuardedOperation::Save)?;
        Ok(self.energy.fraction())
    }

    // ------------------------------------------------------------ 内部托管

    /// 先从余额里扣出 `amount` 整数 EU 托管起来，再去做有外部回调的事；之后必须
    /// [`commit_payment`](Self::commit_payment) 或 [`cancel_payment`](Self::cancel_payment)。
    /// 托管期间这部分 EU 仍占着容量（[`Self::capacity`] 变小），外面塞不进来。
    /// 余额不够时为 `Ok(None)`。
    ///
    /// Java 版在这里还检查“储能所在的方块实体还在、区块在 tick”，不满足就返回 `null`。那一步要查
    /// 世界，由调用方先做。
    /// Java: `scexReserveInternal(amount)` + `InternalPaymentLedger.reserve(available, amount)`
    pub fn reserve_internal(
        &mut self,
        amount: i64,
    ) -> Result<Option<InternalPayment>, EuStorageError> {
        if amount <= 0 {
            return Err(EuStorageError::NonPositivePayment);
        }
        if self.energy.whole() < amount {
            return Ok(None);
        }
        // 余额 + 托管不超过 Long.MAX_VALUE（见 replace_energy），所以这里不会溢出。
        self.reserved += amount;
        self.set_whole(self.energy.whole() - amount);
        Ok(Some(InternalPayment { amount }))
    }

    /// 托管的 EU 花掉了。给错了储能（托管量比这里记的多）时什么都不做并返回 `false`。
    /// Java: `InternalPayment.commit()`
    pub fn commit_payment(&mut self, payment: InternalPayment) -> bool {
        if payment.amount > self.reserved {
            return false;
        }
        self.reserved -= payment.amount;
        true
    }

    /// 托管的 EU 退回余额。即使这期间容量变小了也全额退回（和 `set_capacity` 一样不删电）。
    /// 给错了储能时什么都不做并返回 `false`。
    /// Java: `InternalPayment.cancel()`
    pub fn cancel_payment(&mut self, payment: InternalPayment) -> bool {
        if payment.amount > self.reserved {
            return false;
        }
        self.reserved -= payment.amount;
        self.set_whole(self.energy.whole() + payment.amount);
        true
    }

    // ------------------------------------------------------------ 内部

    fn require_no_payment(&self, operation: GuardedOperation) -> Result<(), EuStorageError> {
        if self.reserved != 0 {
            return Err(EuStorageError::PendingPayment(operation));
        }
        Ok(())
    }

    /// 离对外容量还差多少（带小数）。Java: `scexExactAmount().roomBelow(getCapacity())`
    #[inline]
    fn exact_room(&self) -> EnergyAmount {
        // capacity() 不为负，room_below 不会失败。
        self.energy
            .room_below(self.capacity())
            .unwrap_or(EnergyAmount::ZERO)
    }

    /// 还能放下多少整数 EU。Java: `scexWholeRoom()`
    #[inline]
    fn whole_room(&self) -> i64 {
        self.exact_room().whole()
    }

    /// Java: `scexSetWholePreservingFraction(whole)`。调用方保证 `whole` 不为负。
    #[inline]
    fn set_whole(&mut self, whole: i64) {
        debug_assert!(whole >= 0);
        if let Ok(updated) = EnergyAmount::new(whole, self.energy.fraction()) {
            self.replace_energy(updated);
        }
    }

    /// Java: `scexReplaceEnergy(updated)`。
    ///
    /// Java 在这里检查 `updated.whole() > Long.MAX_VALUE - reserved`（“余额 + 托管放不进 long”）。
    /// 每条能走到这里的路径都保持“余额 + 托管 <= Long.MAX_VALUE”：收电不超过对外容量（标称容量
    /// 减托管），退托管是把托管挪回余额，直接设余额要求没有托管。所以这个检查不会触发，只留断言。
    #[inline]
    fn replace_energy(&mut self, updated: EnergyAmount) {
        debug_assert!(updated.whole() <= i64::MAX - self.reserved);
        if updated == self.energy {
            return;
        }
        self.energy = updated;
        self.dirty = true;
    }
}

/// Java: `(int) Math.min(value, Integer.MAX_VALUE)`，`value` 不为负。
#[inline]
const fn saturate_to_int(value: i64) -> i32 {
    if value > i32::MAX as i64 {
        i32::MAX
    } else {
        value as i32
    }
}

#[cfg(test)]
mod tests;
