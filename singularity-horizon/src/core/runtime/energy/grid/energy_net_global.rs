//! IC2 风格的静态能量网接口里不依赖世界的部分：等级和包大小的换算。
//! Java: core/runtime/energy/grid/EnergyNetGlobal.java
//!
//! Java 的 `EnergyNetGlobal` 其余的方法（`addTile`、`removeTile`、`getTile`、`getNodeStats`、
//! `getConnections`、`sourceHasReachableSinks`）都是找到这个世界的 `IndependentSiEnergy` 再转过去；
//! 它们的去向见 `grid/mod.rs`。
//!
//! 源等级对应的包大小是 `8 × 4^tier` EU：0 级 8、1 级 32、2 级 128、3 级 512、4 级 2048。

use crate::core::api::energy::storage::CableTier;

/// 等级的上限：超过 60 的按 60 算。
// Java: core/runtime/energy/grid/EnergyNetGlobal.java getPowerFromTier（`Math.min(60, tier)`）
pub const MAX_SOURCE_TIER: i32 = 60;

/// 线缆等级 → 源等级：比线缆等级的序号大 1。Java: `cableTierToSourceTier(tier)` = `tier.getTier() + 1`
#[inline]
pub const fn cable_tier_to_source_tier(tier: CableTier) -> i32 {
    tier.tier_index() + 1
}

/// 源等级的包大小（EU）：`8 × 4^tier`。负的等级是 0，超过 60 的按 60。
/// Java: `getPowerFromTier(tier)` = `Math.scalb(8.0, Math.min(60, tier) * 2)`
#[inline]
pub const fn power_from_tier(tier: i32) -> f64 {
    if tier < 0 {
        return 0.0;
    }
    let tier = if tier > MAX_SOURCE_TIER {
        MAX_SOURCE_TIER
    } else {
        tier
    };
    // 2^(3 + 2 × tier)，直接拼出这个 double（指数最大 123，在范围内）。
    f64::from_bits(((1023 + 3 + 2 * tier) as u64) << 52)
}

/// 包大小不小于 `power` 的最低等级，结果在 `[0, 60]`。`power` 不是有限数或为负时 Java 抛
/// `IllegalArgumentException("Invalid source power")`，这里返回 `None`。Java: `getTierFromPower(power)`
#[inline]
pub fn tier_from_power(power: f64) -> Option<i32> {
    if !power.is_finite() || power < 0.0 {
        return None;
    }
    let mut tier = 0;
    while tier < MAX_SOURCE_TIER && power_from_tier(tier) < power {
        tier += 1;
    }
    Some(tier)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: EnergyNetGlobal 类注释：“Tier 0 is 8 EU, tier 1 is 32 EU, tier 2 is 128 EU, tier 3 is 512 EU,
    //   tier 4 is 2048 EU”；getPowerFromTier：“A tier above 60 is treated as 60. A negative tier returns 0.”
    #[test]
    fn a_source_tier_is_eight_times_four_to_the_tier() {
        assert_eq!(power_from_tier(0), 8.0);
        assert_eq!(power_from_tier(1), 32.0);
        assert_eq!(power_from_tier(2), 128.0);
        assert_eq!(power_from_tier(3), 512.0);
        assert_eq!(power_from_tier(4), 2048.0);
        assert_eq!(power_from_tier(-1), 0.0);
        assert_eq!(power_from_tier(61), power_from_tier(60));
        // 8 × 4^60 = 2^123
        assert_eq!(power_from_tier(60), 2f64.powi(123));
    }

    // Java: getTierFromPower：“the lowest tier whose packet size is equal to or more than power. The result is
    //   in [0, 60]”；非有限或负数抛 "Invalid source power"。
    #[test]
    fn the_tier_of_a_power_is_the_lowest_that_carries_it() {
        assert_eq!(tier_from_power(0.0), Some(0));
        assert_eq!(tier_from_power(8.0), Some(0));
        assert_eq!(tier_from_power(8.5), Some(1));
        assert_eq!(tier_from_power(32.0), Some(1));
        assert_eq!(tier_from_power(33.0), Some(2));
        assert_eq!(tier_from_power(512.0), Some(3));
        assert_eq!(tier_from_power(f64::MAX), Some(60));
        assert_eq!(tier_from_power(-1.0), None);
        assert_eq!(tier_from_power(f64::NAN), None);
        assert_eq!(tier_from_power(f64::INFINITY), None);
    }

    // Java: cableTierToSourceTier：“Source tiers start one above the cable tier index.”
    // Java GameTest: Round11583GameTests / Round1138GameTests 断言的额定电压（LV 32、MV 128、HV 512、EV 2048）
    //   正好是对应源等级的包大小。
    #[test]
    fn a_cable_tier_maps_to_the_source_tier_of_its_rating() {
        assert_eq!(cable_tier_to_source_tier(CableTier::Lv), 1);
        for tier in [CableTier::Lv, CableTier::Mv, CableTier::Hv, CableTier::Ev] {
            let source_tier = cable_tier_to_source_tier(tier);
            assert_eq!(power_from_tier(source_tier), tier.power_rating() as f64);
        }
    }
}
