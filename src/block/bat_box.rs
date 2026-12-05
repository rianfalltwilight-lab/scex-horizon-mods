//! BatBox 的方块：声明、放下时的朝向、连接纹理的六个面属性。
//! Java: common/block/energycontainer/mio_icif_bat_box.java、common/block/ConnectedFaces.java、
//!       common/registry/mio_icif_blocks.java `BAT_BOX`
//!
//! 这里是纯函数；接到 `BlockPart` 上的那几行在 `src/blockentity/batbox.rs`（同一个 Part 既是方块的
//! 也是方块实体的）。没搬：右键开界面、红石输出（`isSignalSource` / `getSignal`，红石模式 1–4）、
//! 机器的声音（金属的事件、音高 1.0：模板是铁块，音高是铁块的，见 PORTING.md 1.2 第 3 条）。

use mod_api::{Block, BlockProperties, BlockStateProperty};

use super::consts::{
    BAT_BOX_STRENGTH, BAT_BOX_TEMPLATE, FACE_NAMES, FACING_VALUES, MAP_COLOR_METAL,
};
use crate::core::prefab::blockentity::storage_port::STATE_FACING;

/// BatBox 的方块声明。Java: `new mio_icif_bat_box(Block.Properties.of().mapColor(MapColor.METAL)
/// .strength(3.0f, 3.0f).sound(machineSoundType).requiresCorrectToolForDrops())`，状态属性是
/// `FACING` 和 `ConnectedFaces` 的六个布尔
pub fn declaration(id: &str) -> Block {
    let mut block = Block::new(id, BAT_BOX_TEMPLATE);
    block.properties = BlockProperties {
        hardness: Some(BAT_BOX_STRENGTH),
        explosion_resistance: Some(BAT_BOX_STRENGTH),
        requires_tool: Some(true),
        map_color: Some(MAP_COLOR_METAL),
        ..BlockProperties::default()
    };
    let values = FACING_VALUES
        .iter()
        .map(|value| (*value).to_owned())
        .collect();
    block
        .state_properties
        .insert(STATE_FACING.to_owned(), BlockStateProperty::Enum { values });
    block
        .default_state
        .insert(STATE_FACING.to_owned(), FACING_VALUES[0].to_owned());
    for face in FACE_NAMES {
        block
            .state_properties
            .insert(face.to_owned(), BlockStateProperty::Boolean);
        block
            .default_state
            .insert(face.to_owned(), "false".to_owned());
    }
    block
}

/// 玩家视线最接近的方向（面序号）。`yaw`、`pitch` 是度数（Minecraft 的约定：yaw 0 朝南、
/// pitch 正值朝下）。
/// Java: `Direction.orderedByNearest(entity)[0]`（`BlockPlaceContext.getNearestLookingDirection()`）。
/// Java 用 `Mth.sin` / `Mth.cos` 的查表值，这里用 `f32` 的 `sin` / `cos`，两个方向几乎一样近
/// （差不到查表误差）时可能选得不同。
pub fn nearest_looking_face(yaw: f32, pitch: f32) -> u8 {
    const DOWN: u8 = 0;
    const UP: u8 = 1;
    const NORTH: u8 = 2;
    const SOUTH: u8 = 3;
    const WEST: u8 = 4;
    const EAST: u8 = 5;
    let pitch = pitch.to_radians();
    let yaw = -yaw.to_radians();
    let (pitch_sin, pitch_cos) = (pitch.sin(), pitch.cos());
    let (yaw_sin, yaw_cos) = (yaw.sin(), yaw.cos());
    let east = yaw_sin > 0.0;
    let up = pitch_sin < 0.0;
    let south = yaw_cos > 0.0;
    let x = if east { yaw_sin } else { -yaw_sin };
    let y = if up { -pitch_sin } else { pitch_sin };
    let z = if south { yaw_cos } else { -yaw_cos };
    let (x_flat, z_flat) = (x * pitch_cos, z * pitch_cos);
    let horizontal_x = if east { EAST } else { WEST };
    let vertical = if up { UP } else { DOWN };
    let horizontal_z = if south { SOUTH } else { NORTH };
    if x > z {
        if y > x_flat { vertical } else { horizontal_x }
    } else if y > z_flat {
        vertical
    } else {
        horizontal_z
    }
}

/// 放下时的朝向：正面对着玩家（像原版的发射器）。
/// Java: `getStateForPlacement` 的 `context.getNearestLookingDirection().getOpposite()`
#[inline]
pub fn placement_facing(yaw: f32, pitch: f32) -> u8 {
    nearest_looking_face(yaw, pitch) ^ 1
}

/// 面序号 → 朝向属性的值。
#[inline]
pub fn facing_name(face: u8) -> &'static str {
    FACE_NAMES[usize::from(face.min(5))]
}

/// 连接纹理：`neighbour` 那个方块和 BatBox 连成一片（同等级的储电箱，现在只有 BatBox 自己；它的
/// 充电板还没搬）。Java: `ConnectedFaces.links`（`batteryTier(block) == batteryTier(other)`）
#[inline]
pub fn links(neighbour: Option<&str>) -> bool {
    neighbour == Some(crate::ids::blocks::BAT_BOX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids;

    // oracle（facts.json）`mio_icif:wiring/block_bat_box`：hardness 3.0、explosion_resistance 3.0、
    //   requires_tool true、map_color_id 6；属性 facing（north, east, south, west, up, down）和六个布尔；
    //   默认 `facing=north`、六个布尔 false。
    #[test]
    fn the_batbox_declares_the_measured_properties() {
        let block = declaration(ids::blocks::BAT_BOX);
        assert_eq!(block.id, "mio_icif:wiring/block_bat_box");
        assert_eq!(block.properties.hardness, Some(3.0));
        assert_eq!(block.properties.explosion_resistance, Some(3.0));
        assert_eq!(block.properties.requires_tool, Some(true));
        assert_eq!(block.properties.map_color, Some(6));
        assert_eq!(block.state_properties.len(), 7);
        assert_eq!(
            block.default_state.get("facing").map(String::as_str),
            Some("north")
        );
        assert_eq!(
            block.default_state.get("west").map(String::as_str),
            Some("false")
        );
    }

    // Java: Direction.orderedByNearest：yaw 0 看着南方 → 正面朝北；低头（pitch 90）→ 正面朝上；
    //   抬头 → 朝下；yaw 90 看着西方 → 朝东；yaw −90 看着东方 → 朝西；yaw 180 看着北方 → 朝南。
    #[test]
    fn the_front_faces_the_player() {
        assert_eq!(facing_name(placement_facing(0.0, 0.0)), "north");
        assert_eq!(facing_name(placement_facing(0.0, 90.0)), "up");
        assert_eq!(facing_name(placement_facing(0.0, -90.0)), "down");
        assert_eq!(facing_name(placement_facing(90.0, 10.0)), "east");
        assert_eq!(facing_name(placement_facing(-90.0, 10.0)), "west");
        assert_eq!(facing_name(placement_facing(180.0, 30.0)), "south");
        // 斜着往下看得比水平方向更多：选竖直方向。
        assert_eq!(facing_name(placement_facing(45.0, 60.0)), "up");
    }

    // Java: ConnectedFaces.links：同等级的箱子才连成一片（Round111268GameTests.oneTierJoinsOnAnyFace：
    //   CESU 不加入 BatBox 的组）。
    #[test]
    fn only_batboxes_link_to_a_batbox() {
        assert!(links(Some(ids::blocks::BAT_BOX)));
        assert!(!links(Some("mio_icif:wiring/block_cesu")));
        assert!(!links(None));
    }
}
