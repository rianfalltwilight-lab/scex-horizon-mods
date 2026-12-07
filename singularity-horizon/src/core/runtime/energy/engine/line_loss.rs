//! 线损模型和它的默认值。
//! Java: core/runtime/energy/engine/FairShareDistributor.java（嵌套枚举 `LineLoss`）、
//!       core/runtime/energy/engine/IndependentEnergyMode.java（`lineLoss()` 的解析）。
//!
//! 这里有值类型、字符串解析和损耗公式。取值的优先级（启动属性 `scex.independent.lineLoss` →
//! COMMON 配置 → `core.ini` → 默认值）在 `energy_mode.rs` 的 `resolve_line_loss`。
//!
//! 损耗公式（Java: `FairShareDistributor` 类注释“Line loss”）：
//! - 一格导体的损耗是 `ceil(每格损耗 EU × 1000)` milli-EU（`IndependentSiEnergy.conductorLoss`）；
//!   一条路径的损耗是路径上所有导体（含两端）的损耗之和。
//! - proportional：`损耗 = 输送量 × 路径损耗(milli) / (1000 × 包大小)`，由源多付；电压越高比例越低。
//!   比例达到或超过 1 的路径送不了电。
//! - lossless：损耗为 0，路径损耗只用来在等价路径之间挑选。
//!
//! 默认值是 **proportional**（0.1.11.279 起）。Java 源码里有两处过时的注释说默认是 lossless
//! （`CableTier.java` 第 77–78 行、`IndependentEnergyMode` 类注释第 15 行），以代码为准：
//! - `Singularity_Iteration_Config.java`：`.define("lineLossModel", "proportional", …)`
//! - `IndependentEnergyMode.java`：`CoreConfig.getString("energynet", "lineLossModel", "proportional")`
//! - `assets/mio_icif/config/core.ini`：`lineLossModel = proportional`
//!
//! Java 的 GameTest 不在默认值下跑：`build.gradle` 给每个 GameTest 运行加
//! `-Dscex.independent.lineLoss=lossless`，需要线损的批次（Round111279、Round111281）自己改成
//! proportional。所以 GameTest 里的输送量数字，除非该批次另外设置，都是 lossless 下的数字。

use super::consts::MILLI_PER_EU;

/// 新配置文件里 `EnergyNet.lineLossModel` 的默认值。
// Java: common/Singularity_Iteration_Config.java ENERGY_NET_LINE_LOSS 的默认值
// Java: core/runtime/energy/engine/IndependentEnergyMode.java switches() 里 core.ini 的后备值
pub const DEFAULT_LINE_LOSS_MODEL: &str = "proportional";

/// 线损模型。Java: `FairShareDistributor.LineLoss`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LineLoss {
    /// 没有线损；导线的损耗值只用来在路线之间挑选。
    Lossless,
    /// 损耗 = 能量 × 导线损耗 / 包电压，由电源多付。
    Proportional,
}

impl LineLoss {
    /// 配置值 → 模型。Java: `IndependentEnergyMode.lineLoss()`：
    /// `"proportional".equals(value.trim().toLowerCase(Locale.ROOT)) ? PROPORTIONAL : LOSSLESS`。
    /// 注意不认识的值得到 `Lossless`，不是默认值。
    #[inline]
    pub fn from_config_value(value: &str) -> Self {
        // Java 的 String.trim() 去掉两端所有 <= U+0020 的字符。
        // “proportional” 里没有任何字母能由非 ASCII 字符小写得到，所以只比 ASCII 大小写就和
        // toLowerCase(Locale.ROOT) 等价，且不分配。
        let trimmed = value.trim_matches(|c: char| c <= ' ');
        if trimmed.eq_ignore_ascii_case("proportional") {
            Self::Proportional
        } else {
            Self::Lossless
        }
    }

