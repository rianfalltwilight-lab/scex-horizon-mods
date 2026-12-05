use super::*;
use crate::core::platform::energy::{NodeRegistry, NodeRole};

// Java: BuiltinEnergyProfiles：CONDUCTORS 两种锡线 200 毫 EU、FUSE_LIMITS 两种锡线 33 EU、
//   MEASURED_BLAST_CABLES 有 `block_tin_cable_1` 没有裸线；mio_icif_block_wire 的 LAYERS（绝缘线
//   烧掉一层是裸线）。EnergyEngineRegressionGameTests.cableEffectsUseActualPacketAndPreserveRealFuseProtection：
//   512 EU 的包熔掉锡线（上限 33 EU）。
#[test]
fn tin_cables_and_the_batbox_join_the_grid_with_the_java_profiles() {
    let [
        (bare_id, bare),
        (insulated_id, insulated),
        (batbox_id, batbox),
    ] = node_profiles();
    assert_eq!(bare_id, "mio_icif:wiring/cable/block_tin_cable");
    assert_eq!(insulated_id, "mio_icif:wiring/cable/block_tin_cable_1");
    assert_eq!(batbox_id, "mio_icif:wiring/block_bat_box");

    assert_eq!(bare.conductor_loss, 200);
    assert_eq!(bare.limits.fuse, Some(33));
    assert_eq!(bare.cable_rating, 32);
    assert_eq!(bare.insulation_layers, 0);
    assert!(!bare.measured_blast);
    assert_eq!(bare.role, NodeRole::Plain);

    assert_eq!(insulated.conductor_loss, 200);
    assert_eq!(insulated.limits.fuse, Some(33));
    assert_eq!(insulated.insulation_layers, 1);
    assert!(insulated.measured_blast);

    assert_eq!(batbox, NodeProfile::ENDPOINT);

    // 三种方块登记得进同一张表，绝缘线的裸线对应关系也登记得上。
    let mut nodes = NodeRegistry::new();
    for (block, profile) in node_profiles() {
        nodes.register(block, profile).unwrap();
    }
    let (bare, insulated) = (
        nodes.by_name(bare_id).unwrap(),
        nodes.by_name(insulated_id).unwrap(),
    );
    nodes.set_bare_counterpart(insulated, bare).unwrap();
    assert_eq!(nodes.bare_counterpart(insulated), Some(bare));
}

// 方块声明：三种方块、id 和 Java 的注册名相同（Java: mio_icif_blocks）。
#[test]
fn the_three_blocks_are_declared() {
    let mut declared = Vec::new();
    let mut event = BlocksEvent {
        blocks: &mut declared,
    };
    blocks(&mut event);
    let ids: Vec<&str> = declared.iter().map(|block| block.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "mio_icif:wiring/cable/block_tin_cable",
            "mio_icif:wiring/cable/block_tin_cable_1",
            "mio_icif:wiring/block_bat_box",
        ]
    );
}
