//! 普通线缆的方块（现在只有锡线和一层绝缘的锡线）。
//! Java: common/block/wire/mio_icif_block_wire.java、common/registry/mio_icif_blocks.java（`WIRE_LV`、
//!       `WIRE_ISOLATION_LV`）
//!
//! 声明用原版的 `PipeBlock`（模板 `minecraft:chorus_plant`）：六个方向的连接属性、放下时和邻居变化时
//! 接上连接臂、按粗细建外形和碰撞箱，都由它做，不用写 `BlockPart`。和 Java 的差别：
//! - **连得上什么**：Java 的 `canConnectTo` 看邻居是不是线缆（对方挡住了这个方向就不连）、能量方块
//!   实体、热能方块实体、有 EU / FE capability 的方块。模板只认“同一种方块，或者在 `connects_to` 的
//!   标签里”，这里借 `mio_icif:wrenchable`（所有机器、储能、线缆，也有少数不带电的方块）。挡住的
//!   方向、颜色不影响连接臂，别的模组的能量方块不连。**只是外观**：电网的连通由引擎按登记表和
//!   面掩码算（`platform/energy/world.rs`），和连接臂无关。
//! - **外壳**（`casing`）和**含水**（`waterlogged`）只声明了属性（方块状态文件用到它们），值一直是
//!   默认的：泡沫 / 墙壳 / 脚手架的包裹、真正的含水（流体）都没搬。
//! - 方块实体在 `src/blockentity/wire.rs`。

use mod_api::{Block, BlockProperties, BlockStateProperty};

use super::consts::{
    CABLE_SOUNDS, CABLE_TEMPLATE, CASING_PROPERTY, CASING_VALUES, MAP_COLOR_METAL,
    TIN_CABLE_STRENGTH, WATERLOGGED_PROPERTY,
};
use crate::ids;

/// 一种普通线缆的方块声明：`id`，粗细 `thickness` 像素。
/// Java: `new mio_icif_block_wire(Block.Properties.of().mapColor(MapColor.METAL).strength(0.5f)
///       .sound(SoundType.WOOL).noOcclusion(), tier[, insulated])`
pub fn declaration(id: &str, thickness: f32) -> Block {
    let mut block = Block::new(id, CABLE_TEMPLATE);
    block.properties = BlockProperties {
        hardness: Some(TIN_CABLE_STRENGTH),
        explosion_resistance: Some(TIN_CABLE_STRENGTH),
        requires_tool: Some(false),
        map_color: Some(MAP_COLOR_METAL),
        sounds: Some(CABLE_SOUNDS.to_owned()),
        occludes: Some(false),
        ..BlockProperties::default()
    };
    block.connects_to = Some(ids::tags::WRENCHABLE.to_owned());
    block.thickness = Some(thickness);
    let values = CASING_VALUES
        .iter()
        .map(|value| (*value).to_owned())
        .collect();
    block.state_properties.insert(
        CASING_PROPERTY.to_owned(),
        BlockStateProperty::Enum { values },
    );
    block
        .state_properties
        .insert(WATERLOGGED_PROPERTY.to_owned(), BlockStateProperty::Boolean);
    block
        .default_state
        .insert(CASING_PROPERTY.to_owned(), CASING_VALUES[0].to_owned());
    block
        .default_state
        .insert(WATERLOGGED_PROPERTY.to_owned(), "false".to_owned());
    block
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::consts::{TIN_CABLE_1_THICKNESS, TIN_CABLE_THICKNESS};

    // oracle（facts.json）`mio_icif:wiring/cable/block_tin_cable`：hardness 0.5、explosion_resistance 0.5、
    //   requires_tool false、can_occlude false、map_color_id 6、羊毛声；默认状态 `casing=none`、
    //   `waterlogged=false`，六个方向 false（模板给）；没有连接时外形是 0.375..0.625 的方块（4 像素），
    //   一层绝缘的是 0.3125..0.6875（6 像素）。
    #[test]
    fn tin_cables_declare_the_measured_properties() {
        let block = declaration(ids::blocks::TIN_CABLE, TIN_CABLE_THICKNESS);
        assert_eq!(block.id, "mio_icif:wiring/cable/block_tin_cable");
        assert_eq!(block.template, "minecraft:chorus_plant");
        assert_eq!(block.properties.hardness, Some(0.5));
        assert_eq!(block.properties.explosion_resistance, Some(0.5));
        assert_eq!(block.properties.requires_tool, Some(false));
        assert_eq!(block.properties.occludes, Some(false));
        assert_eq!(block.properties.map_color, Some(6));
        assert_eq!(block.thickness, Some(4.0));
        assert!(block.item);
        assert_eq!(
            block.default_state.get("casing").map(String::as_str),
            Some("none")
        );
        assert_eq!(
            block.default_state.get("waterlogged").map(String::as_str),
            Some("false")
        );
        assert_eq!(
            block.state_properties.get("casing"),
            Some(&BlockStateProperty::Enum {
                values: CASING_VALUES
                    .iter()
                    .map(|value| (*value).to_owned())
                    .collect()
            })
        );
        // 六个方向的属性是模板的，不能再声明。
        for face in ["down", "up", "north", "south", "west", "east"] {
            assert!(!block.state_properties.contains_key(face));
        }

        let insulated = declaration(ids::blocks::TIN_CABLE_1, TIN_CABLE_1_THICKNESS);
        assert_eq!(insulated.thickness, Some(6.0));
    }
}
