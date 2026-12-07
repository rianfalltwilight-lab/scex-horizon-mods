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

/// 方块。Java: common/registry/mio_icif_blocks.java
pub mod blocks {
    /// 锡线（裸线）。
    // Java: mio_icif_blocks.WIRE_LV `registerBlock("wiring/cable/block_tin_cable", …)`
    pub const TIN_CABLE: &str = "mio_icif:wiring/cable/block_tin_cable";

    /// 绝缘锡线（一层绝缘）。
    // Java: mio_icif_blocks.WIRE_ISOLATION_LV `registerBlock("wiring/cable/block_tin_cable_1", …)`
    pub const TIN_CABLE_1: &str = "mio_icif:wiring/cable/block_tin_cable_1";

    /// BatBox（LV 储电箱）。
    // Java: mio_icif_blocks.BAT_BOX `registerBlock("wiring/block_bat_box", …)`
    pub const BAT_BOX: &str = "mio_icif:wiring/block_bat_box";

    /// 打粉机。
    // Java: mio_icif_blocks.POWDER_ELC `registerBlock("producer/block_powder_elc", …)`
    pub const POWDER_ELC: &str = "mio_icif:producer/block_powder_elc";
}

/// 方块实体类型。存档里方块实体的 `id` 是这些名字，改了旧存档的方块实体就读不回来。
/// Java: common/registry/mio_icif_block_entities.java
pub mod block_entities {
    /// 锡线。Java: `WIRE_LV_ENTITY_TYPE` `BLOCK_ENTITIES.register("wire_lv", …)`
    pub const WIRE_LV: &str = "mio_icif:wire_lv";

    /// 绝缘锡线。Java: `WIRE_ISOLATION_LV_ENTITY_TYPE` `BLOCK_ENTITIES.register("wire_isolation_lv", …)`
    pub const WIRE_ISOLATION_LV: &str = "mio_icif:wire_isolation_lv";

    /// BatBox。Java: `BATBOX` `BLOCK_ENTITIES.register("batbox", …)`
    pub const BATBOX: &str = "mio_icif:batbox";

    /// 打粉机。Java: `POWDER_ELC_ENTITY_TYPE` `BLOCK_ENTITIES.register("powder_elc", …)`
    pub const POWDER_ELC: &str = "mio_icif:powder_elc";
}

/// 方块标签。
pub mod tags {
    /// 扳手能拆的方块：所有机器、储能、线缆。线缆的连接臂（`connects_to`）先借它当“能连上的方块”。
    // Java: data/mio_icif/tags/block/wrenchable.json
    pub const WRENCHABLE: &str = "mio_icif:wrenchable";
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: CoreDataComponents.java、CoreSounds.java、mio_icif_blocks.java、mio_icif_block_entities.java
    //       的注册名（命名空间 "mio_icif"）。
    #[test]
    fn ids_keep_the_java_names() {
        assert_eq!(components::BATTERY_ENERGY, "mio_icif:battery_energy");
        assert_eq!(sounds::MACHINE_WORK, "mio_icif:machine.work");
        assert_eq!(sounds::CABLE_BREAK, "mio_icif:cable.break");
        assert_eq!(sounds::MACHINE_COMPLETE, "mio_icif:machine.complete");
        assert_eq!(blocks::TIN_CABLE, "mio_icif:wiring/cable/block_tin_cable");
        assert_eq!(
            blocks::TIN_CABLE_1,
            "mio_icif:wiring/cable/block_tin_cable_1"
        );
        assert_eq!(blocks::BAT_BOX, "mio_icif:wiring/block_bat_box");
        assert_eq!(block_entities::WIRE_LV, "mio_icif:wire_lv");
        assert_eq!(
            block_entities::WIRE_ISOLATION_LV,
            "mio_icif:wire_isolation_lv"
        );
        assert_eq!(block_entities::BATBOX, "mio_icif:batbox");
        assert_eq!(blocks::POWDER_ELC, "mio_icif:producer/block_powder_elc");
        assert_eq!(block_entities::POWDER_ELC, "mio_icif:powder_elc");
        for id in [
            blocks::POWDER_ELC,
            block_entities::POWDER_ELC,
            blocks::TIN_CABLE,
            blocks::TIN_CABLE_1,
            blocks::BAT_BOX,
            block_entities::WIRE_LV,
            block_entities::WIRE_ISOLATION_LV,
            block_entities::BATBOX,
            tags::WRENCHABLE,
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
