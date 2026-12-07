//! Java 标准库里结果和 Rust 同名函数不同的几个数学函数。数值要和 Java 版逐位相同的地方用这里的。

/// Java: `Math.round(double)`：四舍五入到 long，正好一半时往正无穷方向；NaN 得 0，越界饱和。
///
/// Rust 的 `f64::round` 在一半时远离 0（-6.5 → -7，Java 是 -6）；`floor(x + 0.5)` 在
/// 0.49999999999999994 这类值上会错（Java 7 起修正过），所以这里比较小数部分。
#[inline]
pub fn round(value: f64) -> i64 {
    let floor = value.floor();
    // 很大的数没有小数部分，`value - floor` 是 0，不会走到加一。
    if value - floor >= 0.5 {
        (floor as i64).saturating_add(1)
    } else {
        floor as i64
    }
}

/// Java: `Math.round(float)`：四舍五入到 int，规则同上。
#[inline]
pub fn round_f32(value: f32) -> i32 {
    // f32 转 f64 是精确的，结果再饱和到 int 的范围。
    let rounded = round(f64::from(value));
    rounded.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: Math.round 的文档：floor(a + 1/2)，一半往正无穷；NaN → 0；越界 → Long.MIN/MAX_VALUE。
    #[test]
    fn round_matches_java() {
        assert_eq!(round(6.5), 7);
        assert_eq!(round(-6.5), -6);
        assert_eq!(round(2.4), 2);
        assert_eq!(round(-2.6), -3);
        assert_eq!(round(0.499_999_999_999_999_94), 0);
        assert_eq!(round(f64::NAN), 0);
        assert_eq!(round(f64::INFINITY), i64::MAX);
        assert_eq!(round(f64::NEG_INFINITY), i64::MIN);
        assert_eq!(round(1e300), i64::MAX);
    }

    #[test]
    fn round_f32_matches_java() {
        assert_eq!(round_f32(127.5), 128);
        assert_eq!(round_f32(-0.5), 0);
        assert_eq!(round_f32(63.75), 64);
        assert_eq!(round_f32(f32::NAN), 0);
        assert_eq!(round_f32(1e30), i32::MAX);
    }
}
