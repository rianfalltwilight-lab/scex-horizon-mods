//! 槽位类型。Java: core/prefab/inventory/SlotType.java（含它实现的 `core/api/machine/ISlotType`）

use std::fmt;

/// 机器物品栏里一个槽位的用途。声明顺序和 Java 枚举相同，`as u8` 就是 Java 的 `ordinal()`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum SlotType {
    Input,
    Output,
    Battery,
    FluidInput,
    FluidOutput,
    Upgrade,
    Extra,
    Rotor,
    Turbine,
    Reactor,
    Coil,
    Heating,
    Fuel,
    Memory,
    Tool,
    Nuclear,
    Drill,
    Scanner,
    MiningPipe,
    Filter,
    HeatConductor,
    /// 锻造锤的工具槽。
    HammerTool,
    /// 锻造锤的输入槽。
    HammerInput,
    /// 锻造锤的输出槽。
    HammerOutput,
    /// 切板机的工具槽。
    CutterTool,
    /// 切板机的输入槽。
    CutterInput,
    /// 切板机的输出槽。
    CutterOutput,
    /// RTG 的放射性燃料槽（只放一个）。
    RtgPellet,
}

impl SlotType {
    /// 全部 28 个类型，按 Java 的声明顺序。Java: `SlotType.values()`
    pub const ALL: [SlotType; 28] = [
        Self::Input,
        Self::Output,
        Self::Battery,
        Self::FluidInput,
        Self::FluidOutput,
        Self::Upgrade,
        Self::Extra,
        Self::Rotor,
        Self::Turbine,
        Self::Reactor,
        Self::Coil,
        Self::Heating,
        Self::Fuel,
        Self::Memory,
        Self::Tool,
        Self::Nuclear,
        Self::Drill,
        Self::Scanner,
        Self::MiningPipe,
        Self::Filter,
        Self::HeatConductor,
        Self::HammerTool,
        Self::HammerInput,
        Self::HammerOutput,
        Self::CutterTool,
        Self::CutterInput,
        Self::CutterOutput,
        Self::RtgPellet,
    ];

    /// 类型个数。
    pub const COUNT: usize = Self::ALL.len();

    /// 小写的枚举名。Java: `getName()` = `name().toLowerCase(Locale.ROOT)`
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
            Self::Battery => "battery",
            Self::FluidInput => "fluid_input",
            Self::FluidOutput => "fluid_output",
            Self::Upgrade => "upgrade",
            Self::Extra => "extra",
            Self::Rotor => "rotor",
            Self::Turbine => "turbine",
            Self::Reactor => "reactor",
            Self::Coil => "coil",
            Self::Heating => "heating",
            Self::Fuel => "fuel",
            Self::Memory => "memory",
            Self::Tool => "tool",
            Self::Nuclear => "nuclear",
            Self::Drill => "drill",
            Self::Scanner => "scanner",
            Self::MiningPipe => "mining_pipe",
            Self::Filter => "filter",
            Self::HeatConductor => "heat_conductor",
            Self::HammerTool => "hammer_tool",
            Self::HammerInput => "hammer_input",
            Self::HammerOutput => "hammer_output",
            Self::CutterTool => "cutter_tool",
            Self::CutterInput => "cutter_input",
            Self::CutterOutput => "cutter_output",
            Self::RtgPellet => "rtg_pellet",
        }
    }

    /// Java: `isInput()`
    #[inline]
    pub const fn is_input(self) -> bool {
        matches!(
            self,
            Self::Input | Self::FluidInput | Self::HammerInput | Self::CutterInput
        )
    }

    /// Java: `isOutput()`
    #[inline]
    pub const fn is_output(self) -> bool {
        matches!(
            self,
            Self::Output | Self::FluidOutput | Self::HammerOutput | Self::CutterOutput
        )
    }

    /// Java: `isBattery()`
    #[inline]
    pub const fn is_battery(self) -> bool {
        matches!(self, Self::Battery)
    }

    /// Java: `isUpgrade()`
    #[inline]
    pub const fn is_upgrade(self) -> bool {
        matches!(self, Self::Upgrade)
    }

    /// Java: `isExtra()`
    #[inline]
    pub const fn is_extra(self) -> bool {
        matches!(self, Self::Extra)
    }
}

/// Java: 枚举的 `toString()` 是大写的常量名；这里给的是 `getName()` 的小写形式。
impl fmt::Display for SlotType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 性能要求：1 字节的 Copy 值。
    #[test]
    fn is_a_one_byte_copy_value() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<SlotType>();
        assert_eq!(std::mem::size_of::<SlotType>(), 1);
        assert_eq!(std::mem::size_of::<Option<SlotType>>(), 1);
    }

    // Java: SlotType.java 的声明顺序（INPUT … RTG_PELLET，共 28 个）。
    #[test]
    fn ordinals_follow_the_java_declaration_order() {
        assert_eq!(SlotType::COUNT, 28);
        for (ordinal, kind) in SlotType::ALL.iter().enumerate() {
            assert_eq!(*kind as usize, ordinal);
        }
        assert_eq!(SlotType::Input as u8, 0);
        assert_eq!(SlotType::Output as u8, 1);
        assert_eq!(SlotType::Battery as u8, 2);
        assert_eq!(SlotType::Upgrade as u8, 5);
        assert_eq!(SlotType::Extra as u8, 6);
        assert_eq!(SlotType::HeatConductor as u8, 20);
        assert_eq!(SlotType::RtgPellet as u8, 27);
    }

    // Java: getName() = name().toLowerCase(Locale.ROOT)。
    #[test]
    fn names_are_the_lowercase_java_constants() {
        let expected = [
            "input",
            "output",
            "battery",
            "fluid_input",
            "fluid_output",
            "upgrade",
            "extra",
            "rotor",
            "turbine",
            "reactor",
            "coil",
            "heating",
            "fuel",
            "memory",
            "tool",
            "nuclear",
            "drill",
            "scanner",
            "mining_pipe",
            "filter",
            "heat_conductor",
            "hammer_tool",
            "hammer_input",
            "hammer_output",
            "cutter_tool",
            "cutter_input",
            "cutter_output",
            "rtg_pellet",
        ];
        for (kind, name) in SlotType::ALL.iter().zip(expected) {
            assert_eq!(kind.name(), name);
            assert_eq!(kind.to_string(), name);
        }
    }

    // Java: isInput = INPUT | FLUID_INPUT | HAMMER_INPUT | CUTTER_INPUT；
    //   isOutput = OUTPUT | FLUID_OUTPUT | HAMMER_OUTPUT | CUTTER_OUTPUT；
    //   isBattery / isUpgrade / isExtra 各只有一个。
    #[test]
    fn categories_match_java() {
        let inputs = [
            SlotType::Input,
            SlotType::FluidInput,
            SlotType::HammerInput,
            SlotType::CutterInput,
        ];
        let outputs = [
            SlotType::Output,
            SlotType::FluidOutput,
            SlotType::HammerOutput,
            SlotType::CutterOutput,
        ];
        for kind in SlotType::ALL {
            assert_eq!(kind.is_input(), inputs.contains(&kind), "{kind}");
            assert_eq!(kind.is_output(), outputs.contains(&kind), "{kind}");
            assert_eq!(kind.is_battery(), kind == SlotType::Battery, "{kind}");
            assert_eq!(kind.is_upgrade(), kind == SlotType::Upgrade, "{kind}");
            assert_eq!(kind.is_extra(), kind == SlotType::Extra, "{kind}");
        }
    }
}
