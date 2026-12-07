//! 标准加工机一个周期的长度、一个周期做几次操作、每 tick 耗多少电。
//! Java: core/runtime/upgrade/StandardProcessingTiming.java
//!
//! 超频升级把一次操作的时间乘以 0.7、功率乘以 1.6（每个）。一次操作短于 1 tick 以后，一个周期
//! 做多次操作（最多 64 次），周期长度是“操作时间 × 次数”四舍五入，至少 1 tick。
//! 没有升级时两个系数都是 1：周期就是基础时间，一个周期一次操作，功率就是基础功率。

use crate::core::platform::java_math;

use super::consts::{ENERGY_STORAGE_BONUS, MAX_OPERATIONS};

/// 一次操作的开销（升级之前）。Java: core/api/machine/ProcessCost.java
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcessCost {
    /// 一次操作的总能量，EU。Java: `energy()`
    energy: i64,
    /// 功率，EU/t。Java: `power()`
    power: i64,
}

impl ProcessCost {
    /// 固定时间和功率的操作。Java: `ProcessCost.fixed(ticks, power)` =
    /// `new ProcessCost(Math.max(1, ticks) * Math.max(1L, power), Math.max(1L, power))`
    #[inline]
    pub const fn fixed(ticks: i32, power: i64) -> Self {
        let ticks = if ticks < 1 { 1 } else { ticks as i64 };
        let power = if power < 1 { 1 } else { power };
        Self {
            // Java 的 long 乘法溢出时回绕；正常的机器参数离溢出很远。
            energy: ticks.wrapping_mul(power),
            power,
        }
    }

    /// 能量和功率都至少是 1，否则为 `None`（Java 的构造函数抛 `IllegalArgumentException`）。
    /// Java: `new ProcessCost(energy, power)`
    #[inline]
    pub const fn new(energy: i64, power: i64) -> Option<Self> {
        if energy < 1 || power < 1 {
            None
        } else {
            Some(Self { energy, power })
        }
    }

    /// 升级之前一次操作多少 tick：`ceil(energy / power)`，至少 1，最多 `Integer.MAX_VALUE`。
    /// Java: `ticks()`
    #[inline]
    pub const fn ticks(self) -> i32 {
        // Java: `long t = (energy + power - 1) / power;`（溢出时回绕）
        let ticks = self.energy.wrapping_add(self.power).wrapping_sub(1) / self.power;
        if ticks < 1 {
            1
        } else if ticks > i32::MAX as i64 {
            i32::MAX
        } else {
            ticks as i32
        }
    }

    /// Java: `energy()`
    #[inline]
    pub const fn energy(self) -> i64 {
        self.energy
    }

    /// Java: `power()`
    #[inline]
    pub const fn power(self) -> i64 {
        self.power
    }
}

/// Java: `record StandardProcessingTiming(int ticks, int operations, long energyPerTick)`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StandardProcessingTiming {
    /// 一个周期多少 tick。Java: `ticks()`
    pub ticks: i32,
    /// 一个周期结束时做几次操作。Java: `operations()`
    pub operations: i32,
    /// 工作时每 tick 耗电，EU。Java: `energyPerTick()`
    pub energy_per_tick: i64,
}

impl StandardProcessingTiming {
    /// 一次操作要 `duration` tick 时，一个周期做几次：1 到 64。
    /// Java: `operations(duration)` = `Math.max(1, Math.min(64, (int) Math.ceil(1.0 / duration)))`
    #[inline]
    pub fn operations(duration: f64) -> i32 {
        // Rust 的 `as i32` 和 Java 的 `(int)` 一样：NaN 得 0，越界饱和。
        ((1.0 / duration).ceil() as i32).clamp(1, MAX_OPERATIONS)
    }

    /// 一个周期的长度。Java: `cycleTicks(baseTicks, timeFactor)`
    #[inline]
    pub fn cycle_ticks(base_ticks: i32, time_factor: f64) -> i32 {
        let duration = f64::from(base_ticks.max(1)) * time_factor;
        // Java: `(int) Math.max(1L, Math.min(Integer.MAX_VALUE, Math.round(duration * operations(duration))))`
        java_math::round(duration * f64::from(Self::operations(duration)))
            .clamp(1, i64::from(i32::MAX)) as i32
    }

