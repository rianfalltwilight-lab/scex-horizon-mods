//! 有上限的诊断环：把一个服务器 tick 里所有结算阶段的耗时加在一起，保留最近 256 个 tick。
//! Java: core/runtime/energy/engine/EnergyTimings.java
//!
//! 和 Java 的差别：`snapshot` 用栈上的数组排序，不分配（Java 每次 `Arrays.copyOf`）。

/// 保留的样本数。
// Java: core/runtime/energy/engine/EnergyTimings.java `new long[256]`
pub const SAMPLES: usize = 256;

/// Java: `EnergyTimings.Snapshot`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimingSnapshot {
    pub samples: usize,
    pub p50_nanos: i64,
    pub p95_nanos: i64,
    pub p99_nanos: i64,
    pub max_nanos: i64,
}

/// Java: `EnergyTimings`
#[derive(Clone, Debug)]
pub struct EnergyTimings {
    samples: [i64; SAMPLES],
    count: usize,
    cursor: usize,
    current_tick: i64,
    current_nanos: i64,
}

impl Default for EnergyTimings {
    fn default() -> Self {
        Self {
            samples: [0; SAMPLES],
            count: 0,
            cursor: 0,
            current_tick: i64::MIN,
            current_nanos: 0,
        }
    }
}

impl EnergyTimings {
    pub fn new() -> Self {
        Self::default()
    }

    /// 给第 `tick` 个 tick 加一段耗时。换 tick 时上一个 tick 的合计才进环。Java: `add(tick, nanos)`
    pub fn add(&mut self, tick: i64, nanos: i64) {
        if self.current_tick != tick {
            if self.current_tick != i64::MIN {
                self.samples[self.cursor] = self.current_nanos;
                self.cursor = (self.cursor + 1) % SAMPLES;
                self.count = (self.count + 1).min(SAMPLES);
            }
            self.current_tick = tick;
            self.current_nanos = 0;
        }
        self.current_nanos += nanos.max(0);
    }

    /// Java: `snapshot()`
    pub fn snapshot(&self) -> TimingSnapshot {
        if self.count == 0 {
            return TimingSnapshot::default();
        }
        let mut sorted = self.samples;
        let sorted = &mut sorted[..self.count];
        sorted.sort_unstable();
        // Java: `values[(int) Math.ceil(values.length * quantile) - 1]`
        let percentile =
            |quantile: f64| sorted[(sorted.len() as f64 * quantile).ceil() as usize - 1];
        TimingSnapshot {
            samples: self.count,
            p50_nanos: percentile(0.50),
            p95_nanos: percentile(0.95),
            p99_nanos: percentile(0.99),
            max_nanos: sorted[self.count - 1],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 没有直接调用这个类的 GameTest；按 Java 源码手算：
    //   一个 tick 里的多次 add 相加，负数按 0；当前 tick 还没结束，不算进样本；
    //   percentile = sorted[ceil(n × q) − 1]。100 个样本 1..=100：p50 = 50、p95 = 95、p99 = 99、max = 100。
    #[test]
    fn phases_of_one_tick_add_up_and_percentiles_follow_java() {
        let mut timings = EnergyTimings::new();
        assert_eq!(timings.snapshot(), TimingSnapshot::default());
        timings.add(0, 30);
        timings.add(0, -5);
        timings.add(0, 12);
        assert_eq!(timings.snapshot().samples, 0);
        timings.add(1, 7);
        assert_eq!(
            timings.snapshot(),
            TimingSnapshot {
                samples: 1,
                p50_nanos: 42,
                p95_nanos: 42,
                p99_nanos: 42,
                max_nanos: 42
            }
        );
        let mut timings = EnergyTimings::new();
        for tick in 1..=101 {
            timings.add(tick, tick);
        }
        assert_eq!(
            timings.snapshot(),
            TimingSnapshot {
                samples: 100,
                p50_nanos: 50,
                p95_nanos: 95,
                p99_nanos: 99,
                max_nanos: 100
            }
        );
        // 环只留最近 256 个 tick。
        for tick in 102..=1000 {
            timings.add(tick, tick);
        }
        let snapshot = timings.snapshot();
        assert_eq!((snapshot.samples, snapshot.max_nanos), (256, 999));
    }
}
