//! 消耗品 → 能量的整数记账：没发出去的能量留在存档的缓冲里。
//! Java: core/runtime/energy/engine/ConsumableGeneration.java
//!
//! 调用方（Java）：`FluidFuelGeneration`、`StoredFuelGeneration`，以及半流质、水力、掉落物、经验、
//! 感应发电机和两种热量发生器、斯特林动能发生器。它们在阶段 3.2 和各自的功能阶段搬。

use crate::core::api::util::bounded_units;

/// Java 抛 `IllegalArgumentException` 的情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsumableGenerationError {
    /// Java: `"Invalid legacy fuel bounds"`
    InvalidLegacyFuelBounds,
    /// Java: `"Invalid consumable generation state"`
    InvalidState,
}

impl core::fmt::Display for ConsumableGenerationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::InvalidLegacyFuelBounds => "Invalid legacy fuel bounds",
            Self::InvalidState => "Invalid consumable generation state",
        })
    }
}

/// 一次发电的结果。Java: `ConsumableGeneration.Step`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// 这次消耗的燃料单位数。
    pub fuel_consumed: i64,
    /// 剩下的燃料单位数。
    pub fuel_remaining: i64,
    /// 发完之后缓冲里剩的能量（存档）。
    pub buffered_energy: i64,
    /// 不耗燃料的那部分（环境发电）。
    pub ambient_generated: i64,
    /// 来自缓冲和燃料的那部分。
    pub fuel_generated: i64,
}

impl Step {
    /// 这次一共发出的能量。Java: `Step.generated()`
    #[inline]
    pub const fn generated(&self) -> i64 {
        self.ambient_generated + self.fuel_generated
    }
}

/// 把旧版的“已预留的燃料单位数 + 当前单位里已经发出的部分”换成剩余的能量额度。
/// Java: `legacyCredit(reservedUnits, emittedPartial, perUnit, maximumUnits)`
pub fn legacy_credit(
    reserved_units: i64,
    emitted_partial: i64,
    per_unit: i64,
    maximum_units: i64,
) -> Result<i64, ConsumableGenerationError> {
    if per_unit <= 0 || maximum_units < 0 || maximum_units > i64::MAX / per_unit {
        return Err(ConsumableGenerationError::InvalidLegacyFuelBounds);
    }
    let units = bounded_units::clamp(reserved_units, maximum_units);
    let emitted = bounded_units::clamp(emitted_partial, per_unit - 1);
    Ok((units * per_unit - emitted).max(0))
}

