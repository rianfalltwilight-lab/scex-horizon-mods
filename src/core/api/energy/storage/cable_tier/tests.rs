//! 从 `cable_tier.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use super::*;

/// 注册的 14 个等级 + Unlimited，按声明顺序。
const EVERY: [CableTier; 15] = [
    CableTier::Lv,
    CableTier::Mv,
    CableTier::Hv,
    CableTier::Ev,
    CableTier::Iv,
    CableTier::Luv,
    CableTier::Zpmv,
    CableTier::Uv,
    CableTier::Uhv,
    CableTier::Uev,
    CableTier::Uiv,
    CableTier::Uxv,
    CableTier::Opv,
    CableTier::Max,
    CableTier::Unlimited,
];

// 性能要求：值类型 1 字节、Copy。
#[test]
fn is_a_one_byte_copy_value() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<CableTier>();
    assert_eq!(std::mem::size_of::<CableTier>(), 1);
    assert_eq!(std::mem::size_of::<Option<CableTier>>(), 1);
}

// Java: CableTier.java 各实例的 powerRating（类注释的表：LV = 32 …… MAX = 2147483647）。
// Java GameTest: Round11583GameTests.receiverPacketsFollowTheAttachedCable
//   没接线 32（LV）、EV 线 2048、IV 线 8192、LUV = 32768。
// Java GameTest: Round1138GameTests.energyConverterIsEv（EV 的 getPowerRating() == 2048）。
#[test]
fn power_ratings_match_java() {
    let expected: [i64; 14] = [
        32,
        128,
        512,
        2_048,
        8_192,
        32_768,
        131_072,
        524_288,
        2_097_152,
        8_388_608,
        33_554_432,
        134_217_728,
        536_870_912,
        2_147_483_647,
    ];
    for (tier, rating) in CableTier::ALL.into_iter().zip(expected) {
        assert_eq!(tier.power_rating(), rating, "{tier:?}");
    }
}

// Java GameTest: Round32GameTests.superconductingCableHasNoCeiling
//   `tier.getConductorBreakdownEnergy() == Long.MAX_VALUE && tier.getPowerRating() == Long.MAX_VALUE`
#[test]
fn unlimited_has_no_ceiling() {
    let tier = CableTier::Unlimited;
    assert_eq!(tier.power_rating(), i64::MAX);
    assert_eq!(tier.conductor_breakdown_energy(), i64::MAX);
    // Java: CableTier.UNLIMITED 的 insulationBreakdownEnergy 实参也是 Long.MAX_VALUE。
    assert_eq!(tier.insulation_breakdown_energy(), i64::MAX);
    assert_eq!(tier.conduction_loss(), 0.0);
    assert_eq!(tier.insulated_conduction_loss(), 0.0);
}

// Java: CableTier.UNLIMITED 的 javadoc：“Shows as MAX but is not registered as a tier of its own,
// so tier lookups and indices are unchanged”；名字、显示名、tierIndex 的实参和 MAX 相同。
#[test]
fn unlimited_shows_as_max_but_is_not_max() {
    let (unlimited, max) = (CableTier::Unlimited, CableTier::Max);
    assert_eq!(unlimited.name(), "max");
    assert_eq!(unlimited.short_english_name(), "MAX");
    assert_eq!(unlimited.long_english_name(), "Maximum Voltage");
    assert_eq!(unlimited.tier_index(), 13);
    assert_eq!(max.tier_index(), 13);
    assert_ne!(unlimited, max);
    assert_eq!(CableTier::by_name("max"), Some(max));
    assert!(!CableTier::all_tiers().contains(&unlimited));
}

// Java: CableTier.java 各实例的 name / shortEnglishName / longEnglishName / tierIndex 实参。
#[test]
fn names_and_indices_match_java() {
    let expected: [(&str, &str, &str, i32); 14] = [
        ("lv", "LV", "Low Voltage", 0),
        ("mv", "MV", "Medium Voltage", 1),
        ("hv", "HV", "High Voltage", 2),
        ("ev", "EV", "Extreme Voltage", 3),
        ("iv", "IV", "Insane Voltage", 4),
        ("luv", "LuV", "Ludicrous Voltage", 5),
        ("zpmv", "ZPMV", "Zero Point Module Voltage", 6),
        ("uv", "UV", "Ultimate Voltage", 7),
        ("uhv", "UHV", "Ultra High Voltage", 8),
        ("uev", "UEV", "Ultra Excessive Voltage", 9),
        ("uiv", "UIV", "Ultra Immense Voltage", 10),
        ("uxv", "UXV", "Ultra Extreme Voltage", 11),
        ("opv", "OpV", "Overpowered Voltage", 12),
        ("max", "MAX", "Maximum Voltage", 13),
    ];
    for (tier, (name, short, long, index)) in CableTier::ALL.into_iter().zip(expected) {
        assert_eq!(tier.name(), name);
        assert_eq!(tier.short_english_name(), short);
        assert_eq!(tier.long_english_name(), long);
        assert_eq!(tier.tier_index(), index);
        // Java: toString() 返回 name。
        assert_eq!(tier.to_string(), name);
    }
}

