//! FE 账本：一个储能每 tick 的输入、输出额度，原生 EU、整 EU 物品和 FE 共用。
//! Java: core/runtime/energy/FeLedger.java
//!
//! 换算是 4 FE = 1 EU，双向相同、无损：1 FE 正好是 2^50 个 `EnergyAmount` 单位。
//!
//! Java 的账本自己拿着储能、时钟和“方块实体还在不在”的回调。这里账本只有计数器，用的时候通过
//! [`FeLedger::at`] 把储能、当前 tick 和是否在场一起交给它，得到的 [`LedgerAt`] 的方法和 Java 的
//! 同名方法一一对应。这样账本是普通数据，可以和储能一起放进方块实体的状态里，不分配。
//!
//! 额度规则（Java 版 0.1.10.44 I-3、0.1.11.0 C-1）：
//! - 输入：每 tick 最多 `max_receive` EU（= 4 × `max_receive` FE）。FE、整 EU 输入记在
//!   `received`（FE）；电网引擎直接记入的原生 EU 用 [`LedgerAt::count_native_input`] 报上来，
//!   按 FE 向上取整后一起占额度。
//! - 输出：每 tick 最多 `max_extract` EU，FE 和整 EU 输出共用。
//! - “帧”：引擎补结算上一 tick 时，用上一 tick 的额度（[`FeLedger::at_frame`]）。已经记过更晚
//!   tick 的账本在更早的帧里没有额度。
//!
//! 没有搬的部分：`push` / `pull`（调用别的模组的 FE 方块，随 `FeMachineBridge` 做）、
//! `OutputQuote` / `commitNativeOutput`（电网引擎的原生输出额度）、充电槽的独立额度
//! （`extractItemWholeEu` / `extractItemFe`，随储能方块做）。Java 的 `busy` 标志只在 `push` /
//! `pull` 的外部回调期间为真，所以这里还没有它。

use mod_api::{Compound, Tag};

use crate::core::api::energy::consts::FE_PER_EU;
use crate::core::platform::nbt;

use super::consts::{NBT_FE_UNCERTAIN_OUTPUT, UNITS_PER_FE, WHOLE_EU_SATURATING_FE};
use super::custom_eu_energy_storage::CustomEuEnergyStorage;
use super::engine::EnergyAmount;

/// FE → EU，精确。负数在 Java 里抛 `IllegalArgumentException("Negative FE")`，这里是 `None`。
/// Java: `FeLedger.eu(fe)` = `new EnergyAmount(fe / 4, (fe % 4) * (UNITS / 4))`
#[inline]
pub const fn eu(fe: i32) -> Option<EnergyAmount> {
    if fe < 0 {
        return None;
    }
    // fe < 2^31，每 FE 2^50 个单位：小于 2^81，远在 2^115 以内。
    Some(EnergyAmount::from_units_unchecked(
        fe as u128 * UNITS_PER_FE as u128,
    ))
}

/// EU → FE，向下取整，在 `Integer.MAX_VALUE` 饱和。
/// Java: `FeLedger.fe(eu)`
#[inline]
pub const fn fe(eu: EnergyAmount) -> i32 {
    if eu.whole() >= WHOLE_EU_SATURATING_FE {
        return i32::MAX;
    }
    // whole <= 536870911：乘 4 再加上不到 4 的小数部分，最多正好是 Integer.MAX_VALUE。
    (eu.whole() * FE_PER_EU + eu.fraction() / UNITS_PER_FE) as i32
}

/// 每 tick 的 EU 上限换成 FE。Java: `FeLedger.limit(eu)`
#[inline]
const fn limit(eu: i64) -> i64 {
    if eu > i64::MAX / FE_PER_EU {
        i64::MAX
    } else if eu < 0 {
        0
    } else {
        eu * FE_PER_EU
    }
}

/// 一个储能的额度计数器。Java: `FeLedger` 的实例字段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeLedger {
    /// `received` 和 `extracted` 属于哪个 tick。Java: `tick`，初值 `Long.MIN_VALUE`
    tick: i64,
    /// 这个 tick 经 FE / 整 EU 接口收了多少，单位 FE。Java: `received`
    received: i64,
    /// 这个 tick 送出了多少 EU。Java: `extracted`
    extracted: EnergyAmount,
    /// `native_received` 属于哪个 tick。Java: `nativeTick`
    native_tick: i64,
    /// 这个 tick 电网引擎直接记入了多少原生 EU。Java: `nativeReceived`
    native_received: EnergyAmount,
    /// 输出额度每变一次加一，引擎用它判断报价是否过期。Java: `outputRevision`
    output_revision: i64,
    /// 已扣掉但对方是否收到还不确定的 FE；不为 0 时不再输出。Java: `uncertain`
    uncertain: i32,
}

