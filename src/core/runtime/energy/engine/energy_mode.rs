//! 引擎开关的取值规则：线损模型、调度次序、过压效果。
//! Java: core/runtime/energy/engine/IndependentEnergyMode.java
//!
//! Java 版是带缓存的静态方法（配置修订号变了才重算；0.1.10.7 之前每格导体读一次配置，占服务器线程 7%）。
//! 这里把规则写成纯函数，结果是一个 `Copy` 的 [`EnergyMode`]：胶水层在配置 reload 时算一次，
//! 结算时按值传进去，tick 里不读配置、不比较字符串。
//!
//! 优先级链（三项开关相同）：启动属性 → COMMON 配置（Java 里经 `setLineLossModel` /
//! `setDispatchMode` / `setVoltageOverload` 写入的覆盖值）→ `core.ini` → 默认值。
//! Horizon 上没有 JVM 启动属性，第一级由胶水层决定用什么代替（见 PORTING.md）。
//!
//! Java 里已经恒为 true 的 `enabled()` 和 `feature(String)`（0.1.11.270、0.1.11.274 起）没有搬。

use super::line_loss::{DEFAULT_LINE_LOSS_MODEL, LineLoss};

/// `core.ini` 里 `energynet.dispatchMode` 的默认值。
// Java: core/runtime/energy/engine/IndependentEnergyMode.java dispatchMode
//       `CoreConfig.getString("energynet", "dispatchMode", "merit")`
pub const DEFAULT_DISPATCH_MODE: &str = "merit";

/// 四个过压开关在 `core.ini` 里的默认值，都是 true。
// Java: core/runtime/energy/engine/IndependentEnergyMode.java switches
//       `CoreConfig.getBool("energynet", "enableVoltageOverload" | "enableEnetExplosions" |
//        "enableEnetCableMeltdown" | "enableEnetShockDamage", true)`
pub const DEFAULT_OVERLOAD_SWITCH: bool = true;

/// 线损模型的取值。前一级有值就不看后一级；解析规则见 [`LineLoss::from_config_value`]
/// （不认识的值是 lossless，不是回到默认值）。
/// Java: `IndependentEnergyMode.lineLoss()` + `switches()`
#[inline]
pub fn resolve_line_loss(
    launch_property: Option<&str>,
    common_config: Option<&str>,
    core_ini: Option<&str>,
) -> LineLoss {
    LineLoss::from_config_value(
        launch_property
            .or(common_config)
            .or(core_ini)
            .unwrap_or(DEFAULT_LINE_LOSS_MODEL),
    )
}

/// 公平分配的调度次序（0.1.10.22，G3）。
/// Java: `IndependentEnergyMode.DispatchMode`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DispatchMode {
    /// 默认：必须运行的电源与中继 → 可调度（燃料）发电机 → 储能；燃料为储能充电。
    Merit = 0,
    /// 必须运行的电源与中继 → 储能 → 燃料；燃料不为储能充电。
    Economic = 1,
    /// 0.1.10.22 之前的次序：发电机与中继轮流，然后储能。
    Rotation = 2,
}

impl DispatchMode {
    /// Java: `dispatchMode()` 的 `switch (value.trim().toLowerCase(Locale.ROOT))`：
    /// `"economic"`、`"rotation"`，其余（含写错的）都是 MERIT。
    #[inline]
    pub fn from_config_value(value: &str) -> Self {
        // 和 LineLoss::from_config_value 一样：Java 的 trim() 去掉两端 <= U+0020 的字符，
        // 两个关键字都是纯 ASCII 小写，只比 ASCII 大小写就等价。
        let trimmed = value.trim_matches(|c: char| c <= ' ');
        if trimmed.eq_ignore_ascii_case("economic") {
            Self::Economic
        } else if trimmed.eq_ignore_ascii_case("rotation") {
            Self::Rotation
        } else {
            Self::Merit
        }
    }

