//! 非负 EU 数量：整数部分覆盖整个 `long` 的非负范围，另带 52 位二进制小数。
//! Java: core/runtime/energy/engine/EnergyAmount.java
//!
//! Java 版是 `record EnergyAmount(long whole, long fraction)`。这里把两部分放进一个 `u128`
//! （单位 2^-52 EU），加、减、比较都是一条整数运算，不分配。`whole()` / `fraction()` 取出的值和
//! Java 的两个分量相同，所以存档里的 `energy`（long）和 `scex_energy_fraction` 可以原样读写。
//!
//! Java 抛异常的地方改成返回 `Result`（和 `EnergyPacketPolicy` 一样的理由）。

use std::fmt;

use super::consts::{FRACTION_BITS, UNITS};

/// Java 版抛出的几种异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnergyAmountError {
    /// Java: 构造函数 `whole < 0 || fraction < 0 || fraction >= UNITS`
    InvalidBalance,
    /// Java: `fromDouble` 的 `!Double.isFinite(amount) || amount < 0 || amount >= 0x1p63`
    DoubleOutOfRange,
    /// Java: `add` 里 `Math.addExact` / `Math.incrementExact` 的 `ArithmeticException`，
    /// 以及 `fromUnits` 里 `longValueExact` 的 `ArithmeticException`
    Overflow,
    /// Java: `subtract` 的 `compareTo(other) < 0`
    NegativeResult,
}

impl fmt::Display for EnergyAmountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 前三条和 Java 的异常消息相同；溢出在 Java 里是 JDK 的 "long overflow"。
        f.write_str(match self {
            Self::InvalidBalance => "Invalid EU balance",
            Self::DoubleOutOfRange => "Double EU outside supported range",
            Self::Overflow => "long overflow",
            Self::NegativeResult => "Negative EU result",
        })
    }
}

impl std::error::Error for EnergyAmountError {}

/// 非负 EU。内部是单位数（1 EU = 2^52 单位），恒小于 2^115（整数部分小于 2^63）。
/// 派生的 `Ord` 就是 Java 的 `compareTo`（先比整数部分，再比小数部分）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnergyAmount(u128);

/// 单位数的上限（不含）：整数部分最大是 `Long.MAX_VALUE`。
const LIMIT: u128 = 1 << (63 + FRACTION_BITS);
const FRACTION_MASK: u128 = (UNITS as u128) - 1;
/// 2^-52，精确。
const UNIT_AS_DOUBLE: f64 = 1.0 / (UNITS as f64);
/// 2^63，精确。
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

impl EnergyAmount {
    /// Java: `EnergyAmount.FRACTION_BITS`
    pub const FRACTION_BITS: u32 = FRACTION_BITS;
    /// Java: `EnergyAmount.UNITS`
    pub const UNITS: i64 = UNITS;
    /// Java: `EnergyAmount.ZERO`
    pub const ZERO: Self = Self(0);

    /// Java: `new EnergyAmount(whole, fraction)`
    #[inline]
    pub const fn new(whole: i64, fraction: i64) -> Result<Self, EnergyAmountError> {
        if whole < 0 || fraction < 0 || fraction >= UNITS {
            return Err(EnergyAmountError::InvalidBalance);
        }
        Ok(Self(((whole as u128) << FRACTION_BITS) | fraction as u128))
    }

    /// Java: `EnergyAmount.of(whole)`
    #[inline]
    pub const fn of(whole: i64) -> Result<Self, EnergyAmountError> {
        Self::new(whole, 0)
    }

    /// 整数 EU，不可能为负，所以不会失败。
    #[inline]
    pub const fn of_u32(whole: u32) -> Self {
        Self((whole as u128) << FRACTION_BITS)
    }

    /// Java: `EnergyAmount.fromDouble(amount)`。比网格细的输入舍入一次，误差不超过半个单位。
    pub fn from_double(amount: f64) -> Result<Self, EnergyAmountError> {
        if !amount.is_finite() || amount < 0.0 || amount >= TWO_POW_63 {
            return Err(EnergyAmountError::DoubleOutOfRange);
        }
        // Java: `long whole = (long) amount;`（向零截断；输入非负且小于 2^63，不饱和）
        let whole = amount as i64;
        // Java: `Math.round((amount - whole) * UNITS)`。差值在 [0, 1)，乘 2^52 是精确的；
        // Math.round 对非负数是“四舍五入，恰好一半时向上”，和 f64::round（一半时远离零）相同。
        let fraction = ((amount - whole as f64) * UNITS as f64).round() as i64;
        if fraction == UNITS {
            // Java: `of(Math.incrementExact(whole))`
            return match whole.checked_add(1) {
                Some(next) => Self::of(next),
                None => Err(EnergyAmountError::Overflow),
            };
        }
        Self::new(whole, fraction)
    }

