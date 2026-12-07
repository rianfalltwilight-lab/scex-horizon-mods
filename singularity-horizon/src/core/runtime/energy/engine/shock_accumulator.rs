//! 一次结算里的触电暴露量：同一条（源、接收方）路径上取最大值，不同路径之间相加。
//! Java: core/runtime/energy/engine/ShockAccumulator.java
//!
//! Java 版是 `Map<P, IdentityHashMap<E, Integer>>`，每次 `apply` 再新建一张合计表。这里把两层表压成
//! 一张以（路径，实体）为键的表，合计表留着重复使用，热身之后 `add` / `apply` 不分配内存。
//! Java 按对象身份区分实体；这里的 `E` 是调用方给的实体句柄（要能比较和哈希）。
//! 回调的先后顺序在 Java 里没有定义（`IdentityHashMap` 的遍历顺序），这里同样不保证。

use super::consts::SHOCK_ENERGY_PER_DAMAGE;
use super::hash::FastMap;

/// Java: `ShockAccumulator<P, E>`
#[derive(Clone, Debug)]
pub struct ShockAccumulator<P, E> {
    paths: FastMap<(P, E), i32>,
    totals: FastMap<E, i64>,
}

impl<P, E> Default for ShockAccumulator<P, E> {
    fn default() -> Self {
        Self {
            paths: FastMap::default(),
            totals: FastMap::default(),
        }
    }
}

impl<P, E> ShockAccumulator<P, E>
where
    P: Copy + Eq + std::hash::Hash,
    E: Copy + Eq + std::hash::Hash,
{
    pub fn new() -> Self {
        Self::default()
    }

    /// 记一次暴露。先截成整数（IC2 在累加和取整伤害之前截断），不到 1 的不记。
    /// Java: `add(path, entity, exposure)`
    pub fn add(&mut self, path: P, entity: E, exposure: f64) {
        // Java: `(int) Math.max(0, exposure)`。NaN 得 0，超出 int 的饱和；`as i32` 相同。
        let value = exposure.max(0.0) as i32;
        if value > 0 {
            let slot = self.paths.entry((path, entity)).or_insert(0);
            if value > *slot {
                *slot = value;
            }
        }
    }

    /// 把每个实体在各条路径上的最大值加起来，按每 64 EU 1 点（向上取整）交给 `consumer`，然后清空。
    /// Java: `apply(consumer)`
    pub fn apply(&mut self, mut consumer: impl FnMut(E, i32)) {
        self.totals.clear();
        for (&(_, entity), &energy) in &self.paths {
            *self.totals.entry(entity).or_insert(0) += energy as i64;
        }
        self.paths.clear();
        for (&entity, &energy) in &self.totals {
            let damage = (energy + SHOCK_ENERGY_PER_DAMAGE - 1) / SHOCK_ENERGY_PER_DAMAGE;
            consumer(entity, damage.min(i32::MAX as i64) as i32);
        }
        self.totals.clear();
    }

    /// Java: `clear()`
    pub fn clear(&mut self) {
        self.paths.clear();
    }

    /// 还没有结算的（路径，实体）个数。
    pub fn pending(&self) -> usize {
        self.paths.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java GameTest: CableAlignmentGameTests.shockUsesPathMaximaAndSumsDistinctPaths
    //   "first" 路径上对牛的暴露 24、24、96.9、96，"second" 路径上 33，另一个实体 0.99：
    //   floor(96.9) + 33 = 129，ceil(129 / 64) = 3；只回调一次（“Fraction below 1 EU produced shock damage”）；
    //   再 apply 一次不回调（“Old exposure replayed next settlement”）。
    #[test]
    fn shock_uses_path_maxima_and_sums_distinct_paths() {
        let mut accumulator: ShockAccumulator<&str, u32> = ShockAccumulator::new();
        let (cow, other) = (1u32, 2u32);
        accumulator.add("first", cow, 24.0);
        accumulator.add("first", cow, 24.0);
        accumulator.add("first", cow, 96.9);
        accumulator.add("first", cow, 96.0);
        accumulator.add("second", cow, 33.0);
        accumulator.add("first", other, 0.99);
        let mut calls = Vec::new();
        accumulator.apply(|entity, damage| calls.push((entity, damage)));
        assert_eq!(calls, [(cow, 3)]);
        accumulator.apply(|_, _| panic!("Old exposure replayed next settlement"));
    }

    // Java: ShockAccumulator.apply `(int) Math.min(Integer.MAX_VALUE, (energy + 63) / 64)`：
    //   1 EU → 1 点，64 → 1，65 → 2；add 的 `(int) Math.max(0, exposure)`：负数和 NaN 不记，
    //   超出 int 的暴露量饱和到 Integer.MAX_VALUE（→ (2147483647 + 63) / 64 = 33554432 点）。
    #[test]
    fn damage_is_one_point_per_sixty_four_eu_rounded_up() {
        let mut accumulator: ShockAccumulator<u8, u8> = ShockAccumulator::new();
        accumulator.add(0, 1, 1.0);
        accumulator.add(0, 2, 64.0);
        accumulator.add(0, 3, 65.0);
        accumulator.add(0, 4, -5.0);
        accumulator.add(0, 5, f64::NAN);
        accumulator.add(0, 6, 1e300);
        assert_eq!(accumulator.pending(), 4);
        let mut calls = Vec::new();
        accumulator.apply(|entity, damage| calls.push((entity, damage)));
        calls.sort_unstable();
        assert_eq!(calls, [(1, 1), (2, 1), (3, 2), (6, 33_554_432)]);
    }

    // Java: ShockAccumulator.clear 丢掉还没结算的暴露量。
    #[test]
    fn clear_drops_pending_exposure() {
        let mut accumulator: ShockAccumulator<u8, u8> = ShockAccumulator::new();
        accumulator.add(0, 1, 500.0);
        accumulator.clear();
        accumulator.apply(|_, _| panic!("cleared exposure was applied"));
    }
}