/// 这个 tick 发多少电、耗多少燃料。先用环境发电，再用缓冲，最后才动新燃料；
/// 最后一个燃料单位发不完的部分留进缓冲。
///
/// - `fuel`：现有燃料单位数；`buffered`：缓冲里的能量；`per_unit`：每单位燃料的能量；
/// - `rate`：每 tick 最多发多少（不含环境发电）；`room`：输出端还能收多少；`ambient`：环境发电量。
///
/// Java: `plan(fuel, buffered, perUnit, rate, room, ambient)`
pub fn plan(
    fuel: i64,
    buffered: i64,
    per_unit: i64,
    rate: i64,
    room: i64,
    ambient: i64,
) -> Result<Step, ConsumableGenerationError> {
    // Java 注释：迁移过来的旧发电机可能已经预留了一整桶的能量，先花掉它再消耗新燃料，不截成一个单位的余数。
    if fuel < 0 || per_unit <= 0 || buffered < 0 || rate < 0 || room < 0 || ambient < 0 {
        return Err(ConsumableGenerationError::InvalidState);
    }
    let free_output = room.min(ambient);
    let wanted = (room - free_output).min(rate);
    let from_buffer = buffered.min(wanted);
    let missing = wanted - from_buffer;
    if missing == 0 {
        return Ok(Step {
            fuel_consumed: 0,
            fuel_remaining: fuel,
            buffered_energy: buffered - from_buffer,
            ambient_generated: free_output,
            fuel_generated: from_buffer,
        });
    }
    let needed = (missing - 1) / per_unit + 1;
    let consumed = fuel.min(needed);
    // Java 注释：最后一个单位超出请求量时避免乘法溢出。consumed < needed 时
    // consumed × per_unit ≤ (needed − 1) × per_unit ≤ missing − 1，不会溢出。
    let from_fuel = if consumed == needed {
        missing
    } else {
        consumed * per_unit
    };
    let remainder = if consumed == needed && missing % per_unit != 0 {
        per_unit - missing % per_unit
    } else {
        0
    };
    Ok(Step {
        fuel_consumed: consumed,
        fuel_remaining: fuel - consumed,
        buffered_energy: remainder,
        ambient_generated: free_output,
        fuel_generated: from_buffer + from_fuel,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // 没有直接调用这个类的 GameTest；期望值按 Java 源码手算。

    fn step(consumed: i64, remaining: i64, buffered: i64, ambient: i64, fuel: i64) -> Step {
        Step {
            fuel_consumed: consumed,
            fuel_remaining: remaining,
            buffered_energy: buffered,
            ambient_generated: ambient,
            fuel_generated: fuel,
        }
    }

    // Java: `plan`：缓冲够用时不动燃料（`missing == 0` 那条返回）。
    #[test]
    fn the_buffer_is_spent_before_fresh_fuel() {
        assert_eq!(plan(5, 100, 40, 30, 1000, 0), Ok(step(0, 5, 70, 0, 30)));
        // 输出端只收 10：只发 10，缓冲留 90。
        assert_eq!(plan(5, 100, 40, 30, 10, 0), Ok(step(0, 5, 90, 0, 10)));
    }

    // Java: `plan`：缺的部分按 per_unit 向上取整消耗燃料，最后一个单位的余数进缓冲。
    #[test]
    fn the_last_unit_leaves_its_remainder_in_the_buffer() {
        // 缓冲 10，要 30：缺 20，一个单位 40 → 耗 1，余 20 进缓冲。
        assert_eq!(plan(5, 10, 40, 30, 1000, 0), Ok(step(1, 4, 20, 0, 30)));
        // 正好用完整数个单位：缺 80 = 2 × 40 → 耗 2，缓冲 0。
        assert_eq!(plan(5, 0, 40, 80, 1000, 0), Ok(step(2, 3, 0, 0, 80)));
        // 燃料不够：只有 1 个单位，缺 80 → 发 40，缓冲 0。
        assert_eq!(plan(1, 0, 40, 80, 1000, 0), Ok(step(1, 0, 0, 0, 40)));
        // 没燃料也没缓冲：什么都不发。
        assert_eq!(plan(0, 0, 40, 80, 1000, 0), Ok(step(0, 0, 0, 0, 0)));
    }

    // Java: `plan`：环境发电先占输出空间（`freeOutput = min(room, ambient)`），剩下的空间才给燃料。
    #[test]
    fn ambient_output_comes_first_and_is_free() {
        let result = plan(5, 0, 40, 30, 50, 25).unwrap();
        assert_eq!(result, step(1, 4, 15, 25, 25));
        assert_eq!(result.generated(), 50);
        // 环境发电把空间占满：燃料不动。
        assert_eq!(plan(5, 7, 40, 30, 20, 25), Ok(step(0, 5, 7, 20, 0)));
    }

    // Java: `plan` 对任何负数或 perUnit ≤ 0 抛 "Invalid consumable generation state"。
    #[test]
    fn an_invalid_state_is_an_error() {
        let bad = Err(ConsumableGenerationError::InvalidState);
        assert_eq!(plan(-1, 0, 40, 1, 1, 0), bad);
        assert_eq!(plan(0, -1, 40, 1, 1, 0), bad);
        assert_eq!(plan(0, 0, 0, 1, 1, 0), bad);
        assert_eq!(plan(0, 0, 40, -1, 1, 0), bad);
        assert_eq!(plan(0, 0, 40, 1, -1, 0), bad);
        assert_eq!(plan(0, 0, 40, 1, 1, -1), bad);
    }

    // Java: `plan` 的溢出注释：很大的请求和很大的单位也不溢出。
    #[test]
    fn huge_values_do_not_overflow() {
        let per_unit = i64::MAX / 2;
        let result = plan(3, 0, per_unit, i64::MAX, i64::MAX, 0).unwrap();
        // 缺 i64::MAX：需要 3 个单位（2 个差 1），刚好有 3 个。
        assert_eq!(result.fuel_consumed, 3);
        assert_eq!(result.fuel_generated, i64::MAX);
        assert_eq!(result.buffered_energy, per_unit - i64::MAX % per_unit);
        // 只有 2 个单位：发 2 × per_unit = i64::MAX − 1。
        let short = plan(2, 0, per_unit, i64::MAX, i64::MAX, 0).unwrap();
        assert_eq!(short.fuel_generated, i64::MAX - 1);
    }

    // Java: `legacyCredit` = `max(0, clamp(reserved, maxUnits) × perUnit − clamp(emitted, perUnit − 1))`；
    //   perUnit ≤ 0、maxUnits < 0 或 maxUnits × perUnit 溢出时抛 "Invalid legacy fuel bounds"。
    #[test]
    fn legacy_credit_converts_reserved_units() {
        assert_eq!(legacy_credit(3, 15, 40, 10), Ok(105));
        // 预留数超过上限按上限，已发部分超过一个单位按 perUnit − 1
        assert_eq!(legacy_credit(50, 100, 40, 10), Ok(361));
        assert_eq!(legacy_credit(0, 15, 40, 10), Ok(0));
        assert_eq!(legacy_credit(-2, -5, 40, 10), Ok(0));
        let bad = Err(ConsumableGenerationError::InvalidLegacyFuelBounds);
        assert_eq!(legacy_credit(1, 0, 0, 10), bad);
        assert_eq!(legacy_credit(1, 0, 40, -1), bad);
        assert_eq!(legacy_credit(1, 0, 2, i64::MAX / 2 + 1), bad);
        assert_eq!(legacy_credit(1, 0, 2, i64::MAX / 2), Ok(2));
    }
}