// Java: CableTier.getEnergyLevel() 的 javadoc：“LV = 1, MV = 2, HV = 3, and so on”。
#[test]
fn energy_level_is_index_plus_one() {
    assert_eq!(CableTier::Lv.energy_level(), 1);
    assert_eq!(CableTier::Mv.energy_level(), 2);
    assert_eq!(CableTier::Hv.energy_level(), 3);
    assert_eq!(CableTier::Max.energy_level(), 14);
    assert_eq!(CableTier::Unlimited.energy_level(), 14);
}

// Java: CableTier.java 静态块注册 14 个等级，allTiers() 按 powerRating 排序。
// Java GameTest: EnergyValuesDumpGameTests.dumpEnergyValues（“tiers do not go up at …”）。
#[test]
fn all_tiers_is_the_sorted_registry() {
    let tiers = CableTier::all_tiers();
    assert_eq!(tiers.len(), 14);
    assert_eq!(tiers.first(), Some(&CableTier::Lv));
    assert_eq!(tiers.last(), Some(&CableTier::Max));
    for pair in tiers.windows(2) {
        assert!(pair[0].power_rating() < pair[1].power_rating());
    }
}

// Java: CableTier.compareTo 是 `Long.compare(powerRating, other.powerRating)`。
// 派生的 Ord 按声明顺序比较，必须和按 powerRating 比较一致（含 Unlimited > Max）。
#[test]
fn ordering_matches_power_rating() {
    for a in EVERY {
        for b in EVERY {
            assert_eq!(
                a.cmp(&b),
                a.power_rating().cmp(&b.power_rating()),
                "{a:?} vs {b:?}"
            );
        }
    }
    assert!(CableTier::Unlimited > CableTier::Max);
}

// Java: CableTier.getTier(String)：HashMap 精确查找，找不到抛 NoSuchElementException。
#[test]
fn by_name_finds_only_registered_names() {
    for tier in CableTier::ALL {
        assert_eq!(CableTier::by_name(tier.name()), Some(tier));
    }
    assert_eq!(CableTier::by_name("LV"), None);
    assert_eq!(CableTier::by_name(" lv"), None);
    assert_eq!(CableTier::by_name(""), None);
    assert_eq!(CableTier::by_name("unlimited"), None);
}

// Java: CableTier.java 各实例的 electricDamage 实参；IV 起为 0（“No shock damage”）。
#[test]
fn electric_damage_matches_java() {
    assert_eq!(CableTier::Lv.electric_damage(), 4.0);
    assert_eq!(CableTier::Mv.electric_damage(), 8.0);
    assert_eq!(CableTier::Hv.electric_damage(), 18.0);
    assert_eq!(CableTier::Ev.electric_damage(), 40.0);
    for tier in &EVERY[4..] {
        assert_eq!(tier.electric_damage(), 0.0, "{tier:?}");
    }
}

// Java: CableTier.java 各实例的 conductorBreakdownEnergy 实参：powerRating + 1，
// 只有 MAX 是 2147483647（不加 1），UNLIMITED 是 Long.MAX_VALUE。
#[test]
fn conductor_breakdown_matches_java() {
    let expected: [i64; 15] = [
        33,
        129,
        513,
        2_049,
        8_193,
        32_769,
        131_073,
        524_289,
        2_097_153,
        8_388_609,
        33_554_433,
        134_217_729,
        536_870_913,
        2_147_483_647,
        i64::MAX,
    ];
    for (tier, energy) in EVERY.into_iter().zip(expected) {
        assert_eq!(tier.conductor_breakdown_energy(), energy, "{tier:?}");
    }
}