    /// 配置文件里的写法。Java: `Singularity_Iteration_Config.java` ENERGY_NET_LINE_LOSS 的校验器
    /// 只接受这两个字符串。
    #[inline]
    pub const fn config_value(self) -> &'static str {
        match self {
            Self::Lossless => "lossless",
            Self::Proportional => "proportional",
        }
    }

    /// 选路和计费用的“有效损耗”：lossless 时恒为 0。
    /// Java: `FairShareDistributor.allocate` 的 `long effective = loss == LineLoss.LOSSLESS ? 0 : milli;`
    #[inline]
    pub const fn effective_milli(self, loss_milli: i64) -> i64 {
        match self {
            Self::Lossless => 0,
            Self::Proportional => loss_milli,
        }
    }

    /// 这条路径的损耗吃掉整个包，送不了电。`1000 × packet` 溢出时为 `None`
    /// （Java 的 `Math.multiplyExact` 抛 `ArithmeticException`）。
    /// Java: `FairShareDistributor.allocate` 的 `loss == LineLoss.PROPORTIONAL && milli >= den`
    #[inline]
    pub const fn cuts_packet(self, loss_milli: i64, packet: i64) -> Option<bool> {
        let Some(den) = MILLI_PER_EU.checked_mul(packet) else {
            return None;
        };
        Some(matches!(self, Self::Proportional) && loss_milli >= den)
    }

    /// 损耗占输送量的比例：`有效损耗 / (1000.0 × packet)`。
    /// Java: `FairShareDistributor.allocate` 的 `fraction[i][at++] = linkLoss[i][r] / den`
    #[inline]
    pub fn fraction(self, loss_milli: i64, packet: i64) -> f64 {
        self.effective_milli(loss_milli) as f64 / (MILLI_PER_EU as f64 * packet as f64)
    }
}

