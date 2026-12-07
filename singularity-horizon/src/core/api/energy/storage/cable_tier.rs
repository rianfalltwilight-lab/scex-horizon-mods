//! 电压等级。Java: core/api/energy/storage/CableTier.java（含它实现的 `ICableTier`）
//!
//! Java 版是带注册表的类：14 个内置等级 + 不进注册表的 `UNLIMITED`。`addTier` 只在 `CableTier`
//! 自己的静态块里调用，没有别的调用方，所以这里用封闭的 `Copy` 枚举（1 字节）+ 一张常量表，
//! 读参数是一次按下标取值，不分配。
//!
//! 线损参数（`conduction_loss`）只在线损模型为 proportional 时扣除；lossless 时只用来挑路线。
//! 发行版默认是 proportional，见 `core/runtime/energy/engine/line_loss.rs`。

use std::fmt;

use crate::core::api::energy::consts::{EU_UNLIMITED, NO_SHOCK_ABSORPTION};

/// 电压等级。声明顺序就是额定电压从低到高，所以派生的 `Ord` 和 Java 的
/// `compareTo`（比较 `powerRating`）结果相同。相等是变体相等，对应 Java 的引用相等：
/// [`CableTier::Unlimited`] 和 [`CableTier::Max`] 名字相同但不相等。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum CableTier {
    /// LV，32 EU，锡。
    Lv,
    /// MV，128 EU，铁（方块 id `block_cable` / `block_cable_o`）。
    Mv,
    /// HV，512 EU，铜（方块 id `block_gold_cable`）。
    Hv,
    /// EV，2048 EU，金（方块 id `block_iron_cable`）。
    Ev,
    /// IV，8192 EU，玻璃纤维。从这一级起不电人。
    Iv,
    /// LuV，32768 EU。
    Luv,
    /// ZPMV，131072 EU。
    Zpmv,
    /// UV，524288 EU。
    Uv,
    /// UHV，2097152 EU。
    Uhv,
    /// UEV，8388608 EU。
    Uev,
    /// UIV，33554432 EU。
    Uiv,
    /// UXV，134217728 EU。
    Uxv,
    /// OpV，536870912 EU。
    Opv,
    /// MAX，2147483647 EU。
    Max,
    /// 超导合金线缆：没有电压和包上限，显示成 MAX。不在注册表里：
    /// [`CableTier::by_name`] 和 [`CableTier::all_tiers`] 都找不到它。
    Unlimited,
}

/// 一个等级的全部参数，字段和 Java `CableTier` 的 final 字段一一对应。
struct Spec {
    name: &'static str,
    short_english_name: &'static str,
    long_english_name: &'static str,
    power_rating: i64,
    tier_index: i32,
    builtin: bool,
    electric_damage: f32,
    conductor_breakdown_energy: i64,
    insulation_breakdown_energy: i64,
    insulation_energy_absorption: f64,
    conduction_loss: f64,
    insulated_insulation_energy_absorption: f64,
    insulated_conduction_loss: f64,
}

/// Java `CableTier` 构造函数：参数顺序相同，做相同的三处修正。
/// 表里填的是 Java 源码里的原始实参，方便逐行对照。
#[allow(clippy::too_many_arguments)]
const fn tier(
    name: &'static str,
    short_english_name: &'static str,
    long_english_name: &'static str,
    power_rating: i64,
    tier_index: i32,
    electric_damage: f32,
    conductor_breakdown_energy: i64,
    insulation_breakdown_energy: i64,
    insulation_energy_absorption: f64,
    conduction_loss: f64,
    insulated_insulation_energy_absorption: f64,
    insulated_conduction_loss: f64,
) -> Spec {
    // Java: `if (powerRating < 0) throw new IllegalArgumentException(...)`。表是常量，这里在编译期检查。
    assert!(power_rating >= 0, "Voltage rating must be non-negative");
    let no_shock = electric_damage <= 0.0;
    Spec {
        name,
        short_english_name,
        long_english_name,
        power_rating,
        tier_index,
        // Java: 12 个参数的构造函数恒为 true；UNLIMITED 用 13 个参数的构造函数，传的也是 true。
        builtin: true,
        electric_damage,
        conductor_breakdown_energy,
        // Java: `Math.max(insulationBreakdownEnergy, conductorBreakdownEnergy)`
        insulation_breakdown_energy: if insulation_breakdown_energy > conductor_breakdown_energy {
            insulation_breakdown_energy
        } else {
            conductor_breakdown_energy
        },
        // Java: `electricDamage <= 0 ? Integer.MAX_VALUE : insulationEnergyAbsorption`
        insulation_energy_absorption: if no_shock {
            NO_SHOCK_ABSORPTION
        } else {
            insulation_energy_absorption
        },
        conduction_loss,
        // Java: `electricDamage <= 0 ? Integer.MAX_VALUE : insulatedInsulationEnergyAbsorption`
        insulated_insulation_energy_absorption: if no_shock {
            NO_SHOCK_ABSORPTION
        } else {
            insulated_insulation_energy_absorption
        },
        insulated_conduction_loss,
    }
}