    /// Java: `IndependentEnergyMode.dispatchMode()` 的三级取值。
    #[inline]
    pub fn resolve(
        launch_property: Option<&str>,
        common_config: Option<&str>,
        core_ini: Option<&str>,
    ) -> Self {
        Self::from_config_value(
            launch_property
                .or(common_config)
                .or(core_ini)
                .unwrap_or(DEFAULT_DISPATCH_MODE),
        )
    }

    /// Java: `ordinal()`。能量管理终端按这个数同步调度模式。
    #[inline]
    pub const fn id(self) -> u8 {
        self as u8
    }
}

/// 过压效果的四个开关。总开关关掉时另外三个都是 false。
/// Java: `IndependentEnergyMode.Switches`（`voltageOverload()`、`enetExplosions()`、
/// `enetCableMeltdown()`、`enetShockDamage()`）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OverloadSwitches {
    /// 总开关。
    pub overload: bool,
    /// 受电端过压爆炸。
    pub explosions: bool,
    /// 导线熔断、绝缘烧毁。
    pub meltdown: bool,
    /// 触电伤害。
    pub shock: bool,
}

impl OverloadSwitches {
    /// 全部按 `core.ini` 默认值。
    pub const DEFAULT: Self = Self::resolve(
        None,
        DEFAULT_OVERLOAD_SWITCH,
        DEFAULT_OVERLOAD_SWITCH,
        DEFAULT_OVERLOAD_SWITCH,
        DEFAULT_OVERLOAD_SWITCH,
    );

    /// Java: `switches()`：
    /// `on = override != null ? override : getBool("enableVoltageOverload", true)`，
    /// 另外三个是 `on && getBool(…, true)`。
    #[inline]
    pub const fn resolve(
        overload_override: Option<bool>,
        enable_voltage_overload: bool,
        enable_explosions: bool,
        enable_cable_meltdown: bool,
        enable_shock_damage: bool,
    ) -> Self {
        let on = match overload_override {
            Some(value) => value,
            None => enable_voltage_overload,
        };
        Self {
            overload: on,
            explosions: on && enable_explosions,
            meltdown: on && enable_cable_meltdown,
            shock: on && enable_shock_damage,
        }
    }
}

impl Default for OverloadSwitches {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// 一次配置加载后引擎用到的全部开关。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EnergyMode {
    pub line_loss: LineLoss,
    pub dispatch: DispatchMode,
    pub switches: OverloadSwitches,
}

impl EnergyMode {
    /// 没有任何配置时的发行版行为：比例线损、merit 调度、过压效果全开。
    pub const DEFAULT: Self = Self {
        line_loss: LineLoss::Proportional,
        dispatch: DispatchMode::Merit,
        switches: OverloadSwitches::DEFAULT,
    };
}

impl Default for EnergyMode {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java GameTest: Round111279GameTests.aNewConfigDefaultsToProportionalLoss（默认值 "proportional"）。
    // Java: IndependentEnergyMode.switches() 的后备值 `getString("energynet", "lineLossModel", "proportional")`。
    #[test]
    fn nothing_configured_is_proportional() {
        assert_eq!(resolve_line_loss(None, None, None), LineLoss::Proportional);
        assert_eq!(EnergyMode::default().line_loss, LineLoss::Proportional);
        assert_eq!(
            EnergyMode::DEFAULT.line_loss,
            LineLoss::from_config_value(DEFAULT_LINE_LOSS_MODEL)
        );
    }

    // Java: IndependentEnergyMode.lineLoss()：`System.getProperty("scex.independent.lineLoss")` 不为 null 就用它，
    //   否则 `lineLossOverride`（COMMON 配置），否则 core.ini。
    // Java GameTest: Round111285GameTests.dustThatCannotMoveCountsAsSpent 在同一个测试里把属性先设成
    //   "lossless" 再设成 "proportional"，两次结果不同，说明属性压过配置。
    // build.gradle 给每个 GameTest 运行加 `-Dscex.independent.lineLoss=lossless`，配置默认值仍是 proportional。
    #[test]
    fn launch_property_beats_config_beats_ini() {
        assert_eq!(
            resolve_line_loss(Some("lossless"), Some("proportional"), Some("proportional")),
            LineLoss::Lossless
        );
        assert_eq!(
            resolve_line_loss(Some("proportional"), Some("lossless"), Some("lossless")),
            LineLoss::Proportional
        );
        assert_eq!(
            resolve_line_loss(None, Some("lossless"), Some("proportional")),
            LineLoss::Lossless
        );
        assert_eq!(
            resolve_line_loss(None, None, Some("lossless")),
            LineLoss::Lossless
        );
    }

