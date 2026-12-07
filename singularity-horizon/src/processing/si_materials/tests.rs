//! `si_materials.rs` 的测试。期望值来自 Java `SiMaterials` 的源码和
//! `data/mio_icif/si_materials/comminution.json`。

use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;

use super::*;

fn id(text: &str) -> Identifier {
    Identifier::parse(text).unwrap()
}

/// 本模组自带的文件（data/mio_icif/si_materials/comminution.json）：18 条，全部合法。
#[test]
fn the_mod_file_parses_completely() {
    let bytes = include_bytes!("../../../data/mio_icif/si_materials/comminution.json");
    let entries = parse_file(bytes).unwrap();
    assert_eq!(entries.len(), 18);
    assert_eq!(
        entries[0],
        RawEntry {
            tag: false,
            id: id("minecraft:glass"),
            work_index: 3.1
        }
    );
    let iron = entries
        .iter()
        .find(|entry| entry.id == id("c:ores/iron"))
        .unwrap();
    assert!(iron.tag);
    assert_eq!(iron.work_index, 12.7);
    let gravel = entries.last().unwrap();
    assert_eq!(
        (gravel.id.clone(), gravel.work_index),
        (id("c:gravels"), 25.2)
    );
}

// Java: SiMaterials.apply：没有 `entries` 数组的文件整个忽略；没有 work_index、不是有限正数、
//   物品和标签都没写的条目丢掉；`item` 和 `tag` 都写了时按物品；字符串形式的数字也收
//   （Gson `getAsDouble`）；`_comment` 等别的键不影响。
#[test]
fn bad_entries_are_dropped_one_by_one() {
    assert!(parse_file(b"{\"list\": []}").is_err());
    assert!(parse_file(b"not json").is_err());
    let bytes = br#"{"entries": [
        {"item": "minecraft:stone"},
        {"item": "minecraft:stone", "work_index": 0},
        {"item": "minecraft:stone", "work_index": -1},
        {"item": "minecraft:stone", "work_index": "soft"},
        {"work_index": 5},
        {"_comment": "set", "item": "minecraft:dirt", "tag": "c:dirts", "work_index": "4.5"},
        {"tag": "c:sands", "work_index": 2},
        3
    ]}"#;
    let entries = parse_file(bytes).unwrap();
    assert_eq!(
        entries,
        [
            RawEntry {
                tag: false,
                id: id("minecraft:dirt"),
                work_index: 4.5
            },
            RawEntry {
                tag: true,
                id: id("c:sands"),
                work_index: 2.0
            },
        ]
    );
}

// Java: resolve：物品条目优先于任何标签条目；标签条目之间从后往前找第一个含这种物品的（后加载的赢）；
//   没有条目时 workIndexOrDefault 给 12.7。
#[test]
fn items_beat_tags_and_later_tags_win() {
    let mut host = FakeHost::new();
    let names = ["minecraft:glass", "minecraft:iron_ore", "minecraft:bone"];
    host.registries.resolve_items(names.map(id)).unwrap();
    let [glass, ore, bone] = names.map(|name| host.item_key(&id(name)).unwrap());
    let entries = [
        RawEntry {
            tag: false,
            id: id("minecraft:glass"),
            work_index: 3.1,
        },
        RawEntry {
            tag: true,
            id: id("c:glass_blocks"),
            work_index: 9.0,
        },
        RawEntry {
            tag: true,
            id: id("c:ores/iron"),
            work_index: 12.7,
        },
        RawEntry {
            tag: true,
            id: id("pack:override"),
            work_index: 14.0,
        },
    ];
    let table = MaterialTable::resolve(
        &entries,
        |item| (item == &id("minecraft:glass")).then_some(glass),
        |tag| match tag.path() {
            "glass_blocks" => Some(vec![glass]),
            "ores/iron" => Some(vec![ore]),
            "override" => Some(vec![ore]),
            _ => None,
        },
    );
    assert_eq!(table.work_index(glass), Some(3.1));
    assert_eq!(table.work_index(ore), Some(14.0));
    assert_eq!(table.work_index(bone), None);
    assert_eq!(table.work_index_or_default(bone), 12.7);
}