impl Default for FeLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl FeLedger {
    /// Java: `new FeLedger(storage, clock, active)`（储能、时钟、在场回调改在 [`Self::at`] 传）
    #[inline]
    pub const fn new() -> Self {
        Self {
            tick: i64::MIN,
            received: 0,
            extracted: EnergyAmount::ZERO,
            native_tick: i64::MIN,
            native_received: EnergyAmount::ZERO,
            output_revision: 0,
            uncertain: 0,
        }
    }

    /// 用 `storage` 在服务器第 `now` 个 tick 上操作。`active` 是 Java 的 `active.getAsBoolean()`：
    /// 方块实体还在、所在区块在 tick。
    #[inline]
    pub fn at<'a>(
        &'a mut self,
        storage: &'a mut CustomEuEnergyStorage,
        now: i64,
        active: bool,
    ) -> LedgerAt<'a> {
        LedgerAt {
            ledger: self,
            storage,
            now,
            in_frame: false,
            active,
        }
    }

    /// 在“帧”里操作：用第 `frame_tick` 个 tick 的额度，而不是当前 tick 的。
    /// Java: `FeLedger.inFrame(tick, settlement)` 期间的 `now()`
    #[inline]
    pub fn at_frame<'a>(
        &'a mut self,
        storage: &'a mut CustomEuEnergyStorage,
        frame_tick: i64,
        active: bool,
    ) -> LedgerAt<'a> {
        LedgerAt {
            ledger: self,
            storage,
            now: frame_tick,
            in_frame: true,
            active,
        }
    }

    /// 第 `now` 个 tick 经 FE、整 EU 接口进来的 EU（4 FE = 1 EU）。
    /// Java: `inputThisTick()`
    #[inline]
    pub fn input_this_tick(&self, now: i64) -> EnergyAmount {
        if self.tick != now || self.received <= 0 {
            return EnergyAmount::ZERO;
        }
        // Java: `new EnergyAmount(fe / FE_PER_EU, (fe % FE_PER_EU) * (UNITS / FE_PER_EU))`
        EnergyAmount::new(
            self.received / FE_PER_EU,
            (self.received % FE_PER_EU) * UNITS_PER_FE,
        )
        .unwrap_or(EnergyAmount::ZERO)
    }

    /// Java: `uncertainOutput()`
    #[inline]
    pub const fn uncertain_output(&self) -> i32 {
        self.uncertain
    }

    /// Java: `loadUncertainOutput(amount)` = `uncertain = Math.max(0, amount); outputRevision++`
    #[inline]
    pub fn load_uncertain_output(&mut self, amount: i32) {
        self.uncertain = amount.max(0);
        self.output_revision += 1;
    }

    /// 把不确定的输出当作已送达结掉（不退回余额）。
    /// Java: `writeOffUncertainOutput()`（0.1.11.3）
    #[inline]
    pub fn write_off_uncertain_output(&mut self) {
        if self.uncertain != 0 {
            self.uncertain = 0;
            self.output_revision += 1;
        }
    }

    /// Java: `outputRevision`
    #[inline]
    pub const fn output_revision(&self) -> i64 {
        self.output_revision
    }

    /// 写 `scex_fe_uncertain_output`（int）。
    // Java: core/prefab/component/EnergyComponent.java save
    // Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
    //       （基类只在 FE 桥已经建出来时才写这个键；读的一方把没有当成 0，结果相同）
    pub fn save(&self, tag: &mut Compound) {
        tag.insert(NBT_FE_UNCERTAIN_OUTPUT.into(), Tag::Int(self.uncertain));
    }

    /// 读 `scex_fe_uncertain_output`；没有这个键是 0。
    // Java: core/prefab/component/EnergyComponent.java load
    //       `ledger.loadUncertainOutput(tag.getInt("scex_fe_uncertain_output"))`
    pub fn load(&mut self, tag: &Compound) {
        self.load_uncertain_output(nbt::get_int(tag, NBT_FE_UNCERTAIN_OUTPUT));
    }
}

