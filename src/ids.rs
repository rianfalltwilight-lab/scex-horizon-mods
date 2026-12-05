//! 注册 ID。只有字符串，不引用任何别的模块（docs/dependencies.md 5.2：ID 常量放叶子模块）。
//!
//! 这些 ID 和 Java 版逐字相同：物品数据组件的 ID 写在存档的物品 NBT 里，声音 ID 写在
//! `assets/mio_icif/sounds.json` 里，改了旧存档和资源包就对不上。

/// 模组 ID，也是所有注册 ID 的命名空间。值必须和 `horizon-mod.toml` 的 `id` 相同。
// Java: core/platform/neoforge/CoreDataComponents.java `createDataComponents(…, "mio_icif")`
pub const MOD_ID: &str = "mio_icif";

/// 数据组件。Java: core/platform/neoforge/CoreDataComponents.java
pub mod components {
    /// 电池电量 `{energy, maxEnergy}`，持久化并同步给客户端。
    // Java: CoreDataComponents.BATTERY_ENERGY `registerComponentType("battery_energy", …)`
    pub const BATTERY_ENERGY: &str = "mio_icif:battery_energy";

    /// 物品堆的组件补丁里表示“这个组件被去掉了”的键（原版的写法：组件 ID 前加 `!`）。
    // Java: `stack.remove(CoreDataComponents.BATTERY_ENERGY.get())` 在物品有默认值时写进补丁的那一项
    pub const BATTERY_ENERGY_REMOVED: &str = "!mio_icif:battery_energy";
}

/// 声音事件。Java: core/platform/neoforge/CoreSounds.java
/// 三个都是 `SoundEvent.createVariableRangeEvent`（没有固定的可听距离）。
pub mod sounds {
    /// 机器工作时循环播放的声音。
    // Java: CoreSounds.MACHINE_WORK `SOUND_EVENTS.register("machine.work", …)`
    pub const MACHINE_WORK: &str = "mio_icif:machine.work";

    /// 导线烧断。
    // Java: CoreSounds.CABLE_BREAK `SOUND_EVENTS.register("cable.break", …)`
    pub const CABLE_BREAK: &str = "mio_icif:cable.break";

    /// 一次加工完成的提示音，每台机器有频率限制。
    // Java: CoreSounds.MACHINE_COMPLETE `SOUND_EVENTS.register("machine.complete", …)`
    pub const MACHINE_COMPLETE: &str = "mio_icif:machine.complete";
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: CoreDataComponents.java、CoreSounds.java 的注册名（命名空间 "mio_icif"）。
    #[test]
    fn ids_keep_the_java_names() {
        assert_eq!(components::BATTERY_ENERGY, "mio_icif:battery_energy");
        assert_eq!(sounds::MACHINE_WORK, "mio_icif:machine.work");
        assert_eq!(sounds::CABLE_BREAK, "mio_icif:cable.break");
        assert_eq!(sounds::MACHINE_COMPLETE, "mio_icif:machine.complete");
        for id in [
            components::BATTERY_ENERGY,
            sounds::MACHINE_WORK,
            sounds::CABLE_BREAK,
            sounds::MACHINE_COMPLETE,
        ] {
            assert_eq!(
                id.split_once(':').map(|(namespace, _)| namespace),
                Some(MOD_ID)
            );
        }
    }
}
