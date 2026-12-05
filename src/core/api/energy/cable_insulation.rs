//! 金属线缆的绝缘层数和每层的吸收值。Java: core/api/energy/CableInsulation.java
//!
//! IC2 的规则：锡 / 铁（LV、MV）最多 1 层，铜（HV）2 层，金（EV）3 层；别的等级没有“层”，
//! 用它们自己登记的两个吸收值。

use crate::core::api::energy::storage::cable_tier::CableTier;

/// Java 抛 `IllegalArgumentException("Insulation layers")` 的情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsulationLayersError;

impl std::fmt::Display for InsulationLayersError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Insulation layers")
    }
}

impl std::error::Error for InsulationLayersError {}

/// 这个等级的线缆最多包几层绝缘；0 表示它没有“层”。Java: `CableInsulation.maximumLayers(tier)`
#[inline]
pub const fn maximum_layers(tier: CableTier) -> u8 {
    match tier {
        CableTier::Lv | CableTier::Mv => 1,
        CableTier::Hv => 2,
        CableTier::Ev => 3,
        _ => 0,
    }
}

/// 包了 `layers` 层绝缘的线缆的吸收值（EU / 包）：包不超过它就不电人。
/// Java: `CableInsulation.absorption(tier, layers)`
pub fn absorption(tier: CableTier, layers: u8) -> Result<f64, InsulationLayersError> {
    let maximum = maximum_layers(tier);
    // Java: `layers < 0 || layers > Math.max(1, maximumLayers(tier))`
    if layers > maximum.max(1) {
        return Err(InsulationLayersError);
    }
    if maximum == 0 {
        return Ok(if layers > 0 {
            tier.insulated_insulation_energy_absorption()
        } else {
            tier.insulation_energy_absorption()
        });
    }
    // Java: `(tier == CableTier.LV ? 8L : 32L) << (2 * layers)`
    let base: i64 = if matches!(tier, CableTier::Lv) { 8 } else { 32 };
    Ok((base << (2 * u32::from(layers))) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java GameTest: CableAlignmentGameTests.materialLayersSurviveReloadAndStripOneAtATime
    //   ids = {tin, tin_1, cable_o, cable, gold, gold_1, gold_2, iron, iron_1, iron_2, iron_3, glass}
    //   absorption = {8, 32, 32, 128, 32, 128, 512, 32, 128, 512, 2048, Integer.MAX_VALUE}
    //   （方块的等级和层数：mio_icif_block_wire 的构造参数；锡 LV、block_cable* MV、gold HV、iron EV、
    //   玻璃纤维 IV 0 层。）
    #[test]
    fn absorption_matches_the_cable_alignment_gametest() {
        let cases: [(CableTier, u8, f64); 12] = [
            (CableTier::Lv, 0, 8.0),
            (CableTier::Lv, 1, 32.0),
            (CableTier::Mv, 0, 32.0),
            (CableTier::Mv, 1, 128.0),
            (CableTier::Hv, 0, 32.0),
            (CableTier::Hv, 1, 128.0),
            (CableTier::Hv, 2, 512.0),
            (CableTier::Ev, 0, 32.0),
            (CableTier::Ev, 1, 128.0),
            (CableTier::Ev, 2, 512.0),
            (CableTier::Ev, 3, 2048.0),
            (CableTier::Iv, 0, f64::from(i32::MAX)),
        ];
        for (tier, layers, expected) in cases {
            assert_eq!(absorption(tier, layers), Ok(expected), "{tier:?} {layers}");
        }
    }

    // Java: CableInsulation.maximumLayers（LV / MV 1，HV 2，EV 3，其余 0）和 absorption 开头的检查
    //   `layers > Math.max(1, maximumLayers(tier))` → IllegalArgumentException("Insulation layers")。
    #[test]
    fn layers_are_bounded_per_tier() {
        assert_eq!(maximum_layers(CableTier::Lv), 1);
        assert_eq!(maximum_layers(CableTier::Mv), 1);
        assert_eq!(maximum_layers(CableTier::Hv), 2);
        assert_eq!(maximum_layers(CableTier::Ev), 3);
        assert_eq!(maximum_layers(CableTier::Iv), 0);
        assert_eq!(maximum_layers(CableTier::Unlimited), 0);
        assert_eq!(absorption(CableTier::Lv, 2), Err(InsulationLayersError));
        assert_eq!(absorption(CableTier::Ev, 4), Err(InsulationLayersError));
        // 没有“层”的等级也接受 1 层（特殊导线是 IV、1 层）。
        assert!(absorption(CableTier::Iv, 1).is_ok());
        assert_eq!(absorption(CableTier::Iv, 2), Err(InsulationLayersError));
        assert_eq!(InsulationLayersError.to_string(), "Insulation layers");
    }
}
