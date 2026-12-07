//! 普通线缆的面掩码接进胶水（`world.rs` 的 `View::wire_faces`）：挡住的方向和颜色从线缆的存档
//! 数据读，决定引擎里这格线哪几面通。

use mod_api::{Compound, Tag};

use super::*;
use crate::core::api::energy::storage::CableTier;

/// 一种登记成普通线缆的方块（Java 的 `block_tin_cable_1`：LV、一层绝缘、每格 200 毫 EU）。
const WIRE: &str = "mio_icif:test_insulated_tin_cable";

/// `DyeColor` 的编号：RED 14、BLUE 11。
const RED: i32 = 14;
const BLUE: i32 = 11;

fn wire_data(color: Option<i32>, blocked: i32) -> Compound {
    let mut tag = Compound::new();
    if let Some(color) = color {
        tag.insert("CableColor".into(), Tag::Int(color));
    }
    tag.insert("BlockedDirections".into(), Tag::Int(blocked));
    tag
}

/// 源 [0,2,1] → 线 [1,2,1] → 线 [2,2,1] → 汇 [3,2,1]，两格线的存档数据由调用方给，区块加载后跑
/// 6 个 tick（每个 tick 源发 32 EU、汇清零）。返回汇每个 tick 对账时看到的余额。
fn delivered(first: Compound, second: Compound) -> Vec<i64> {
    let profile = NodeProfile::cable(CableTier::Lv, 1, TIN_LOSS).unwrap();
    let mut rig = Rig::with_nodes(LineLoss::Lossless, &[(WIRE, profile)]);
    rig.world.put([0, 2, 1], MACHINE);
    rig.world.put([1, 2, 1], WIRE);
    rig.world.put([2, 2, 1], WIRE);
    rig.world.put([3, 2, 1], MACHINE);
    rig.world.saved.insert([1, 2, 1], first);
    rig.world.saved.insert([2, 2, 1], second);
    let source = rig.machine([0, 2, 1], generator(), 0);
    let sink = rig.machine([3, 2, 1], load(), 0);
    rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
    let mut seen = Vec::new();
    for _ in 0..6 {
        rig.tick(|machines| {
            seen.push(machines[sink].balance.whole());
            machines[sink].balance = eu(0);
            machines[source].balance = eu(32);
        });
    }
    seen
}

// Java GameTest: LiveCableColorGameTests.dyeDisconnectsPoweredInsulatedCableAndReconnects：两格
//   `block_tin_cable_1` 都染成红色时汇每 tick 收到 32；第二格染成蓝色后收到 0；第一格染回黑色
//   （通配）又是 32。这里三种颜色组合各建一次（存档数据里的颜色），不经过染色的交互。
#[test]
fn cable_colors_decide_whether_two_wires_join() {
    let same = delivered(wire_data(Some(RED), 0), wire_data(Some(RED), 0));
    assert_eq!(same[3..], [32, 32, 32]);
    let differ = delivered(wire_data(Some(RED), 0), wire_data(Some(BLUE), 0));
    assert_eq!(differ, [0; 6]);
    let wildcard = delivered(wire_data(None, 0), wire_data(Some(BLUE), 0));
    assert_eq!(wildcard[3..], [32, 32, 32]);
}

// Java: IndependentSiEnergy.conductorFaces：挡住的方向从掩码里去掉（扳手挡面没有单独的 GameTest
//   断言送电量，期望值按这一行源码）。第一格线挡住东面（面序号 5）就送不过去；挡住上面不影响。
#[test]
fn a_blocked_direction_cuts_the_line() {
    let open = delivered(wire_data(None, 1 << 1), wire_data(None, 0));
    assert_eq!(open[3..], [32, 32, 32]);
    let cut = delivered(wire_data(None, 1 << 5), wire_data(None, 0));
    assert_eq!(cut, [0; 6]);
}