    /// Java: `toDouble()` = `whole + Math.scalb((double) fraction, -FRACTION_BITS)`
    #[inline]
    pub fn to_double(self) -> f64 {
        self.whole() as f64 + self.fraction() as f64 * UNIT_AS_DOUBLE
    }

    /// 整数部分。Java: `whole()`
    #[inline]
    pub const fn whole(self) -> i64 {
        (self.0 >> FRACTION_BITS) as i64
    }

    /// 小数部分，单位 2^-52 EU，范围 `0..UNITS`。Java: `fraction()`
    #[inline]
    pub const fn fraction(self) -> i64 {
        (self.0 & FRACTION_MASK) as i64
    }

    /// Java: `isZero()`
    #[inline]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Java: `min(other)`
    #[inline]
    pub const fn min(self, other: Self) -> Self {
        if self.0 <= other.0 { self } else { other }
    }

    /// Java: `add(other)`。整数部分超过 `Long.MAX_VALUE` 时 Java 抛 `ArithmeticException`。
    #[inline]
    pub const fn try_add(self, other: Self) -> Result<Self, EnergyAmountError> {
        // 两个操作数都小于 2^115，和不会超过 u128。
        let sum = self.0 + other.0;
        if sum >= LIMIT {
            return Err(EnergyAmountError::Overflow);
        }
        Ok(Self(sum))
    }

    /// Java: `subtract(other)`。结果为负时 Java 抛 `IllegalArgumentException`。
    #[inline]
    pub const fn try_sub(self, other: Self) -> Result<Self, EnergyAmountError> {
        if self.0 < other.0 {
            return Err(EnergyAmountError::NegativeResult);
        }
        Ok(Self(self.0 - other.0))
    }

    /// 离 `capacity` 还差多少；已经达到或超过时为 0。Java: `roomBelow(capacity)`
    /// （`capacity < 0` 时 Java 在 `of(capacity)` 里抛 `IllegalArgumentException`）。
    #[inline]
    pub const fn room_below(self, capacity: i64) -> Result<Self, EnergyAmountError> {
        let ceiling = match Self::of(capacity) {
            Ok(ceiling) => ceiling,
            Err(error) => return Err(error),
        };
        if self.0 >= ceiling.0 {
            Ok(Self::ZERO)
        } else {
            Ok(Self(ceiling.0 - self.0))
        }
    }

    /// 单位数（1 EU = 2^52）。Java: `units()`（`BigInteger`）
    #[inline]
    pub const fn units(self) -> u128 {
        self.0
    }

    /// Java: `fromUnits(units)`。负数在类型上不可能；整数部分超出 `long` 时 Java 抛
    /// `ArithmeticException`。
    #[inline]
    pub const fn from_units(units: u128) -> Result<Self, EnergyAmountError> {
        if units >= LIMIT {
            return Err(EnergyAmountError::Overflow);
        }
        Ok(Self(units))
    }

    /// 调用方已保证 `units < 2^115`。
    #[inline]
    pub(crate) const fn from_units_unchecked(units: u128) -> Self {
        debug_assert!(units < LIMIT);
        Self(units)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eu(whole: i64) -> EnergyAmount {
        EnergyAmount::of(whole).unwrap()
    }

    // 性能要求：16 字节的 Copy 值，热路径上不分配。
    #[test]
    fn is_a_sixteen_byte_copy_value() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<EnergyAmount>();
        assert_eq!(std::mem::size_of::<EnergyAmount>(), 16);
    }

    // Java: EnergyAmount.java `FRACTION_BITS = 52`、`UNITS = 1L << FRACTION_BITS`、`ZERO = new EnergyAmount(0, 0)`。
    #[test]
    fn constants_match_java() {
        assert_eq!(EnergyAmount::FRACTION_BITS, 52);
        assert_eq!(EnergyAmount::UNITS, 4_503_599_627_370_496);
        assert_eq!(EnergyAmount::ZERO, EnergyAmount::new(0, 0).unwrap());
        assert!(EnergyAmount::ZERO.is_zero());
    }

