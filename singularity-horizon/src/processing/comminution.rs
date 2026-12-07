//! 粉碎的能量，按 Bond 定律。
//! Java: common/processing/Comminution.java
//!
//! 把一种材料从给料粒度磨到产品粒度的能量和它的功指数 Wi（kWh/t）成正比：
//! W = 10 Wi (1/√P80 − 1/√F80)。打粉机每种输入都是“矿块磨成粉”这同一步，所以一次操作的能量是
//! `EU_PER_WORK_INDEX × Wi × 个数 × 效率`；机器的功率固定，时间随之定：⌈能量 ÷ 功率⌉ tick。

use crate::core::platform::java_math;
use crate::core::runtime::upgrade::ProcessCost;
use crate::recipe::powder::PowderFields;

use super::consts::EU_PER_WORK_INDEX;

/// 以效率 `efficiency` 磨 `items` 个功指数为 `work_index` 的材料要多少 EU，至少 1。
/// Java: `Comminution.energy(workIndex, items, efficiency)` =
/// `Math.max(1L, Math.round(EU_PER_WORK_INDEX × workIndex × Math.max(1, items) × efficiency))`
pub fn energy(work_index: f64, items: i32, efficiency: f64) -> i64 {
    java_math::round(EU_PER_WORK_INDEX * work_index * f64::from(items.max(1)) * efficiency).max(1)
}

/// 打粉机对一份输入做一次操作的开销：配方自己定了时间的，按机器的功率跑那么多 tick；否则按材料
/// 的功指数（`work_index`，没有条目时是默认值）算能量。`recipe` 是这份输入的配方（没有是 `None`）。
/// `power` 是机器的功率（EU/t），`efficiency` 是机器的能量系数（开路 1，闭路更少）。
/// Java: `Comminution.maceratorCost(input, recipe, power, efficiency)`
pub fn macerator_cost(
    work_index: f64,
    recipe: Option<&PowderFields>,
    power: i64,
    efficiency: f64,
) -> ProcessCost {
    if let Some(ticks) = recipe.and_then(PowderFields::processing_time_override) {
        return ProcessCost::fixed(ticks, power);
    }
    let items = recipe.map_or(1, |recipe| recipe.count);
    let power = power.max(1);
    let energy = energy(work_index, items, efficiency);
    // 能量和功率都至少是 1，`new` 不会失败。
    ProcessCost::new(energy, power).unwrap_or(ProcessCost::fixed(1, power))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processing::consts::DEFAULT_WORK_INDEX;
    use crate::recipe::consts::{DEFAULT_ENERGY_PER_TICK, NO_PROCESSING_TIME};

    const ONE: PowderFields = PowderFields {
        count: 1,
        processing_time: NO_PROCESSING_TIME,
        energy_per_tick: DEFAULT_ENERGY_PER_TICK,
    };

    // Java: mio_icif_powder_elc.processCost 的注释（0.1.11.108）：固定 2 EU/t，每单位功指数 47.2 EU：
    //   铁矿 600 EU、300 tick（和以前一样）；玻璃 146 EU；沙砾 1191 EU。
    //   功指数来自 data/mio_icif/si_materials/comminution.json：c:ores/iron 12.7、minecraft:glass 3.1、
    //   c:gravels 25.2。时间是 ⌈能量 ÷ 2⌉（ProcessCost.ticks）。
    #[test]
    fn the_java_examples() {
        let iron = macerator_cost(12.7, Some(&ONE), 2, 1.0);
        assert_eq!((iron.energy(), iron.power(), iron.ticks()), (600, 2, 300));
        let glass = macerator_cost(3.1, Some(&ONE), 2, 1.0);
        assert_eq!((glass.energy(), glass.ticks()), (146, 73));
        let gravel = macerator_cost(25.2, Some(&ONE), 2, 1.0);
        assert_eq!((gravel.energy(), gravel.ticks()), (1191, 596));
    }

    // 没有材料条目的输入（例如骨头）用默认功指数 12.7：和铁矿一样 600 EU、300 tick。
    //   Java: SiMaterials.workIndexOrDefault → DEFAULT_WORK_INDEX。
    #[test]
    fn an_unknown_material_costs_the_old_fixed_step() {
        let bone = macerator_cost(DEFAULT_WORK_INDEX, Some(&ONE), 2, 1.0);
        assert_eq!((bone.energy(), bone.ticks()), (600, 300));
        // 没有配方（`recipe == null`）时按 1 个算。
        let none = macerator_cost(DEFAULT_WORK_INDEX, None, 2, 1.0);
        assert_eq!(none.energy(), 600);
    }

    // Java: `items = recipe.getIngredientCount()`：一次吃 8 根草的配方能量是 8 倍
    //   （round(47.244… × 12.7 × 8) = 4800 EU，2400 tick）；配方写了时间的按时间（120 tick × 2 EU/t）。
    #[test]
    fn the_count_scales_and_a_recipe_time_wins() {
        let eight = PowderFields { count: 8, ..ONE };
        let grass = macerator_cost(DEFAULT_WORK_INDEX, Some(&eight), 2, 1.0);
        assert_eq!((grass.energy(), grass.ticks()), (4800, 2400));
        let timed = PowderFields {
            processing_time: 120,
            ..eight
        };
        let fixed = macerator_cost(25.2, Some(&timed), 2, 1.0);
        assert_eq!((fixed.energy(), fixed.ticks()), (240, 120));
    }

    // Java: energy 至少 1；`Math.max(1, items)`：0 个按 1 个算。
    #[test]
    fn energy_is_at_least_one() {
        assert_eq!(energy(0.001, 1, 1.0), 1);
        assert_eq!(energy(12.7, 0, 1.0), 600);
        assert_eq!(energy(12.7, 1, 0.5), 300);
    }
}
