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
        (macerator_id, macerator),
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
    // Java: ENDPOINTS 含 `producer/block_powder_elc`。
    assert_eq!(macerator_id, "mio_icif:producer/block_powder_elc");
    assert_eq!(macerator, NodeProfile::ENDPOINT);

    // 四种方块登记得进同一张表，绝缘线的裸线对应关系也登记得上。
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

// 方块声明：四种方块、id 和 Java 的注册名相同（Java: mio_icif_blocks）。
#[test]
fn the_code_blocks_are_declared() {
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
            "mio_icif:producer/block_powder_elc",
        ]
    );
}

// Java: mio_icif_powder_elc：7 个槽；getSlotsForDirection 每个面都是 {0, 1, 2}；
//   getInputSlots {0}、getOutputSlots {2}；没有原版界面（界面在 3.4）。
#[test]
fn the_macerator_container_matches_java() {
    let container = powder_elc_container();
    assert_eq!(container.slots, 7);
    for face in &container.faces {
        assert_eq!(face, &[0, 1, 2]);
    }
    assert_eq!(container.inputs, [0]);
    assert_eq!(container.outputs, [2]);
    assert_eq!(container.menu, None);
}

// 2026-12-05 第一次进游戏：Horizon 读到没登记的配方类型会整个崩溃。这条测试盯着
// `data/` 下所有配方文件的 `type`：本模组命名空间的每一种都要在 `recipe_types::RECIPE_TYPES` 里。
#[test]
fn every_mod_recipe_type_in_data_is_registered() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "json")
                && path.components().any(|c| c.as_os_str() == "recipe")
            {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"),
        &mut files,
    );
    assert!(files.len() > 1000, "配方文件太少：{}", files.len());
    let mut missing = std::collections::BTreeSet::new();
    let mut used = std::collections::BTreeSet::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        // 只看顶层的 "type"：配方 JSON 的第一个键就是它（carry 写出的文件都是这样）；
        // 嵌套的 "type"（流体单元、充电物品）不算配方类型。
        let Some(start) = text.find("\"type\"") else {
            continue;
        };
        let rest = &text[start + 6..];
        let Some(open) = rest.find('"') else { continue };
        let rest = &rest[open + 1..];
        let Some(close) = rest.find('"') else {
            continue;
        };
        let kind = &rest[..close];
        if kind.starts_with("mio_icif:") {
            used.insert(kind.to_owned());
            if !super::recipe_types::RECIPE_TYPES.contains(&kind) {
                missing.insert(kind.to_owned());
            }
        }
    }
    assert!(missing.is_empty(), "没登记的配方类型：{missing:?}");
    let listed: std::collections::BTreeSet<String> = super::recipe_types::RECIPE_TYPES
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert_eq!(used, listed, "名单里有 data/ 用不到的类型");
}
