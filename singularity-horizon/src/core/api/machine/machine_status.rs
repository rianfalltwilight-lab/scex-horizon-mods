//! 机器正面状态灯的粗略状态。Java: core/api/machine/MachineStatus.java

/// 状态灯。数值就是 Java 枚举的 ordinal，`MachineStatusPacket` 按字节同步它
/// （Java: common/machine/MachineStatusPacket.java，“Valid range 0..3 (OFF, RUNNING, NO_POWER, BLOCKED)”）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MachineStatus {
    /// 熄灭：空闲、没有任务、没有能量。
    Off = 0,
    /// 绿色：工作中或发电中。客户端的机器循环音效也在这个状态启动。
    Running = 1,
    /// 琥珀色闪烁：有任务但能量不足；发电机低输出待机。
    NoPower = 2,
    /// 红色：输出已满、缺少输入或被红石停止。
    Blocked = 3,
}

impl MachineStatus {
    /// Java: `MachineStatus.values()`，按 ordinal 排列。
    pub const VALUES: [MachineStatus; 4] = [Self::Off, Self::Running, Self::NoPower, Self::Blocked];

    /// Java: `MachineStatus.byId(int)`。范围外的 id（含负数）得到 [`MachineStatus::Off`]。
    #[inline]
    pub const fn by_id(id: i32) -> Self {
        match id {
            1 => Self::Running,
            2 => Self::NoPower,
            3 => Self::Blocked,
            _ => Self::Off,
        }
    }

    /// Java: `ordinal()`。
    #[inline]
    pub const fn id(self) -> u8 {
        self as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: MachineStatus.java `OFF, RUNNING, NO_POWER, BLOCKED`（声明顺序 = ordinal）。
    // Java: MachineStatusPacket.java 的字段说明：0..3 依次是 OFF、RUNNING、NO_POWER、BLOCKED。
    // Java GameTest: Round24GameTests.processingMachineLampFollowsItsState、
    //   starvedMachineIsRedAndIdleGeneratorAmber 用到这四个状态，但不断言 id；id 的期望来自上面两处源码。
    #[test]
    fn ids_are_the_java_ordinals() {
        assert_eq!(MachineStatus::Off.id(), 0);
        assert_eq!(MachineStatus::Running.id(), 1);
        assert_eq!(MachineStatus::NoPower.id(), 2);
        assert_eq!(MachineStatus::Blocked.id(), 3);
        assert_eq!(
            MachineStatus::VALUES,
            [
                MachineStatus::Off,
                MachineStatus::Running,
                MachineStatus::NoPower,
                MachineStatus::Blocked
            ]
        );
    }

    // Java: MachineStatus.byId `id >= 0 && id < VALUES.length ? VALUES[id] : OFF`
    #[test]
    fn by_id_maps_valid_ids() {
        assert_eq!(MachineStatus::by_id(0), MachineStatus::Off);
        assert_eq!(MachineStatus::by_id(1), MachineStatus::Running);
        assert_eq!(MachineStatus::by_id(2), MachineStatus::NoPower);
        assert_eq!(MachineStatus::by_id(3), MachineStatus::Blocked);
        for status in MachineStatus::VALUES {
            assert_eq!(MachineStatus::by_id(status.id() as i32), status);
        }
    }

    // Java: MachineStatus.byId 的 else 分支；MachineStatusPacket.java：
    //   “MachineStatus#byId(int) maps an unknown ordinal to OFF”。
    //   包里的状态是 Java 的有符号 byte，传进来会是负数。
    #[test]
    fn by_id_maps_unknown_ids_to_off() {
        assert_eq!(MachineStatus::by_id(4), MachineStatus::Off);
        assert_eq!(MachineStatus::by_id(-1), MachineStatus::Off);
        assert_eq!(MachineStatus::by_id(-128), MachineStatus::Off);
        assert_eq!(MachineStatus::by_id(i32::MAX), MachineStatus::Off);
        assert_eq!(MachineStatus::by_id(i32::MIN), MachineStatus::Off);
    }

    // 性能要求：1 字节、Copy。
    #[test]
    fn is_a_one_byte_copy_value() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<MachineStatus>();
        assert_eq!(std::mem::size_of::<MachineStatus>(), 1);
    }
}
