//! 非负整数的记账：热量（HU）、动能（KU）适配器和燃料发电共用，不含任何游戏换算规则。
//! Java: core/api/util/BoundedUnits.java
//!
//! 调用方（Java）：`ConsumableGeneration`、`HeatStorage`、`KineticStorage`、`IHeatStorage`、
//! `IKineticStorage`。热和动能跟各自的功能阶段走，这里先搬，给 `consumable_generation` 用。

/// Java 抛异常的情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundedUnitsError {
    /// `multiplyDivide` 的参数有负数或除数不是正数。
    /// Java: `IllegalArgumentException("Non-negative ratio required")`
    NonNegativeRatioRequired,
    /// 结果放不进 `long`。Java: `BigInteger.longValueExact` 抛 `ArithmeticException`
    Overflow,
}

impl core::fmt::Display for BoundedUnitsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::NonNegativeRatioRequired => "Non-negative ratio required",
            Self::Overflow => "BigInteger out of long range",
        })
    }
}

/// 把 `amount` 夹到 `[0, max(0, capacity)]`。Java: `clamp(amount, capacity)`
#[inline]
pub const fn clamp(amount: i64, capacity: i64) -> i64 {
    let capacity = if capacity > 0 { capacity } else { 0 };
    let low = if capacity < amount { capacity } else { amount };
    if low > 0 { low } else { 0 }
}

/// 能收下多少：不超过剩余空间、请求量和单次上限。任何一项不合法或已经满了给 0。
/// Java: `receive(amount, capacity, requested, limit)`
#[inline]
pub fn receive(amount: i64, capacity: i64, requested: i64, limit: i64) -> i64 {
    if requested <= 0 || limit <= 0 || capacity <= 0 || amount < 0 || amount >= capacity {
        return 0;
    }
    (capacity - amount).min(requested.min(limit))
}

/// 能取出多少：不超过现有量、请求量和单次上限。Java: `extract(amount, requested, limit)`
#[inline]
pub fn extract(amount: i64, requested: i64, limit: i64) -> i64 {
    if amount <= 0 || requested <= 0 || limit <= 0 {
        return 0;
    }
    amount.min(requested.min(limit))
}

/// `value × multiplier / divisor`，向零取整，乘积溢出 `long` 也算得对（Java 走 `BigInteger`）。
/// Java: `multiplyDivide(value, multiplier, divisor)`
pub fn multiply_divide(
    value: i64,
    multiplier: i64,
    divisor: i64,
) -> Result<i64, BoundedUnitsError> {
    if value < 0 || multiplier < 0 || divisor <= 0 {
        return Err(BoundedUnitsError::NonNegativeRatioRequired);
    }
    if value == 0 || multiplier == 0 {
        return Ok(0);
    }
    // 两个非负 i64 的乘积放得进 i128；Java 先试 long 乘法再退回 BigInteger，结果相同。
    let exact = value as i128 * multiplier as i128 / divisor as i128;
    i64::try_from(exact).map_err(|_| BoundedUnitsError::Overflow)
}

/// 按百分比量化的仪表值：`minimum + percent × (maximum − minimum) / 100`，`percent` 是向下取整的
/// 百分比。容量不是正数或区间为空时给 `minimum`。Java: `gauge(amount, capacity, minimum, maximum)`
pub fn gauge(amount: i64, capacity: i64, minimum: i32, maximum: i32) -> i32 {
    if capacity <= 0 || maximum <= minimum {
        return minimum;
    }
    // clamp 之后 amount ≤ capacity，所以百分比 ≤ 100，不会出错。
    let percent = clamp(amount, capacity) as i128 * 100 / capacity as i128;
    let span = maximum as i64 - minimum as i64;
    (minimum as i64 + percent as i64 * span / 100) as i32
}

/// 有限的数取 `max(0, factor)`，`NaN` 和无穷给 0。Java: `nonNegativeFactor(factor)`
#[inline]
pub fn non_negative_factor(factor: f32) -> f32 {
    // Java 的 `Math.max(0, -0.0f)` 是 `0.0f`；`f32::max` 对 ±0 的结果不保证，所以直接比较。
    if factor.is_finite() && factor > 0.0 {
        factor
    } else {
        0.0
    }
}