// Java: CableTier 构造函数 `Math.max(insulationBreakdownEnergy, conductorBreakdownEnergy)`，
// 内置等级的实参都是 9001：LV–IV 的导体阈值（最大 8193）小于它，保持 9001；
// LuV 起导体阈值更大，取导体阈值。按 Java 的式子手算。
#[test]
fn insulation_breakdown_is_never_below_conductor_breakdown() {
    let expected: [i64; 15] = [
        9_001,
        9_001,
        9_001,
        9_001,
        9_001,
        32_769,
        131_073,
        524_289,
        2_097_153,
        8_388_609,
        33_554_433,
        134_217_729,
        536_870_913,
        2_147_483_647,
        i64::MAX,
    ];
    for (tier, energy) in EVERY.into_iter().zip(expected) {
        assert_eq!(tier.insulation_breakdown_energy(), energy, "{tier:?}");
        assert!(tier.insulation_breakdown_energy() >= tier.conductor_breakdown_energy());
    }
}

// Java: CableTier.java 的实参：裸线 LV 8、MV/HV/EV 32；绝缘线 LV 32、MV/HV/EV 128。
// Java: 构造函数 `electricDamage <= 0 ? Integer.MAX_VALUE : …`，所以 IV 起（含 UNLIMITED，
//   它的实参是 Double.MAX_VALUE）两个值都是 Integer.MAX_VALUE，表里写的 2048.0 等实参不生效。
// Java GameTest: CableAlignmentGameTests.materialLayersSurviveReloadAndStripOneAtATime
//   玻璃纤维线（IV）的 getInsulationEnergyAbsorption() == Integer.MAX_VALUE，这一项直接读本字段。
//   同一测试里金属线的 8 / 32 / 128 / 512 / 2048 走的是 CableInsulation.absorption（还没移植），
//   不读本字段；裸线的 8、32 和这里的值相同。
#[test]
fn insulation_absorption_matches_java() {
    let int_max = 2_147_483_647.0_f64;
    let bare = [8.0, 32.0, 32.0, 32.0];
    let insulated = [32.0, 128.0, 128.0, 128.0];
    for (i, tier) in EVERY.into_iter().enumerate() {
        let (want_bare, want_insulated) = if i < 4 {
            (bare[i], insulated[i])
        } else {
            (int_max, int_max)
        };
        assert_eq!(tier.insulation_energy_absorption(), want_bare, "{tier:?}");
        assert_eq!(
            tier.insulated_insulation_energy_absorption(),
            want_insulated,
            "{tier:?}"
        );
    }
}

// Java: CableTier.java 的 conductionLoss / insulatedConductionLoss 实参
//   （注释：“Insulation does not change the measured loss of the corresponding metal”）。
// Java GameTest: Round11531GameTests.tieBreakPrefersLessPhysicalLoss 的注释：
//   锡线 0.2 EU/格，玻璃纤维 0.025 EU/格。
#[test]
fn conduction_loss_matches_java() {
    let expected: [f64; 15] = [
        0.2, 0.2, 0.4, 0.8, 0.025, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    ];
    for (tier, loss) in EVERY.into_iter().zip(expected) {
        assert_eq!(tier.conduction_loss(), loss, "{tier:?}");
        assert_eq!(tier.insulated_conduction_loss(), loss, "{tier:?}");
    }
}

// Java GameTest: Round111279GameTests.proportionalLossIsPaidByTheSource
//   “12 tin cables: 12 x 0.2 / 32 = 7.5 % loss”（绝缘锡线 block_tin_cable_1）。
// Java GameTest: Round111281GameTests.pooledSourcesEachPayTheirOwnLoss
//   每格锡线的损耗比例 0.00625（= 0.2 / 32）。
// 这里只核对两个测试用到的等级参数；损耗公式本身在引擎里（阶段 2.2）。
#[test]
fn tin_loss_fraction_matches_the_line_loss_gametests() {
    let tin = CableTier::Lv;
    let per_block = tin.insulated_conduction_loss() / tin.power_rating() as f64;
    assert!((per_block - 0.00625).abs() < 1e-12);
    assert!((12.0 * per_block - 0.075).abs() < 1e-12);
}

// Java: 15 个实例的 builtin 都是 true。
#[test]
fn every_tier_is_builtin() {
    for tier in EVERY {
        assert!(tier.is_builtin(), "{tier:?}");
    }
}
