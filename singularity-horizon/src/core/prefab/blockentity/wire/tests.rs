use mod_api::{Compound, Tag};

use super::*;
use crate::core::platform::nbt::NbtDiff;

/// `DyeColor` 的编号：RED 14、BLUE 11、BLACK 15（net.minecraft.world.item.DyeColor 的声明顺序）。
const RED: u8 = 14;
const BLUE: u8 = 11;

fn compound<const N: usize>(entries: [(&str, Tag); N]) -> Compound {
    entries
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
}

// Java: LiveCableColorGameTests.dyeDisconnectsPoweredInsulatedCableAndReconnects：两根红线之间送电
//   （sink == 32）；把第二根染成蓝色立刻断开（sink == 0、两根线朝着对方的臂都收回）；再染回红色
//   恢复；一根蓝一根黑也恢复（黑色是通配）。这里只断言其中的面掩码规则（`conductorFaces`）。
#[test]
fn colored_cables_connect_only_to_the_same_color_or_an_uncolored_neighbour() {
    const EAST: u8 = 5;
    let faces = |own: Option<u8>, east: Option<u8>| {
        conductor_faces(0, own, |face| (face == EAST).then_some(east))
    };
    assert_eq!(faces(Some(RED), Some(RED)), ALL_FACES);
    assert_eq!(faces(Some(RED), Some(BLUE)), ALL_FACES & !(1 << EAST));
    assert_eq!(faces(Some(RED), None), ALL_FACES);
    assert_eq!(faces(None, Some(BLUE)), ALL_FACES);
}

// Java: IndependentSiEnergy.conductorFaces 的注释“An unloaded neighbour does not close the face”，
//   以及 `if (chunk != null && !connects(…))`：邻居的区块没加载时不看颜色。
#[test]
fn an_unloaded_neighbour_does_not_close_a_face() {
    assert_eq!(conductor_faces(0, Some(RED), |_| None), ALL_FACES);
}

// Java: IndependentSiEnergy.conductorFaces：`if (wire.isDirectionBlocked(side)) result &= ~(1 << side.get3DDataValue())`
#[test]
fn blocked_directions_close_their_faces() {
    // 挡住下（0）和东（5）。
    let blocked = 0b10_0001;
    assert_eq!(conductor_faces(blocked, None, |_| None), 0b01_1110);
}

// Java: mio_icif_wire.loadAdditional：`CableColor` 缺省 15；`BlockedDirections` 只认 TAG_INT；
//   `DyeColor.byId` 超出范围给 0（WHITE）。
#[test]
fn saved_data_reads_like_java() {
    let state = WireState::from_saved(&Compound::new());
    assert_eq!(state, WireState::new());
    assert_eq!(state.energy_color(), None);

    let tag = compound([
        ("CableColor", Tag::Int(i32::from(RED))),
        ("BlockedDirections", Tag::Int(0b100)),
        ("DisguisedBlockId", Tag::String("minecraft:stone".into())),
    ]);
    let state = WireState::from_saved(&tag);
    assert_eq!(state.energy_color(), Some(RED));
    assert!(state.is_direction_blocked(2));
    assert!(!state.is_direction_blocked(3));
    assert_eq!(state.disguise.as_deref(), Some("minecraft:stone"));

    // 不是 int 的 BlockedDirections 不认；越界的颜色是白色（0）。
    let odd = compound([
        ("CableColor", Tag::Int(99)),
        ("BlockedDirections", Tag::Long(0b100)),
    ]);
    let state = WireState::from_saved(&odd);
    assert_eq!(state.color, 0);
    assert_eq!(state.blocked, 0);
    assert_eq!(energy_color_of(&odd), Some(0));
    assert_eq!(blocked_mask(&odd), 0);
}

// Java: mio_icif_wire.saveAdditional / getUpdateTag：`CableColor`、`BlockedDirections` 两个 int，
//   伪装为空时没有 `DisguisedBlockId`；LiveCableColorGameTests.paint 断言更新标签里
//   `getInt("CableColor") == color.getId()`。
#[test]
fn saved_keys_match_java() {
    let mut state = WireState::new();
    state.color = RED;
    state.blocked = 0b11;
    let mut tag = Compound::new();
    state.write_update_tag(&mut tag);
    assert_eq!(tag.get(&"CableColor".into()), Some(&Tag::Int(14)));
    assert_eq!(tag.get(&"BlockedDirections".into()), Some(&Tag::Int(3)));
    assert!(!tag.contains_key(&"DisguisedBlockId".into()));
    let mut diff = NbtDiff::new(&tag);
    state.write(&mut diff);
    assert!(!diff.differs);
}

// Java: AbstractWireBlockEntity 构造函数 `super(pos, state, type, 0, 0, 0, cableTier)` +
//   AbstractEnergyBlockEntity.saveAdditional + mio_icif_wire.saveAdditional：新线缆的存档
//   （按 Java 源码列出的键，没有 GameTest 断言整份存档）。
#[test]
fn a_new_tin_cable_saves_the_java_keys() {
    let tag = initial_data(CableTier::Lv);
    assert_eq!(tag.get(&"energy".into()), Some(&Tag::Long(0)));
    assert_eq!(tag.get(&"scex_energy_fraction".into()), Some(&Tag::Long(0)));
    // Java: `tag.putString("cable_tier", energyStorage.getCableTier().getName())`，内部名是小写。
    assert!(nbt::string_is(tag.get(&"cable_tier".into()).unwrap(), "lv"));
    assert_eq!(tag.get(&"is_power_source".into()), Some(&Tag::Byte(0)));
    assert_eq!(tag.get(&"power_output".into()), Some(&Tag::Long(0)));
    assert_eq!(tag.get(&"CableColor".into()), Some(&Tag::Int(15)));
    assert_eq!(tag.get(&"BlockedDirections".into()), Some(&Tag::Int(0)));
    assert_eq!(tag.len(), 7);

    let update = update_tag(CableTier::Lv, &tag);
    assert_eq!(update.get(&"CableColor".into()), Some(&Tag::Int(15)));
    assert_eq!(update.get(&"energy".into()), Some(&Tag::Long(0)));
}

#[test]
fn opposite_faces_pair_up() {
    // Java: Direction.getOpposite()：DOWN↔UP、NORTH↔SOUTH、WEST↔EAST（序号 0↔1、2↔3、4↔5）。
    assert_eq!(opposite(0), 1);
    assert_eq!(opposite(3), 2);
    assert_eq!(opposite(5), 4);
}