/// 每次衰减掉多少：`amount × factor` 取整，至少 1，至多 `amount`；因子为 0 也衰减 1。
/// Java: `friction(amount, factor)`
#[inline]
pub fn friction(amount: i64, factor: f32) -> i64 {
    if amount <= 0 {
        return 0;
    }
    // Java 的 `amount * factor` 是 float 乘法（long 先转成 float），`(long)` 向零取整、超界饱和；
    // Rust 的 `as` 是同样的规则。
    let decayed = (amount as f32 * non_negative_factor(factor)) as i64;
    amount.min(decayed.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 没有直接调用这个类的 GameTest；期望值按 Java 源码手算，注释写的是对应的那一行。

    // Java: `clamp` = `Math.max(0, Math.min(Math.max(0, capacity), amount))`
    #[test]
    fn clamp_keeps_the_amount_between_zero_and_the_capacity() {
        assert_eq!(clamp(5, 10), 5);
        assert_eq!(clamp(15, 10), 10);
        assert_eq!(clamp(-3, 10), 0);
        assert_eq!(clamp(5, -1), 0);
        assert_eq!(clamp(i64::MAX, i64::MAX), i64::MAX);
    }

    // Java: `receive`：任何一项非法或 `amount >= capacity` 给 0；否则三者取小。
    #[test]
    fn receive_takes_the_smallest_of_room_request_and_limit() {
        assert_eq!(receive(0, 100, 30, 50), 30);
        assert_eq!(receive(90, 100, 30, 50), 10);
        assert_eq!(receive(0, 100, 80, 50), 50);
        assert_eq!(receive(100, 100, 1, 1), 0);
        assert_eq!(receive(120, 100, 1, 1), 0);
        assert_eq!(receive(-1, 100, 1, 1), 0);
        assert_eq!(receive(0, 0, 1, 1), 0);
        assert_eq!(receive(0, 100, 0, 1), 0);
        assert_eq!(receive(0, 100, 1, 0), 0);
    }

    // Java: `extract`
    #[test]
    fn extract_takes_the_smallest_of_stock_request_and_limit() {
        assert_eq!(extract(100, 30, 50), 30);
        assert_eq!(extract(20, 30, 50), 20);
        assert_eq!(extract(100, 80, 50), 50);
        assert_eq!(extract(0, 1, 1), 0);
        assert_eq!(extract(10, -1, 1), 0);
        assert_eq!(extract(10, 1, 0), 0);
    }

    // Java: `multiplyDivide`：负数或除数 ≤ 0 抛 "Non-negative ratio required"；long 乘法会溢出时走
    //   BigInteger，结果放不进 long 时 `longValueExact` 抛 ArithmeticException。
    #[test]
    fn multiply_divide_is_exact_past_the_long_product() {
        assert_eq!(multiply_divide(7, 3, 2), Ok(10));
        assert_eq!(multiply_divide(0, 3, 2), Ok(0));
        assert_eq!(multiply_divide(7, 0, 2), Ok(0));
        // 乘积约 2^65，溢出 long，但除以 8 之后放得下。
        assert_eq!(multiply_divide(i64::MAX, 4, 8), Ok(i64::MAX / 2));
        assert_eq!(multiply_divide(i64::MAX, 3, 3), Ok(i64::MAX));
        assert_eq!(
            multiply_divide(i64::MAX, 2, 1),
            Err(BoundedUnitsError::Overflow)
        );
        assert_eq!(
            multiply_divide(-1, 1, 1),
            Err(BoundedUnitsError::NonNegativeRatioRequired)
        );
        assert_eq!(
            multiply_divide(1, -1, 1),
            Err(BoundedUnitsError::NonNegativeRatioRequired)
        );
        assert_eq!(
            multiply_divide(1, 1, 0),
            Err(BoundedUnitsError::NonNegativeRatioRequired)
        );
        // Java 先检查参数，再看是不是 0。
        assert_eq!(
            multiply_divide(0, 1, 0),
            Err(BoundedUnitsError::NonNegativeRatioRequired)
        );
    }

    // Java: `gauge` = `minimum + percent * (maximum - minimum) / 100`，`percent = amount * 100 / capacity`
    //   向下取整；"Preserve the existing SI percentage quantization without overflow in amount * 100"。
    #[test]
    fn gauge_quantizes_to_whole_percent() {
        // 1/3 → 33%，13 格的仪表 → 0 + 33 × 13 / 100 = 4
        assert_eq!(gauge(1, 3, 0, 13), 4);
        assert_eq!(gauge(3, 3, 0, 13), 13);
        assert_eq!(gauge(0, 3, 0, 13), 0);
        assert_eq!(gauge(99, 100, 0, 13), 12);
        assert_eq!(gauge(50, 100, 2, 12), 7);
        // 超量按满、负数按空
        assert_eq!(gauge(500, 100, 0, 13), 13);
        assert_eq!(gauge(-5, 100, 0, 13), 0);
        // amount × 100 溢出 long 的容量
        assert_eq!(gauge(i64::MAX / 2, i64::MAX, 0, 100), 49);
        assert_eq!(gauge(10, 0, 3, 13), 3);
        assert_eq!(gauge(10, 100, 5, 5), 5);
    }

    // Java: `nonNegativeFactor` = `Float.isFinite(factor) ? Math.max(0, factor) : 0`
    #[test]
    fn a_factor_is_finite_and_not_negative() {
        assert_eq!(non_negative_factor(0.25), 0.25);
        assert_eq!(non_negative_factor(-0.5), 0.0);
        assert_eq!(non_negative_factor(f32::NAN), 0.0);
        assert_eq!(non_negative_factor(f32::INFINITY), 0.0);
        assert!(non_negative_factor(-0.0).is_sign_positive());
    }

    // Java: `friction` = `Math.min(amount, Math.max(1, (long) (amount * nonNegativeFactor(factor))))`；
    //   "SI's existing minimum decay of one unit is preserved, including a zero factor."
    #[test]
    fn friction_decays_at_least_one_unit() {
        assert_eq!(friction(1000, 0.01), 10);
        assert_eq!(friction(1000, 0.0), 1);
        assert_eq!(friction(50, 0.001), 1);
        assert_eq!(friction(10, 2.0), 10);
        assert_eq!(friction(10, f32::NAN), 1);
        assert_eq!(friction(0, 0.5), 0);
        assert_eq!(friction(-4, 0.5), 0);
        // long → float 先丢精度：2^53 + 1 变成 2^53，再乘 0.5
        assert_eq!(friction((1 << 53) + 1, 0.5), 1 << 52);
    }
}