    // Java: IndependentEnergyMode.lineLoss() 的 javadoc：“An unknown value gives LOSSLESS.”
    //   前一级写错了也不会落到后一级。
    #[test]
    fn an_unknown_value_is_lossless_at_any_level() {
        assert_eq!(
            resolve_line_loss(Some("legacy"), Some("proportional"), None),
            LineLoss::Lossless
        );
        assert_eq!(
            resolve_line_loss(None, Some(""), Some("proportional")),
            LineLoss::Lossless
        );
    }

    // Java GameTest: Round1122GameTests.terminalListsBreakerAndPriority 断言默认调度模式是 0（merit order）。
    // Java: IndependentEnergyMode.DispatchMode 的声明顺序 MERIT, ECONOMIC, ROTATION。
    #[test]
    fn dispatch_defaults_to_merit_with_ordinal_zero() {
        assert_eq!(DispatchMode::resolve(None, None, None), DispatchMode::Merit);
        assert_eq!(DispatchMode::Merit.id(), 0);
        assert_eq!(DispatchMode::Economic.id(), 1);
        assert_eq!(DispatchMode::Rotation.id(), 2);
        assert_eq!(EnergyMode::DEFAULT.dispatch, DispatchMode::Merit);
    }

    // Java: IndependentEnergyMode.dispatchMode() 的 switch：
    //   `case "economic" -> ECONOMIC; case "rotation" -> ROTATION; default -> MERIT`，先 trim 再转小写。
    #[test]
    fn dispatch_parsing_follows_java() {
        assert_eq!(
            DispatchMode::from_config_value("economic"),
            DispatchMode::Economic
        );
        assert_eq!(
            DispatchMode::from_config_value(" Rotation\n"),
            DispatchMode::Rotation
        );
        assert_eq!(
            DispatchMode::from_config_value("merit"),
            DispatchMode::Merit
        );
        assert_eq!(DispatchMode::from_config_value("typo"), DispatchMode::Merit);
        assert_eq!(
            DispatchMode::resolve(Some("economic"), Some("rotation"), None),
            DispatchMode::Economic
        );
        assert_eq!(
            DispatchMode::resolve(None, Some("rotation"), Some("economic")),
            DispatchMode::Rotation
        );
        assert_eq!(
            DispatchMode::resolve(None, None, Some("economic")),
            DispatchMode::Economic
        );
    }

    // Java: IndependentEnergyMode.switches()：四个 getBool 的后备值都是 true。
    #[test]
    fn overload_effects_default_to_on() {
        let switches = OverloadSwitches::default();
        assert!(switches.overload && switches.explosions && switches.meltdown && switches.shock);
    }

    // Java: IndependentEnergyMode.switches()：`on && getBool(...)`，总开关关掉时三个效果都关；
    //   `voltageOverloadOverride`（`setVoltageOverload`）压过 core.ini 的 enableVoltageOverload。
    #[test]
    fn master_switch_gates_every_effect() {
        let off = OverloadSwitches::resolve(None, false, true, true, true);
        assert_eq!(
            off,
            OverloadSwitches {
                overload: false,
                explosions: false,
                meltdown: false,
                shock: false
            }
        );
        let forced_on = OverloadSwitches::resolve(Some(true), false, true, false, true);
        assert_eq!(
            forced_on,
            OverloadSwitches {
                overload: true,
                explosions: true,
                meltdown: false,
                shock: true
            }
        );
        let forced_off = OverloadSwitches::resolve(Some(false), true, true, true, true);
        assert!(!forced_off.overload && !forced_off.explosions);
    }
}