/// 账本 + 储能 + 时刻。方法和 Java `FeLedger` 的同名实例方法对应。
pub struct LedgerAt<'a> {
    ledger: &'a mut FeLedger,
    storage: &'a mut CustomEuEnergyStorage,
    now: i64,
    in_frame: bool,
    active: bool,
}

impl LedgerAt<'_> {
    // ------------------------------------------------------------ FE

    /// 收 FE。返回收下的量。Java: `receive(requested, simulate)`
    pub fn receive(&mut self, requested: i32, simulate: bool) -> i32 {
        if requested <= 0 || !self.active {
            return 0;
        }
        let room = fe(self.exact_room());
        // input_room() 不为负；和 requested 取小以后放得进 int。
        let amount = (i64::from(requested).min(self.input_room()) as i32).min(room);
        if !simulate && amount > 0 {
            // amount 不超过剩余空间（有托管时也是），transfer_fe 不会失败；失败就当没收。
            if self.storage.transfer_fe(amount, true).is_err() {
                return 0;
            }
            self.roll();
            self.ledger.received += i64::from(amount);
        }
        amount
    }

    /// 送出 FE。返回送出的量。Java: `extract(requested, simulate)`
    pub fn extract(&mut self, requested: i32, simulate: bool) -> i32 {
        if requested <= 0 || !self.output_allowed() {
            return 0;
        }
        let amount = requested
            .min(fe(self.output_room()))
            .min(fe(self.storage.exact_amount()));
        if !simulate && amount > 0 {
            if self.storage.transfer_fe(amount, false).is_err() {
                return 0;
            }
            // amount > 0，eu() 不会是 None。
            self.count_output(eu(amount).unwrap_or(EnergyAmount::ZERO));
        }
        amount
    }

    // ------------------------------------------------------------ 整 EU

    /// 收整数 EU，和 FE 共用输入额度，不动余额的小数部分。返回收下的量。
    /// Java: `receiveWholeEu(requested, simulate)`
    pub fn receive_whole_eu(&mut self, requested: i64, simulate: bool) -> i64 {
        if requested <= 0 || !self.active {
            return 0;
        }
        let amount = requested
            .min(self.input_room() / FE_PER_EU)
            .min(self.exact_room().whole());
        if !simulate && amount > 0 {
            let actual = self.storage.generate_energy_internal(amount, false);
            self.roll();
            self.ledger.received += actual * FE_PER_EU;
            return actual;
        }
        amount
    }

    /// 送出整数 EU，和 FE 共用输出额度。返回送出的量。
    /// Java: `extractWholeEu(requested, simulate)`
    pub fn extract_whole_eu(&mut self, requested: i64, simulate: bool) -> i64 {
        if requested <= 0 || !self.output_allowed() {
            return 0;
        }
        let amount = requested
            .min(self.output_room().whole())
            .min(self.storage.exact_amount().whole());
        if !simulate && amount > 0 {
            let actual = self.storage.consume_energy_internal(amount, false);
            // actual 在 0..=amount 之间，EnergyAmount::of 不会失败。
            self.count_output(EnergyAmount::of(actual).unwrap_or(EnergyAmount::ZERO));
            return actual;
        }
        amount
    }

    // ------------------------------------------------------------ 原生 EU

    /// 电网引擎在这个 tick 直接给储能记入了 `amount` 原生 EU：占用同一个输入额度。
    /// Java: `countNativeInput(amount)`（0.1.10.44 I-3）
    pub fn count_native_input(&mut self, amount: EnergyAmount) {
        let ledger = &mut *self.ledger;
        if ledger.native_tick != self.now && !(self.in_frame && self.now < ledger.native_tick) {
            ledger.native_tick = self.now;
            ledger.native_received = EnergyAmount::ZERO;
        }
        // Java 用 EnergyAmount.add，溢出抛 ArithmeticException；一个 tick 记入超过 Long.MAX_VALUE EU
        // 不会发生，这里溢出时保持原值。
        ledger.native_received = ledger
            .native_received
            .try_add(amount)
            .unwrap_or(ledger.native_received);
    }

    /// 这个 tick 经 FE、整 EU 接口进来的 EU。Java: `inputThisTick()`
    #[inline]
    pub fn input_this_tick(&self) -> EnergyAmount {
        self.ledger.input_this_tick(self.now)
    }

    // ------------------------------------------------------------ 端口的只读部分

    /// Java: `port(...).getEnergyStored()` = `fe(storage.scexExactAmount())`
    #[inline]
    pub fn energy_stored(&self) -> i32 {
        fe(self.storage.exact_amount())
    }

    /// Java: `port(...).getMaxEnergyStored()` = `fe(EnergyAmount.of(storage.getCapacity()))`
    #[inline]
    pub fn max_energy_stored(&self) -> i32 {
        fe(EnergyAmount::of(self.storage.capacity()).unwrap_or(EnergyAmount::ZERO))
    }

    /// 不含朝向判断（朝向由端口加上）。
    /// Java: `port(...).canReceive()` 去掉 `input.getAsBoolean()` 的部分
    #[inline]
    pub fn can_receive(&self) -> bool {
        self.active && self.storage.max_receive() > 0
    }

    /// 不含朝向判断。Java: `port(...).canExtract()` 去掉 `output.getAsBoolean()` 的部分
    #[inline]
    pub fn can_extract(&self) -> bool {
        self.output_allowed() && self.storage.max_extract() > 0
    }

    // ------------------------------------------------------------ 内部

    /// Java: `pastFrame(now, slot)`：在比 `slot` 更早的帧里。
    #[inline]
    fn past_frame(&self, slot: i64) -> bool {
        self.in_frame && self.now < slot
    }

    /// Java: `outputAllowed()`（没有 `busy`，见本文件开头）
    #[inline]
    fn output_allowed(&self) -> bool {
        self.ledger.uncertain == 0 && self.active && self.storage.is_output_enabled()
    }

    /// 储能离容量还差多少。Java: `storage.scexExactAmount().roomBelow(storage.getCapacity())`
    #[inline]
    fn exact_room(&self) -> EnergyAmount {
        self.storage
            .exact_amount()
            .room_below(self.storage.capacity())
            .unwrap_or(EnergyAmount::ZERO)
    }

    /// Java: `received()`
    #[inline]
    fn received(&self) -> i64 {
        if self.ledger.tick == self.now {
            self.ledger.received
        } else {
            0
        }
    }

    /// Java: `extracted()`
    #[inline]
    fn extracted(&self) -> EnergyAmount {
        if self.ledger.tick == self.now {
            self.ledger.extracted
        } else {
            EnergyAmount::ZERO
        }
    }

    /// 这个 tick 还能收多少 FE：`max_receive` 减去已收的 FE 和已记入的原生 EU（向上取整到 FE）。
    /// Java: `inputRoom()`
    fn input_room(&self) -> i64 {
        if self.past_frame(self.ledger.tick) || self.past_frame(self.ledger.native_tick) {
            return 0;
        }
        let credited = if self.ledger.native_tick == self.now {
            self.ledger.native_received
        } else {
            EnergyAmount::ZERO
        };
        let native_fe = if credited.whole() > (i64::MAX - FE_PER_EU) / FE_PER_EU {
            i64::MAX
        } else {
            credited.whole() * FE_PER_EU
                + credited.fraction() / UNITS_PER_FE
                + i64::from(credited.fraction() % UNITS_PER_FE != 0)
        };
        let used = self.received().saturating_add(native_fe);
        (limit(self.storage.max_receive()) - used).max(0)
    }

    /// 这个 tick 还能送多少 EU。Java: `outputRoom()`
    fn output_room(&self) -> EnergyAmount {
        if self.past_frame(self.ledger.tick) {
            return EnergyAmount::ZERO;
        }
        self.extracted()
            .room_below(self.storage.max_extract().max(0))
            .unwrap_or(EnergyAmount::ZERO)
    }

    /// 换 tick 时清零计数。Java: `count` / `countOutput` 开头的
    /// `if (tick != now && !pastFrame(now, tick)) { tick = now; received = 0; extracted = ZERO; }`
    #[inline]
    fn roll(&mut self) {
        if self.ledger.tick != self.now && !self.past_frame(self.ledger.tick) {
            self.ledger.tick = self.now;
            self.ledger.received = 0;
            self.ledger.extracted = EnergyAmount::ZERO;
        }
    }

    /// Java: `countOutput(amount)`（`count(false, fe)` 是它换成 FE 的写法）
    #[inline]
    fn count_output(&mut self, amount: EnergyAmount) {
        self.roll();
        // 送出的量不超过 output_room()，加起来不超过 max_extract，不会溢出。
        self.ledger.extracted = self
            .ledger
            .extracted
            .try_add(amount)
            .unwrap_or(self.ledger.extracted);
        self.ledger.output_revision += 1;
    }
}

#[cfg(test)]
mod tests;
