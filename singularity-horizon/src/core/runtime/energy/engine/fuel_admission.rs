//! 消耗一个物品或一整个合并的经验球之前的准入检查。
//! Java: core/runtime/energy/engine/FuelAdmission.java

/// 能收下的燃料值；0 表示不要动来源（消耗之后再饱和就亏了）。
/// Java: `FuelAdmission.accepted(stored, value, count)`
#[inline]
pub const fn accepted(stored: i32, value: i32, count: i32) -> i32 {
    if stored < 0 || value <= 0 || count <= 0 {
        return 0;
    }
    let total = value as i64 * count as i64;
    if total <= (i32::MAX - stored) as i64 {
        total as i32
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 没有直接调用这个类的 GameTest；按 Java 源码的三行手算：
    //   非法输入给 0；`value × count` 放得进 `Integer.MAX_VALUE - stored` 才收，收就是全收。
    #[test]
    fn fuel_is_taken_whole_or_not_at_all() {
        assert_eq!(accepted(0, 5, 3), 15);
        assert_eq!(accepted(100, 7, 1), 7);
        assert_eq!(accepted(-1, 5, 3), 0);
        assert_eq!(accepted(0, 0, 3), 0);
        assert_eq!(accepted(0, 5, 0), 0);
        assert_eq!(accepted(i32::MAX - 15, 5, 3), 15);
        assert_eq!(accepted(i32::MAX - 14, 5, 3), 0);
        assert_eq!(accepted(0, i32::MAX, 2), 0);
    }
}