    // Java: EnergyAmount 紧凑构造函数 `whole < 0 || fraction < 0 || fraction >= UNITS` 抛 "Invalid EU balance"。
    #[test]
    fn constructor_rejects_what_java_rejects() {
        let invalid = Err(EnergyAmountError::InvalidBalance);
        assert_eq!(EnergyAmount::new(-1, 0), invalid);
        assert_eq!(EnergyAmount::new(0, -1), invalid);
        assert_eq!(EnergyAmount::new(0, EnergyAmount::UNITS), invalid);
        assert!(EnergyAmount::new(i64::MAX, EnergyAmount::UNITS - 1).is_ok());
        assert_eq!(EnergyAmount::of(-1), invalid);
        assert_eq!(
            EnergyAmountError::InvalidBalance.to_string(),
            "Invalid EU balance"
        );
    }

    // Java: record 的两个分量原样取回。
    #[test]
    fn whole_and_fraction_round_trip() {
        let amount = EnergyAmount::new(123, 456).unwrap();
        assert_eq!(amount.whole(), 123);
        assert_eq!(amount.fraction(), 456);
        let top = EnergyAmount::new(i64::MAX, EnergyAmount::UNITS - 1).unwrap();
        assert_eq!(top.whole(), i64::MAX);
        assert_eq!(top.fraction(), EnergyAmount::UNITS - 1);
        assert_eq!(EnergyAmount::of_u32(32), eu(32));
    }

    // Java GameTest: EnergyEngineAuditGameTests.characterizeBoostThroughputAndPacketAllocation
    //   变压器的余额 `equals(EnergyAmount.fromDouble(100.75))`。
    // Java GameTest: EnergyEngineRegressionGameTests.transformerOffThreadSaveAndReadMatchActiveCellBalance
    //   `EnergyAmount.fromDouble(123.75)`、`fromDouble(50.5)`。
    // 0.75 = 3 × 2^50 个单位，0.5 = 2^51 个单位（按 Java 的 `Math.round((amount - whole) * UNITS)` 手算）。
    #[test]
    fn from_double_matches_the_transformer_gametests() {
        let amount = EnergyAmount::from_double(100.75).unwrap();
        assert_eq!(amount.whole(), 100);
        assert_eq!(amount.fraction(), 3 << 50);
        assert_eq!(amount.to_double(), 100.75);
        let initial = EnergyAmount::from_double(123.75).unwrap();
        let delta = EnergyAmount::from_double(50.5).unwrap();
        assert_eq!(delta.fraction(), 1 << 51);
        // 123.75 + 50.5 = 174.25
        assert_eq!(
            initial.try_add(delta).unwrap(),
            EnergyAmount::from_double(174.25).unwrap()
        );
    }

    // Java: fromDouble 的范围检查：非有限、负数、>= 2^63 抛 "Double EU outside supported range"。
    #[test]
    fn from_double_rejects_out_of_range() {
        let invalid = Err(EnergyAmountError::DoubleOutOfRange);
        assert_eq!(EnergyAmount::from_double(f64::NAN), invalid);
        assert_eq!(EnergyAmount::from_double(f64::INFINITY), invalid);
        assert_eq!(EnergyAmount::from_double(-0.5), invalid);
        assert_eq!(
            EnergyAmount::from_double(9_223_372_036_854_775_808.0),
            invalid
        );
        assert_eq!(EnergyAmount::from_double(0.0), Ok(EnergyAmount::ZERO));
        // Java: `-0.0 < 0` 为假，所以 -0.0 得到 0。
        assert_eq!(EnergyAmount::from_double(-0.0), Ok(EnergyAmount::ZERO));
    }

    // Java: fromDouble 的舍入：`Math.round` 一半时向上；舍入到 UNITS 时进位到整数部分。
    //   2^-53 是半个单位 → 1 个单位；1 - 2^-53（小于 1 的最大 double）的小数部分舍入到 UNITS → 进位成 1 EU。
    #[test]
    fn from_double_rounds_half_up_and_carries() {
        let half_unit = 1.0 / 9_007_199_254_740_992.0; // 2^-53
        assert_eq!(
            EnergyAmount::from_double(half_unit).unwrap(),
            EnergyAmount::new(0, 1).unwrap()
        );
        assert_eq!(EnergyAmount::from_double(1.0 - half_unit).unwrap(), eu(1));
        // 比半个单位小：舍到 0。
        assert_eq!(
            EnergyAmount::from_double(half_unit / 2.0).unwrap(),
            EnergyAmount::ZERO
        );
    }

