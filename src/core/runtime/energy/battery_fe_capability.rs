//! 电池物品对外的 FE 接口：让别的模组的充电器能给 SI 的电池、工具、护甲充放电。
//! Java: core/runtime/energy/BatteryFeCapability.java
//!
//! 电池里是整数 EU，4 FE = 1 EU，所以一次进出的 FE 总是 4 的倍数，不足 4 FE 的请求不动。
//! 每次进出不超过电池的充电速率（EU/t）。这里是纯算术；怎么接到 Horizon 的
//! `ITEM_ENERGY` capability 上见 `core/prefab/item/battery_item.rs`。

use crate::core::api::energy::consts::FE_PER_EU;
use crate::core::prefab::item::abstract_battery::{BatterySpec, BatteryStack};

/// `FE_PER_EU` 的 `int` 版本。
const FE_PER_EU_INT: i32 = FE_PER_EU as i32;

/// 整数 EU 换成 FE，在不超过 `Integer.MAX_VALUE` 的最大的 4 的倍数处饱和。
/// Java: `BatteryFeCapability.toFe(eu)`
#[inline]
pub const fn to_fe(eu: i64) -> i32 {
    if eu <= 0 {
        return 0;
    }
    if eu >= (i32::MAX / FE_PER_EU_INT) as i64 {
        return i32::MAX - (i32::MAX % FE_PER_EU_INT);
    }
    eu as i32 * FE_PER_EU_INT
}

/// 一堆物品能不能有 FE 接口：只有单个的电池有。
/// Java: `BatteryFeCapability.create(stack)` 返回 `null` 的条件（`stack.getCount() != 1`）。
// Java GameTest: Round1103GameTests.aStackIsNeverChargedAsOne（"a stack exposes FE storage"）
#[inline]
pub fn available<S: BatteryStack + ?Sized>(stack: &S) -> bool {
    stack.count() == 1
}

/// Java: `rate()` = `Math.max(0L, battery.getChargeRate(stack))`
#[inline]
const fn rate(spec: &BatterySpec) -> i64 {
    let rate = spec.charge_rate();
    if rate < 0 { 0 } else { rate }
}

/// Java: `getEnergyStored()` = `toFe(battery.getEnergy(stack))`
#[inline]
pub fn energy_stored<S: BatteryStack + ?Sized>(spec: &BatterySpec, stack: &S) -> i32 {
    to_fe(spec.energy(stack))
}

/// Java: `getMaxEnergyStored()` = `toFe(battery.getMaxEnergy(stack))`
#[inline]
pub const fn max_energy_stored(spec: &BatterySpec) -> i32 {
    to_fe(spec.max_energy())
}

/// Java: `canReceive()` = `stack.getCount() == 1 && rate() > 0 && energy < maxEnergy`
#[inline]
pub fn can_receive<S: BatteryStack + ?Sized>(spec: &BatterySpec, stack: &S) -> bool {
    stack.count() == 1 && rate(spec) > 0 && spec.energy(stack) < spec.max_energy()
}

/// Java: `canExtract()` = `BatteryTransfer.canProvideExternally(stack) && rate() > 0 && energy > 0`
///
/// `canProvideExternally` 对单个的电池是 true，对电动工具是 false
/// （[`BatterySpec::provides_energy`]）。
#[inline]
pub fn can_extract<S: BatteryStack + ?Sized>(spec: &BatterySpec, stack: &S) -> bool {
    stack.count() == 1 && spec.provides_energy() && rate(spec) > 0 && spec.energy(stack) > 0
}