/// 一格导体的损耗，从 EU 换成 milli-EU，向上取整（很小的非零损耗不会变成 0）。
/// 非有限、为负或换算后放不进 `long` 时 Java 抛 `IllegalStateException`，这里返回 `None`。
/// Java: core/runtime/energy/IndependentSiEnergy.java conductorLoss
#[inline]
pub fn conductor_loss_milli(loss_per_block: f64) -> Option<i64> {
    if !loss_per_block.is_finite()
        || loss_per_block < 0.0
        || loss_per_block > i64::MAX as f64 / MILLI_PER_EU as f64
    {
        return None;
    }
    Some((loss_per_block * MILLI_PER_EU as f64).ceil() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java GameTest: Round111279GameTests.aNewConfigDefaultsToProportionalLoss
    //   `"proportional".equals(ENERGY_NET_LINE_LOSS.getDefault())`
    // Java: IndependentEnergyMode.java `CoreConfig.getString("energynet", "lineLossModel", "proportional")`
    // Java: assets/mio_icif/config/core.ini `lineLossModel = proportional`
    #[test]
    fn the_shipping_default_is_proportional() {
        assert_eq!(DEFAULT_LINE_LOSS_MODEL, "proportional");
        assert_eq!(
            LineLoss::from_config_value(DEFAULT_LINE_LOSS_MODEL),
            LineLoss::Proportional
        );
    }

    // Java: IndependentEnergyMode.lineLoss()；build.gradle 给 GameTest 设的值是 "lossless"。
    #[test]
    fn known_values_parse() {
        assert_eq!(
            LineLoss::from_config_value("proportional"),
            LineLoss::Proportional
        );
        assert_eq!(LineLoss::from_config_value("lossless"), LineLoss::Lossless);
    }

    // Java: IndependentEnergyMode.lineLoss() 的 `value.trim().toLowerCase(Locale.ROOT)`。
    #[test]
    fn parsing_trims_and_ignores_case() {
        assert_eq!(
            LineLoss::from_config_value("  Proportional\t\n"),
            LineLoss::Proportional
        );
        assert_eq!(
            LineLoss::from_config_value("PROPORTIONAL"),
            LineLoss::Proportional
        );
    }

    // Java: IndependentEnergyMode.lineLoss() 的 javadoc：“An unknown value gives LOSSLESS.”
    #[test]
    fn unknown_values_are_lossless() {
        assert_eq!(LineLoss::from_config_value(""), LineLoss::Lossless);
        assert_eq!(LineLoss::from_config_value("legacy"), LineLoss::Lossless);
        assert_eq!(
            LineLoss::from_config_value("proportional loss"),
            LineLoss::Lossless
        );
    }

    // Java: Singularity_Iteration_Config.java ENERGY_NET_LINE_LOSS 的校验器：
    //   `"lossless".equals(value) || "proportional".equals(value)`
    #[test]
    fn config_values_round_trip() {
        assert_eq!(LineLoss::Lossless.config_value(), "lossless");
        assert_eq!(LineLoss::Proportional.config_value(), "proportional");
        for model in [LineLoss::Lossless, LineLoss::Proportional] {
            assert_eq!(LineLoss::from_config_value(model.config_value()), model);
        }
    }

    // Java: IndependentSiEnergy.conductorLoss `(long) Math.ceil(loss * 1000.0)`，每格损耗来自
    //   CableTier.java 的 conductionLoss 实参：锡 0.2、铜（HV）0.4、金（EV）0.8、玻璃纤维 0.025。
    // Java GameTest: EnergyEngineRegressionGameTests.positionFloodCompactsIntoChunksAndForgetsRemovedWires
    //   给玻璃纤维线登记的损耗是 `Map.of(cable, 25L)`。
    // Java GameTest: Round111279GameTests.proportionalLossIsPaidByTheSource 的注释“12 x 0.2 / 32 = 7.5 %”
    //   对应每格锡线 200 milli-EU。
    #[test]
    fn conductor_loss_is_ceiled_milli_eu() {
        assert_eq!(conductor_loss_milli(0.2), Some(200));
        assert_eq!(conductor_loss_milli(0.4), Some(400));
        assert_eq!(conductor_loss_milli(0.8), Some(800));
        assert_eq!(conductor_loss_milli(0.025), Some(25));
        assert_eq!(conductor_loss_milli(0.0), Some(0));
        // “Round up, so that a small nonzero loss never becomes 0 milli-EU.”
        assert_eq!(conductor_loss_milli(0.0001), Some(1));
        assert_eq!(conductor_loss_milli(0.0251), Some(26));
    }

    // Java: IndependentSiEnergy.conductorLoss 的检查
    //   `!Double.isFinite(loss) || loss < 0 || loss > Long.MAX_VALUE / 1000.0` 抛 IllegalStateException。
    #[test]
    fn invalid_conductor_losses_are_rejected() {
        assert_eq!(conductor_loss_milli(f64::NAN), None);
        assert_eq!(conductor_loss_milli(f64::INFINITY), None);
        assert_eq!(conductor_loss_milli(-0.1), None);
        assert_eq!(conductor_loss_milli(1e16), None);
    }

    // Java GameTest: Round111279GameTests.proportionalLossIsPaidByTheSource
    //   “12 tin cables: 12 x 0.2 / 32 = 7.5 % loss”。
    // Java GameTest: Round111281GameTests.pooledSourcesEachPayTheirOwnLoss
    //   每格锡线的损耗比例 0.00625。
    #[test]
    fn proportional_fraction_matches_the_line_loss_gametests() {
        let tin = conductor_loss_milli(0.2).unwrap();
        assert_eq!(LineLoss::Proportional.fraction(12 * tin, 32), 0.075);
        assert_eq!(LineLoss::Proportional.fraction(tin, 32), 0.00625);
        // Java: FairShareDistributor 类注释：“A higher voltage thus has a lower loss fraction.”
        assert!(
            LineLoss::Proportional.fraction(12 * tin, 128)
                < LineLoss::Proportional.fraction(12 * tin, 32)
        );
    }

    // Java: FairShareDistributor.allocate：LOSSLESS 时 effective = 0，路径永远不会被线损切断；
    //   PROPORTIONAL 时 `milli >= 1000 * packet` 的路径被切断（“The loss takes the full packet.”）。
    #[test]
    fn lossless_charges_nothing_and_never_cuts() {
        assert_eq!(LineLoss::Lossless.effective_milli(2400), 0);
        assert_eq!(LineLoss::Proportional.effective_milli(2400), 2400);
        assert_eq!(LineLoss::Lossless.fraction(2400, 32), 0.0);
        assert_eq!(LineLoss::Lossless.cuts_packet(1_000_000, 32), Some(false));
        // 32 EU 的包：32000 milli-EU 起整包损耗掉。160 格锡线 = 32000。
        assert_eq!(LineLoss::Proportional.cuts_packet(31_999, 32), Some(false));
        assert_eq!(LineLoss::Proportional.cuts_packet(32_000, 32), Some(true));
        // Java: `Math.multiplyExact(1000L, packet[source])` 溢出抛 ArithmeticException。
        assert_eq!(LineLoss::Proportional.cuts_packet(1, i64::MAX), None);
    }
}
