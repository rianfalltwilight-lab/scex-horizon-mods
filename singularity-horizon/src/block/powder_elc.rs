//! 打粉机的方块：声明和放下时的朝向。
//! Java: common/block/producer/mio_icif_block_powder_elc.java、common/block/mio_icif_entity_block.java
//!       （`FACING`、`getStateForPlacement`）、common/registry/mio_icif_blocks.java `POWDER_ELC`
//!
//! 这里是纯函数；接到 `BlockPart` 上的那几行在 `src/blockentity/powder_elc.rs`。
//!
//! 没搬：右键开界面（`useWithoutItem`，界面在 3.4）、比较器输出（`getAnalogOutputSignal`：
//! 有东西的槽数 × 15 ÷ 7）、运行灯 `lit`（属性声明了，值一直是 false：Java 的 `syncLit` 要在方块
//! 实体 tick 之后改方块状态，见 PORTING.md“3.3 第一台：打粉机”）、机器声音的音高（同 BatBox）。
//! 被拆时掉出物品栏里的东西由 Horizon 做（`block_container` 声明的槽位，`Containers.dropContents`）。

use mod_api::{Block, BlockProperties, BlockStateProperty};

use super::consts::{
    HORIZONTAL_FACING_VALUES, LIT_PROPERTY, MACHINE_TEMPLATE, MAP_COLOR_METAL, POWDER_ELC_STRENGTH,
};
use crate::core::prefab::blockentity::storage_port::STATE_FACING;

/// 打粉机的方块声明。Java: `new mio_icif_block_powder_elc(Block.Properties.of()
/// .mapColor(MapColor.METAL).strength(3.0f, 3.0f).sound(machineSoundType).requiresCorrectToolForDrops())`，
/// 状态属性是水平的 `FACING`（基类）和 `LIT`
pub fn declaration(id: &str) -> Block {
    let mut block = Block::new(id, MACHINE_TEMPLATE);
    block.properties = BlockProperties {
        hardness: Some(POWDER_ELC_STRENGTH),
        explosion_resistance: Some(POWDER_ELC_STRENGTH),
        requires_tool: Some(true),
        map_color: Some(MAP_COLOR_METAL),
        ..BlockProperties::default()
    };
    let values = HORIZONTAL_FACING_VALUES
        .iter()
        .map(|value| (*value).to_owned())
        .collect();
    block
        .state_properties
        .insert(STATE_FACING.to_owned(), BlockStateProperty::Enum { values });
    block.default_state.insert(
        STATE_FACING.to_owned(),
        HORIZONTAL_FACING_VALUES[0].to_owned(),
    );
    block
        .state_properties
        .insert(LIT_PROPERTY.to_owned(), BlockStateProperty::Boolean);
    block
        .default_state
        .insert(LIT_PROPERTY.to_owned(), "false".to_owned());
    block
}

/// 放下时的朝向：正面对着玩家（只看水平方向）。`yaw` 是度数（yaw 0 朝南）。
/// Java: `getStateForPlacement` = `FACING, context.getHorizontalDirection().getOpposite()`；
/// `getHorizontalDirection()` = `Direction.fromYRot(yRot)` =
/// `from2DDataValue(Mth.floor(yRot / 90.0 + 0.5) & 3)`（0 南、1 西、2 北、3 东）
pub fn placement_facing(yaw: f32) -> &'static str {
    let looking = (f64::from(yaw) / 90.0 + 0.5).floor() as i64 & 3;
    match looking {
        // 看着南 → 正面朝北，以此类推。
        0 => "north",
        1 => "east",
        2 => "south",
        _ => "west",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids;

    // oracle（facts.json）`mio_icif:producer/block_powder_elc`：hardness 3.0、explosion_resistance 3.0、
    //   requires_tool true、map_color_id 6；属性 facing（north, south, west, east）和 lit；
    //   默认 `facing=north,lit=false`。
    #[test]
    fn the_macerator_declares_the_measured_properties() {
        let block = declaration(ids::blocks::POWDER_ELC);
        assert_eq!(block.id, "mio_icif:producer/block_powder_elc");
        assert_eq!(block.properties.hardness, Some(3.0));
        assert_eq!(block.properties.explosion_resistance, Some(3.0));
        assert_eq!(block.properties.requires_tool, Some(true));
        assert_eq!(block.properties.map_color, Some(6));
        assert_eq!(block.state_properties.len(), 2);
        assert_eq!(
            block.default_state.get("facing").map(String::as_str),
            Some("north")
        );
        assert_eq!(
            block.default_state.get("lit").map(String::as_str),
            Some("false")
        );
    }

    // Java: Direction.fromYRot + getOpposite：yaw 0 看着南 → 朝北；90 看着西 → 朝东；180 / −180 看着北
    //   → 朝南；−90 / 270 看着东 → 朝西；44.9 仍算南，45 起算西（floor(0.5 + 0.5) = 1）。
    #[test]
    fn the_front_faces_the_player_horizontally() {
        assert_eq!(placement_facing(0.0), "north");
        assert_eq!(placement_facing(90.0), "east");
        assert_eq!(placement_facing(180.0), "south");
        assert_eq!(placement_facing(-180.0), "south");
        assert_eq!(placement_facing(-90.0), "west");
        assert_eq!(placement_facing(270.0), "west");
        assert_eq!(placement_facing(44.9), "north");
        assert_eq!(placement_facing(45.0), "east");
    }
}