/// 下标是 `CableTier as usize`。
/// 每行的实参顺序：name, shortEnglishName, longEnglishName, powerRating, tierIndex, electricDamage,
/// conductorBreakdownEnergy, insulationBreakdownEnergy, insulationEnergyAbsorption（裸线）,
/// conductionLoss（裸线，EU/包/格）, insulatedInsulationEnergyAbsorption, insulatedConductionLoss。
#[rustfmt::skip]
static SPECS: [Spec; 15] = [
    // Java: core/api/energy/storage/CableTier.java LV
    tier("lv", "LV", "Low Voltage", 32, 0, 4.0, 33, 9001, 8.0, 0.2, 32.0, 0.2),
    // Java: core/api/energy/storage/CableTier.java MV
    tier("mv", "MV", "Medium Voltage", 128, 1, 8.0, 129, 9001, 32.0, 0.2, 128.0, 0.2),
    // Java: core/api/energy/storage/CableTier.java HV
    tier("hv", "HV", "High Voltage", 512, 2, 18.0, 513, 9001, 32.0, 0.4, 128.0, 0.4),
    // Java: core/api/energy/storage/CableTier.java EV
    tier("ev", "EV", "Extreme Voltage", 2048, 3, 40.0, 2049, 9001, 32.0, 0.8, 128.0, 0.8),
    // Java: core/api/energy/storage/CableTier.java IV
    tier("iv", "IV", "Insane Voltage", 8192, 4, 0.0, 8193, 9001, 2048.0, 0.025, 8192.0, 0.025),
    // Java: core/api/energy/storage/CableTier.java LuV
    tier("luv", "LuV", "Ludicrous Voltage", 32768, 5, 0.0, 32769, 9001, 8192.0, 0.0, 32768.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java ZPMV
    tier("zpmv", "ZPMV", "Zero Point Module Voltage", 131072, 6, 0.0, 131073, 9001, 32768.0, 0.0, 131072.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java UV
    tier("uv", "UV", "Ultimate Voltage", 524288, 7, 0.0, 524289, 9001, 131072.0, 0.0, 524288.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java UHV
    tier("uhv", "UHV", "Ultra High Voltage", 2097152, 8, 0.0, 2097153, 9001, 524288.0, 0.0, 2097152.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java UEV
    tier("uev", "UEV", "Ultra Excessive Voltage", 8388608, 9, 0.0, 8388609, 9001, 2097152.0, 0.0, 8388608.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java UIV
    tier("uiv", "UIV", "Ultra Immense Voltage", 33554432, 10, 0.0, 33554433, 9001, 8388608.0, 0.0, 33554432.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java UXV
    tier("uxv", "UXV", "Ultra Extreme Voltage", 134217728, 11, 0.0, 134217729, 9001, 33554432.0, 0.0, 134217728.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java OpV
    tier("opv", "OpV", "Overpowered Voltage", 536870912, 12, 0.0, 536870913, 9001, 134217728.0, 0.0, 536870912.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java MAX
    tier("max", "MAX", "Maximum Voltage", 2147483647, 13, 0.0, 2147483647, 9001, 536870912.0, 0.0, 2147483647.0, 0.0),
    // Java: core/api/energy/storage/CableTier.java UNLIMITED（Long.MAX_VALUE、Double.MAX_VALUE）
    tier("max", "MAX", "Maximum Voltage", EU_UNLIMITED, 13, 0.0, EU_UNLIMITED, EU_UNLIMITED, f64::MAX, 0.0, f64::MAX, 0.0),
];

impl CableTier {
    /// 注册表里的 14 个等级，按额定电压从低到高（Java `allTiers()` 的内容和顺序）。
    /// 不含 [`CableTier::Unlimited`]。
    pub const ALL: [CableTier; 14] = [
        Self::Lv,
        Self::Mv,
        Self::Hv,
        Self::Ev,
        Self::Iv,
        Self::Luv,
        Self::Zpmv,
        Self::Uv,
        Self::Uhv,
        Self::Uev,
        Self::Uiv,
        Self::Uxv,
        Self::Opv,
        Self::Max,
    ];

    #[inline]
    const fn spec(self) -> &'static Spec {
        &SPECS[self as usize]
    }

    /// Java: `CableTier.allTiers()`
    #[inline]
    pub const fn all_tiers() -> &'static [CableTier] {
        &Self::ALL
    }

    /// Java: `CableTier.getTier(String)`。区分大小写；找不到时 Java 抛 `NoSuchElementException`，
    /// 这里返回 `None`。`"max"` 得到 [`CableTier::Max`]，不是 `Unlimited`。
    /// 方块物品的方块实体数据用键 `cable_tier` 存这个名字。
    pub fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "lv" => Self::Lv,
            "mv" => Self::Mv,
            "hv" => Self::Hv,
            "ev" => Self::Ev,
            "iv" => Self::Iv,
            "luv" => Self::Luv,
            "zpmv" => Self::Zpmv,
            "uv" => Self::Uv,
            "uhv" => Self::Uhv,
            "uev" => Self::Uev,
            "uiv" => Self::Uiv,
            "uxv" => Self::Uxv,
            "opv" => Self::Opv,
            "max" => Self::Max,
            _ => return None,
        })
    }

    /// 内部名（`"lv"`、`"mv"`……）。Java: `name` / `getName()` / `toString()`
    #[inline]
    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    /// 短显示名（`"LV"`）。Java: `shortEnglishName` / `getDisplayName()`
    #[inline]
    pub const fn short_english_name(self) -> &'static str {
        self.spec().short_english_name
    }

    /// 长显示名（`"Low Voltage"`）。Java: `longEnglishName` / `getFullName()`
    #[inline]
    pub const fn long_english_name(self) -> &'static str {
        self.spec().long_english_name
    }

    /// 额定电压，也是单包上限（EU）。Java: `powerRating` / `getPowerRating()`
    #[inline]
    pub const fn power_rating(self) -> i64 {
        self.spec().power_rating
    }

    /// 等级下标：0 = LV …… 13 = MAX（`Unlimited` 也是 13）。Java: `tierIndex` / `getTier()`
    #[inline]
    pub const fn tier_index(self) -> i32 {
        self.spec().tier_index
    }

    /// 能量等级：LV = 1、MV = 2……Java: `getEnergyLevel()` = `tierIndex + 1`
    #[inline]
    pub const fn energy_level(self) -> i32 {
        self.spec().tier_index + 1
    }

    /// Java: `builtin`。15 个等级都是 `true`。
    #[inline]
    pub const fn is_builtin(self) -> bool {
        self.spec().builtin
    }

    /// 裸线的旧式触电伤害；0 表示不电人。Java: `electricDamage`
    #[inline]
    pub const fn electric_damage(self) -> f32 {
        self.spec().electric_damage
    }

    /// 导体击穿阈值（EU）。Java 注释：超过此值导体被毁；比较本身在引擎里，这里只存数值。
    /// Java: `conductorBreakdownEnergy`
    #[inline]
    pub const fn conductor_breakdown_energy(self) -> i64 {
        self.spec().conductor_breakdown_energy
    }

    /// 绝缘击穿阈值（EU），不小于导体击穿阈值。Java: `insulationBreakdownEnergy`
    #[inline]
    pub const fn insulation_breakdown_energy(self) -> i64 {
        self.spec().insulation_breakdown_energy
    }

    /// 裸线的绝缘吸收阈值（EU）。不电人的等级是 `Integer.MAX_VALUE`。
    /// Java: `insulationEnergyAbsorption`
    #[inline]
    pub const fn insulation_energy_absorption(self) -> f64 {
        self.spec().insulation_energy_absorption
    }

    /// 裸线的传导损耗（EU / 包 / 格）。Java: `conductionLoss`
    #[inline]
    pub const fn conduction_loss(self) -> f64 {
        self.spec().conduction_loss
    }

    /// 绝缘线的绝缘吸收阈值（EU）。不电人的等级是 `Integer.MAX_VALUE`。
    /// Java: `insulatedInsulationEnergyAbsorption`
    #[inline]
    pub const fn insulated_insulation_energy_absorption(self) -> f64 {
        self.spec().insulated_insulation_energy_absorption
    }

    /// 绝缘线的传导损耗（EU / 包 / 格）。Java: `insulatedConductionLoss`
    #[inline]
    pub const fn insulated_conduction_loss(self) -> f64 {
        self.spec().insulated_conduction_loss
    }
}

/// Java: `toString()` 返回 `name`。
impl fmt::Display for CableTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests;
