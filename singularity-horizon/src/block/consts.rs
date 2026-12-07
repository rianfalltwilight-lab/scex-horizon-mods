//! `block` 的常量。每个常量注明 Java 来源；数值和 oracle（`facts.json`）实测的一致。

// ---------------------------------------------------------------- 线缆

/// 线缆方块的模板：原版的 `PipeBlock`，六个方向的连接属性和连接臂的外形都由它给。
/// Horizon: docs/modding/src/how-to/content-mods.md“A block that joins its neighbours in six directions”
pub const CABLE_TEMPLATE: &str = "minecraft:chorus_plant";

/// 锡线的硬度和爆炸抗性。
// Java: mio_icif_blocks.WIRE_LV / WIRE_ISOLATION_LV `.strength(0.5f)`（oracle：hardness 0.5、explosion_resistance 0.5）
pub const TIN_CABLE_STRENGTH: f32 = 0.5;

/// 金属的地图颜色（`MapColor.METAL` 的编号）。
// Java: `.mapColor(MapColor.METAL)`（oracle：map_color_id 6）
pub const MAP_COLOR_METAL: u8 = 6;

/// 线缆的声音：羊毛。
// Java: `.sound(SoundType.WOOL)`（oracle：block.wool.*）
pub const CABLE_SOUNDS: &str = "minecraft:white_wool";

/// 裸锡线的粗细（像素）。外形是 `min(6, 2 + 绝缘层数)` 像素的半径，宽度是两倍。
// Java: mio_icif_block_wire 的外形半径（oracle：0.375..0.625，4 像素）
pub const TIN_CABLE_THICKNESS: f32 = 4.0;

/// 一层绝缘的锡线的粗细（像素）。
// Java: 同上，半径 3 像素（oracle：0.3125..0.6875，6 像素）
pub const TIN_CABLE_1_THICKNESS: f32 = 6.0;

/// 线缆的外壳状态属性和它的取值（按 Java 的声明顺序，第一个是默认值）。
// Java: mio_icif_block_wire `CASING`（oracle：properties.casing）
pub const CASING_PROPERTY: &str = "casing";
/// 见 [`CASING_PROPERTY`]。
pub const CASING_VALUES: [&str; 10] = [
    "none",
    "scaffold",
    "foam",
    "reinforced_foam",
    "cf_wall",
    "construction_wall",
    "disguised_foam",
    "disguised_reinforced_foam",
    "disguised_cf_wall",
    "disguised_construction_wall",
];

/// 含水属性。
// Java: mio_icif_block_wire `WATERLOGGED`（oracle：properties.waterlogged，默认 false）
pub const WATERLOGGED_PROPERTY: &str = "waterlogged";

// ---------------------------------------------------------------- BatBox

/// BatBox 方块的模板：一个没有状态属性的金属方块（金属声）。
pub const BAT_BOX_TEMPLATE: &str = "minecraft:iron_block";

/// BatBox 的硬度和爆炸抗性。
// Java: mio_icif_blocks.BAT_BOX `.strength(3.0f, 3.0f)`（oracle：hardness 3.0、explosion_resistance 3.0）
pub const BAT_BOX_STRENGTH: f32 = 3.0;

/// 朝向属性的取值，按 Java 的声明顺序（第一个是默认值，也是 Java `registerDefaultState` 的 NORTH）。
// Java: `DirectionalBlock.FACING` = `BlockStateProperties.FACING`
//       （`DirectionProperty.create("facing", NORTH, EAST, SOUTH, WEST, UP, DOWN)`；oracle 的顺序相同）
pub const FACING_VALUES: [&str; 6] = ["north", "east", "south", "west", "up", "down"];

/// 面序号（`Direction.ordinal()`：下、上、北、南、西、东）→ 方块状态里的方向名。
// Java: `Direction.getSerializedName()`
pub const FACE_NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

// ---------------------------------------------------------------- 加工机

/// 加工机方块的模板：同 BatBox，没有状态属性的金属方块（金属声）。
pub const MACHINE_TEMPLATE: &str = "minecraft:iron_block";

/// 打粉机的硬度和爆炸抗性。
// Java: mio_icif_blocks.POWDER_ELC `.strength(3.0f, 3.0f)`（oracle：hardness 3.0、explosion_resistance 3.0）
pub const POWDER_ELC_STRENGTH: f32 = 3.0;

/// 水平朝向属性的取值，按 Java 的声明顺序（第一个是默认值 NORTH）。
// Java: `HorizontalDirectionalBlock.FACING` =
//       `DirectionProperty.create("facing", Direction.Plane.HORIZONTAL)`（北、东、南、西）
pub const HORIZONTAL_FACING_VALUES: [&str; 4] = ["north", "east", "south", "west"];

/// 运行灯属性。
// Java: mio_icif_block_powder_elc.LIT `BooleanProperty.create("lit")`（默认 false）
pub const LIT_PROPERTY: &str = "lit";
