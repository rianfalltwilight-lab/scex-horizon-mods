//! 别的模组的电池接进 SI 电网时扮演的角色（0.1.11.1），带电量的死区。
//! Java: core/runtime/energy/engine/StorageHysteresis.java
//!
//! **0.1.11.276 起引擎只用 [`initial`]**：电池闲置 3 帧就换角色（充电中没有电进来且有存量，或者供电中
//! 没有电出去且没满），所以电池充到满、放到空。[`next`] 是旧的死区规则，照搬下来。

/// 电量百分比达到或超过它时变成供电方。
// Java: core/runtime/energy/engine/StorageHysteresis.java DISCHARGE_PERCENT
pub const DISCHARGE_PERCENT: i64 = 90;

/// 电量百分比降到或低于它时变成受电方。
// Java: core/runtime/energy/engine/StorageHysteresis.java CHARGE_PERCENT
pub const CHARGE_PERCENT: i64 = 10;

/// 电池在一个 tick 里的角色。Java: `StorageHysteresis.Role`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Charge,
    Discharge,
}

/// 第一次的角色：存量不少于一半是供电方，否则是受电方；没有容量的是受电方。Java: `initial(stored, capacity)`
#[inline]
pub const fn initial(stored: i64, capacity: i64) -> Role {
    if capacity <= 0 {
        return Role::Charge;
    }
    let held = if stored > 0 { stored } else { 0 };
    // Java: `Math.max(0, stored) * 2 >= capacity`（long 乘法，溢出时回绕）
    if held.wrapping_mul(2) >= capacity {
        Role::Discharge
    } else {
        Role::Charge
    }
}

/// `current` 之后的角色。`None` 给出第一次的角色。Java: `next(current, stored, capacity)`
pub fn next(current: Option<Role>, stored: i64, capacity: i64) -> Role {
    let Some(current) = current else {
        return initial(stored, capacity);
    };
    if capacity <= 0 {
        return Role::Charge;
    }
    let held = stored.min(capacity).max(0);
    let (high, low) = if capacity < i64::MAX / 100 {
        (
            held * 100 >= capacity * DISCHARGE_PERCENT,
            held * 100 <= capacity * CHARGE_PERCENT,
        )
    } else {
        // held × 100 超过 9.2e16 才会溢出 long；那时用 double 比。
        let share = held as f64 / capacity as f64 * 100.0;
        (
            share >= DISCHARGE_PERCENT as f64,
            share <= CHARGE_PERCENT as f64,
        )
    };
    if high {
        Role::Discharge
    } else if low {
        Role::Charge
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 没有直接调用这个类的 GameTest；期望值按 Java 的类注释写：
    //   “The first role of a battery: provider at half charge or more, else acceptor. A battery without capacity
    //   is an acceptor.”
    #[test]
    fn the_first_role_depends_on_half_charge() {
        assert_eq!(initial(50, 100), Role::Discharge);
        assert_eq!(initial(49, 100), Role::Charge);
        assert_eq!(initial(-5, 100), Role::Charge);
        assert_eq!(initial(100, 0), Role::Charge);
        assert_eq!(next(None, 50, 100), Role::Discharge);
    }

    // Java: 类注释：“At 90 % or more the battery becomes a provider ... At 10 % or less it becomes an acceptor ...
    //   Between the two it keeps its role.”
    #[test]
    fn the_dead_band_keeps_the_role() {
        assert_eq!(next(Some(Role::Charge), 89, 100), Role::Charge);
        assert_eq!(next(Some(Role::Charge), 90, 100), Role::Discharge);
        assert_eq!(next(Some(Role::Discharge), 11, 100), Role::Discharge);
        assert_eq!(next(Some(Role::Discharge), 10, 100), Role::Charge);
        assert_eq!(next(Some(Role::Discharge), 50, 0), Role::Charge);
        // 容量很大时走 double 的分支（`capacity >= Long.MAX_VALUE / 100`），规则相同：满的供电、空的受电、一半保持。
        assert_eq!(
            next(Some(Role::Charge), i64::MAX, i64::MAX),
            Role::Discharge
        );
        assert_eq!(next(Some(Role::Discharge), 0, i64::MAX), Role::Charge);
        assert_eq!(
            next(Some(Role::Discharge), i64::MAX / 2, i64::MAX),
            Role::Discharge
        );
        assert_eq!((DISCHARGE_PERCENT, CHARGE_PERCENT), (90, 10));
    }
}