    /// Java: `calculate(baseTicks, baseEnergy, timeFactor, powerFactor)`
    pub fn calculate(
        base_ticks: i32,
        base_energy: i64,
        time_factor: f64,
        power_factor: f64,
    ) -> Self {
        let duration = f64::from(base_ticks.max(1)) * time_factor;
        Self {
            ticks: Self::cycle_ticks(base_ticks, time_factor),
            operations: Self::operations(duration),
            // Java: `Math.max(1L, Math.round(baseEnergy * powerFactor))`
            energy_per_tick: java_math::round(base_energy as f64 * power_factor).max(1),
        }
    }

    /// 没有升级的计时：两个系数都是 1。
    #[inline]
    pub fn without_upgrades(base_ticks: i32, base_energy: i64) -> Self {
        Self::calculate(base_ticks, base_energy, 1.0, 1.0)
    }

    /// 机器的缓冲：基础容量 + 储能升级 + 一个周期的耗电，在 `Long.MAX_VALUE` 饱和。
    /// Java: `bufferWithStorage(baseCapacity, storageUpgrades)`
    pub fn buffer_with_storage(&self, base_capacity: i64, storage_upgrades: i32) -> i64 {
        let upgrades = i64::from(storage_upgrades.max(0)) * ENERGY_STORAGE_BONUS;
        let storage = if base_capacity > i64::MAX - upgrades {
            i64::MAX
        } else {
            base_capacity.max(0) + upgrades
        };
        let ticks = i64::from(self.ticks);
        if self.energy_per_tick > (i64::MAX - storage) / ticks {
            return i64::MAX;
        }
        self.energy_per_tick * ticks + storage
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::runtime::upgrade::consts::{
        OVERCLOCKER_ENERGY_MULTIPLIER, OVERCLOCKER_SPEED_MULTIPLIER,
    };

    // Java: common/blockentity/producer/mio_icif_extrator_elc.java 的默认值：
    //   DEFAULT_WORK_TIME = 300，DEFAULT_ENERGY_PER_TICK = 2，DEFAULT_CAPACITY = 600
    //   （源码注释："2 EU/t × 300 ticks = 600 EU"）。
    const EXTRACTOR_TICKS: i32 = 300;
    const EXTRACTOR_POWER: i64 = 2;
    const EXTRACTOR_CAPACITY: i64 = 600;

    // Java: StandardProcessingTiming.calculate，两个系数为 1（MachineUpgradeStats 没有升级时）：
    //   duration = 300，operations = max(1, min(64, ceil(1/300))) = 1，ticks = round(300 × 1) = 300，
    //   power = max(1, round(2 × 1)) = 2。bufferWithStorage(600, 0) = 2 × 300 + 600 = 1200。
    #[test]
    fn no_upgrades_keep_the_base_cost() {
        let timing = StandardProcessingTiming::without_upgrades(EXTRACTOR_TICKS, EXTRACTOR_POWER);
        assert_eq!(
            timing,
            StandardProcessingTiming {
                ticks: 300,
                operations: 1,
                energy_per_tick: 2
            }
        );
        assert_eq!(timing.buffer_with_storage(EXTRACTOR_CAPACITY, 0), 1200);
        // 每个储能升级 +10000 EU。
        assert_eq!(timing.buffer_with_storage(EXTRACTOR_CAPACITY, 2), 21_200);
        assert_eq!(timing.buffer_with_storage(EXTRACTOR_CAPACITY, -3), 1200);
    }

    // Java: 一个超频升级：时间 × 0.7，功率 × 1.6（按公式手算）：
    //   duration = 300 × 0.7 = 210 → ticks 210，operations 1；power = round(2 × 1.6 = 3.2) = 3。
    #[test]
    fn one_overclocker() {
        let timing = StandardProcessingTiming::calculate(
            EXTRACTOR_TICKS,
            EXTRACTOR_POWER,
            OVERCLOCKER_SPEED_MULTIPLIER,
            OVERCLOCKER_ENERGY_MULTIPLIER,
        );
        assert_eq!(timing.ticks, 210);
        assert_eq!(timing.operations, 1);
        assert_eq!(timing.energy_per_tick, 3);
        assert_eq!(timing.buffer_with_storage(EXTRACTOR_CAPACITY, 0), 1230);
    }

    // Java: operations / cycleTicks（按公式手算，系数取能精确表示的值）：
    //   操作时间 0.5 tick → 2 次，周期 round(0.5 × 2) = 1 tick；
    //   0.25 tick → 4 次，周期 1 tick；
    //   1/128 tick → min(64, 128) = 64 次，周期 round(64 / 128 = 0.5) = 1 tick；
    //   1.5 tick → ceil(1 / 1.5) = 1 次，周期 round(1.5) = 2 tick。
    #[test]
    fn operations_shorter_than_a_tick_run_in_batches() {
        assert_eq!(StandardProcessingTiming::operations(0.5), 2);
        assert_eq!(StandardProcessingTiming::cycle_ticks(1, 0.5), 1);
        assert_eq!(StandardProcessingTiming::operations(0.25), 4);
        assert_eq!(StandardProcessingTiming::cycle_ticks(1, 0.25), 1);
        assert_eq!(StandardProcessingTiming::operations(1.0 / 128.0), 64);
        assert_eq!(StandardProcessingTiming::cycle_ticks(1, 1.0 / 128.0), 1);
        assert_eq!(StandardProcessingTiming::operations(1.5), 1);
        assert_eq!(StandardProcessingTiming::cycle_ticks(3, 0.5), 2);
        // 0、负数、NaN：Java 的 (int) 转换给出 Integer.MAX_VALUE / 负数 / 0，夹到 1..=64。
        assert_eq!(StandardProcessingTiming::operations(0.0), 64);
        assert_eq!(StandardProcessingTiming::operations(-1.0), 1);
        assert_eq!(StandardProcessingTiming::operations(f64::NAN), 1);
        // baseTicks 小于 1 按 1 算。
        assert_eq!(StandardProcessingTiming::cycle_ticks(0, 1.0), 1);
    }

    // Java: calculate 的功率下限和 bufferWithStorage 的饱和（按源码手算）。
    #[test]
    fn power_floor_and_buffer_saturation() {
        let free = StandardProcessingTiming::calculate(100, 0, 1.0, 1.0);
        assert_eq!(free.energy_per_tick, 1);
        let huge = StandardProcessingTiming {
            ticks: 100,
            operations: 1,
            energy_per_tick: i64::MAX / 50,
        };
        assert_eq!(huge.buffer_with_storage(0, 0), i64::MAX);
        let timing = StandardProcessingTiming::without_upgrades(10, 5);
        assert_eq!(timing.buffer_with_storage(i64::MAX, 1), i64::MAX);
        assert_eq!(timing.buffer_with_storage(-100, 0), 50);
    }

    // Java: ProcessCost.fixed(ticks, power) = (max(1, ticks) × max(1, power), max(1, power))
    #[test]
    fn fixed_cost() {
        let cost = ProcessCost::fixed(EXTRACTOR_TICKS, EXTRACTOR_POWER);
        assert_eq!((cost.energy(), cost.power()), (600, 2));
        let floor = ProcessCost::fixed(0, 0);
        assert_eq!((floor.energy(), floor.power()), (1, 1));
        // Java: ticks() = ceil(energy / power)，至少 1；构造函数拒绝小于 1 的值。
        assert_eq!(cost.ticks(), 300);
        assert_eq!(floor.ticks(), 1);
        // 提取机的配方开销（Java: mio_icif_extrator_elc.costOf 的注释：多数 100 t × 10 EU/t）。
        assert_eq!(ProcessCost::fixed(100, 10).ticks(), 100);
        assert_eq!(
            ProcessCost::new(1001, 10).map(ProcessCost::ticks),
            Some(101)
        );
        assert_eq!(ProcessCost::new(5, 10).map(ProcessCost::ticks), Some(1));
        assert_eq!(ProcessCost::new(0, 10), None);
        assert_eq!(ProcessCost::new(10, 0), None);
    }
}