/// 收 FE，返回收下的 FE（4 的倍数）。`simulate` 为真时不改电池。
/// Java: `receiveEnergy(maxReceive, simulate)`
pub fn receive_energy<S: BatteryStack + ?Sized>(
    spec: &BatterySpec,
    stack: &mut S,
    max_receive: i32,
    simulate: bool,
) -> i32 {
    if max_receive < FE_PER_EU_INT || !can_receive(spec, stack) {
        return 0;
    }
    let mut amount = i64::from(max_receive / FE_PER_EU_INT).min(rate(spec));
    amount = amount.min((spec.max_energy() - spec.energy(stack)).max(0));
    if amount <= 0 {
        return 0;
    }
    if !simulate {
        // Java 在 `accepted < 0 || accepted > amount` 时抛 IllegalStateException；
        // `BatterySpec::add_energy` 的结果总在这个范围里。
        amount = spec.add_energy(stack, amount);
    }
    to_fe(amount)
}

/// 取 FE，返回取出的 FE（4 的倍数）。`simulate` 为真时不改电池。
/// Java: `extractEnergy(maxExtract, simulate)`
pub fn extract_energy<S: BatteryStack + ?Sized>(
    spec: &BatterySpec,
    stack: &mut S,
    max_extract: i32,
    simulate: bool,
) -> i32 {
    if max_extract < FE_PER_EU_INT || !can_extract(spec, stack) {
        return 0;
    }
    let mut amount = i64::from(max_extract / FE_PER_EU_INT).min(rate(spec));
    amount = amount.min(spec.energy(stack).max(0));
    if amount <= 0 {
        return 0;
    }
    if !simulate {
        amount = spec.extract_energy(stack, amount);
    }
    to_fe(amount)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::api::item::BatteryEnergy;
    use crate::core::prefab::item::abstract_battery::testing::Pile;

    // Java: common/item/normal/mio_icif_normal.java
    /// `normal/item_bat_lev0`：10000 EU，100 EU/t，堆叠 16。
    const BAT: BatterySpec = BatterySpec::stacking(10_000, 10_000, 100, 16);
    /// `normal/item_crystal_lev0`：1000000 EU，2048 EU/t，堆叠 16。
    const CRYSTAL: BatterySpec = BatterySpec::stacking(1_000_000, 1_000_000, 2048, 16);
    /// `normal/item_charging_super_lapotron_crystal`：4 亿 EU，8192 EU/t，不可堆叠，默认满电。
    const CHARGING_SLC: BatterySpec = BatterySpec::single(400_000_000, 400_000_000, 8192);

    // Java GameTest: Round1139GameTests.feRatioIsOneLosslessConstant（"the FE ratio differs in core"：
    //   `BatteryFeCapability.FE_PER_EU == 4`）。
    #[test]
    fn the_ratio_is_four_fe_per_eu() {
        assert_eq!(FE_PER_EU_INT, 4);
        assert_eq!(to_fe(1), 4);
        assert_eq!(to_fe(2048), 8192);
    }

    // Java: toFe（按源码手算）：不大于 0 → 0；不小于 Integer.MAX_VALUE / 4 = 536870911 →
    //   Integer.MAX_VALUE - (Integer.MAX_VALUE % 4) = 2147483644。
    #[test]
    fn to_fe_saturates_at_a_multiple_of_four() {
        assert_eq!(to_fe(0), 0);
        assert_eq!(to_fe(-7), 0);
        assert_eq!(to_fe(536_870_910), 2_147_483_640);
        assert_eq!(to_fe(536_870_911), 2_147_483_644);
        assert_eq!(to_fe(i64::MAX), 2_147_483_644);
        // 4 亿 EU 的电池读出来是 16 亿 FE，没到饱和。
        assert_eq!(max_energy_stored(&CHARGING_SLC), 1_600_000_000);
        // 10 亿 EU 就饱和了。
        assert_eq!(to_fe(1_000_000_000), 2_147_483_644);
    }

    // Java GameTest: Round1103GameTests.aStackIsNeverChargedAsOne
    //   （"a stack exposes FE storage"：一堆 4 个空晶体没有 FE 接口）。
    #[test]
    fn a_stack_exposes_no_fe_storage() {
        let mut stack = Pile::fresh(&CRYSTAL).with_count(4);
        assert!(!available(&stack));
        assert!(available(&Pile::fresh(&CRYSTAL)));
        // 就算绕过 `available` 直接调，也收不进去。
        assert!(!can_receive(&CRYSTAL, &stack));
        assert_eq!(receive_energy(&CRYSTAL, &mut stack, 4000, false), 0);
    }

    // Java: receiveEnergy / extractEnergy（按源码手算，普通电池：容量 10000 EU，速率 100 EU/t）。
    #[test]
    fn transfers_are_whole_eu_within_the_charge_rate() {
        let mut battery = Pile::fresh(&BAT);
        assert_eq!(energy_stored(&BAT, &battery), 0);
        assert_eq!(max_energy_stored(&BAT), 40_000);
        assert!(can_receive(&BAT, &battery) && !can_extract(&BAT, &battery));

        // 不足 1 EU 的请求不动。
        assert_eq!(receive_energy(&BAT, &mut battery, 3, false), 0);
        // 模拟不改电池。
        assert_eq!(receive_energy(&BAT, &mut battery, 40, true), 40);
        assert_eq!(BAT.energy(&battery), 0);
        // 43 FE → 10 EU（向下取整）。
        assert_eq!(receive_energy(&BAT, &mut battery, 43, false), 40);
        assert_eq!(BAT.energy(&battery), 10);
        // 一次最多 100 EU = 400 FE。
        assert_eq!(receive_energy(&BAT, &mut battery, 1_000_000, false), 400);
        assert_eq!(BAT.energy(&battery), 110);

        assert!(can_extract(&BAT, &battery));
        assert_eq!(extract_energy(&BAT, &mut battery, 3, false), 0);
        assert_eq!(extract_energy(&BAT, &mut battery, 80, true), 80);
        assert_eq!(BAT.energy(&battery), 110);
        assert_eq!(extract_energy(&BAT, &mut battery, 1_000_000, false), 400);
        assert_eq!(BAT.energy(&battery), 10);
        // 只剩 10 EU。
        assert_eq!(extract_energy(&BAT, &mut battery, 1_000_000, false), 40);
        assert_eq!(BAT.energy(&battery), 0);
        assert_eq!(extract_energy(&BAT, &mut battery, 1_000_000, false), 0);
    }

    // Java: receiveEnergy 的剩余空间限制和 canReceive（按源码手算）。
    #[test]
    fn a_full_battery_takes_nothing() {
        let mut battery = Pile::fresh(&BAT);
        battery.own = Some(BatteryEnergy::new(9_990, 10_000));
        assert_eq!(receive_energy(&BAT, &mut battery, 1_000_000, false), 40);
        assert_eq!(BAT.energy(&battery), 10_000);
        assert!(!can_receive(&BAT, &battery));
        assert_eq!(receive_energy(&BAT, &mut battery, 1_000_000, false), 0);
        assert_eq!(energy_stored(&BAT, &battery), 40_000);
    }

    // Java: rate() = max(0, chargeRate)；速率为 0 的物品两个方向都不动。
    //   canExtract 里的 canProvideExternally：电动工具不对外供电。
    #[test]
    fn no_rate_or_a_tool_does_not_supply() {
        let inert = BatterySpec::single(1000, 500, 0);
        let mut pile = Pile::fresh(&inert);
        assert!(!can_receive(&inert, &pile) && !can_extract(&inert, &pile));
        assert_eq!(receive_energy(&inert, &mut pile, 400, false), 0);
        assert_eq!(extract_energy(&inert, &mut pile, 400, false), 0);

        let tool = BatterySpec::single(1000, 500, 32).not_providing();
        let mut pile = Pile::fresh(&tool);
        assert!(can_receive(&tool, &pile));
        assert!(!can_extract(&tool, &pile));
        assert_eq!(extract_energy(&tool, &mut pile, 400, false), 0);
        assert_eq!(receive_energy(&tool, &mut pile, 400, false), 128);
        assert_eq!(tool.energy(&pile), 532);
    }
}