    // Java: compareTo 先比 whole 再比 fraction；min 在相等或更小时返回自己。
    #[test]
    fn ordering_is_whole_then_fraction() {
        let small = EnergyAmount::new(1, EnergyAmount::UNITS - 1).unwrap();
        let large = EnergyAmount::new(2, 0).unwrap();
        assert!(small < large);
        assert_eq!(small.min(large), small);
        assert_eq!(large.min(small), small);
        assert!(EnergyAmount::new(2, 1).unwrap() > large);
    }

    // Java: add 的小数进位（`nextFraction >= UNITS` 时整数部分加一）和 subtract 的借位，手算。
    #[test]
    fn add_carries_and_subtract_borrows() {
        let half = EnergyAmount::new(0, EnergyAmount::UNITS / 2).unwrap();
        let one_and_half = EnergyAmount::new(1, EnergyAmount::UNITS / 2).unwrap();
        assert_eq!(one_and_half.try_add(half).unwrap(), eu(2));
        assert_eq!(eu(2).try_sub(half).unwrap(), one_and_half);
        assert_eq!(eu(2).try_sub(eu(2)).unwrap(), EnergyAmount::ZERO);
    }

    // Java: add 用 `Math.addExact` / `Math.incrementExact`，整数部分超过 Long.MAX_VALUE 抛 ArithmeticException；
    //   subtract 在结果为负时抛 "Negative EU result"。
    #[test]
    fn add_overflow_and_negative_results_are_errors() {
        let top = eu(i64::MAX);
        assert_eq!(top.try_add(eu(1)), Err(EnergyAmountError::Overflow));
        let almost = EnergyAmount::new(i64::MAX, EnergyAmount::UNITS - 1).unwrap();
        assert_eq!(
            almost.try_add(EnergyAmount::new(0, 1).unwrap()),
            Err(EnergyAmountError::Overflow)
        );
        assert_eq!(eu(1).try_sub(eu(2)), Err(EnergyAmountError::NegativeResult));
        assert_eq!(
            EnergyAmountError::NegativeResult.to_string(),
            "Negative EU result"
        );
    }

    // Java: roomBelow：`compareTo(ceiling) >= 0 ? ZERO : ceiling.subtract(this)`，手算。
    // Java GameTest: Round1112GameTests.maxMinShareMeetsSmallDemandsFirst 的中继需求
    //   （`relayDemand` = `quote.exactAmount().roomBelow(perTick)`）：存 0、每 tick 输出 32 的储能要 32。
    #[test]
    fn room_below_is_the_gap_to_capacity() {
        assert_eq!(EnergyAmount::ZERO.room_below(32), Ok(eu(32)));
        assert_eq!(eu(10).room_below(32), Ok(eu(22)));
        assert_eq!(eu(32).room_below(32), Ok(EnergyAmount::ZERO));
        assert_eq!(eu(40).room_below(32), Ok(EnergyAmount::ZERO));
        let quarter = EnergyAmount::from_double(0.25).unwrap();
        assert_eq!(
            quarter.room_below(1),
            Ok(EnergyAmount::from_double(0.75).unwrap())
        );
        assert_eq!(eu(1).room_below(-1), Err(EnergyAmountError::InvalidBalance));
    }

    // Java: units() = whole << 52 | fraction；fromUnits 是它的逆运算，整数部分超出 long 时抛 ArithmeticException。
    #[test]
    fn units_round_trip() {
        let amount = EnergyAmount::new(7, 9).unwrap();
        assert_eq!(amount.units(), (7u128 << 52) + 9);
        assert_eq!(EnergyAmount::from_units(amount.units()), Ok(amount));
        assert_eq!(
            EnergyAmount::from_units(1u128 << 115),
            Err(EnergyAmountError::Overflow)
        );
        assert_eq!(
            EnergyAmount::from_units((1u128 << 115) - 1)
                .unwrap()
                .whole(),
            i64::MAX
        );
    }
}
