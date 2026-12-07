//! `powder_elc.rs` 的测试。期望值来自 Java `mio_icif_powder_elc` 的源码和
//! `data/mio_icif/recipe/powder/` 里的配方文件。

use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemKey};

use super::*;
use crate::recipe::consts::{DEFAULT_ENERGY_PER_TICK, NO_PROCESSING_TIME};
use crate::recipe::powder::PowderFields;

const BONE: &str = "minecraft:bone";
const BONE_MEAL: &str = "minecraft:bone_meal";
const SHORT_GRASS: &str = "minecraft:short_grass";

fn keys() -> [ItemKey; 3] {
    let mut host = FakeHost::new();
    let names = [BONE, BONE_MEAL, SHORT_GRASS].map(|id| Identifier::parse(id).unwrap());
    host.registries.resolve_items(names.clone()).unwrap();
    names.map(|name| host.item_key(&name).unwrap())
}

/// `count` 个输入换 `out` 个骨粉的配方。
fn recipe(count: i32, bone_meal: ItemKey, out: u32) -> PowderRecipe {
    PowderRecipe {
        id: "mio_icif:powder/test".to_owned(),
        fields: PowderFields {
            count,
            processing_time: NO_PROCESSING_TIME,
            energy_per_tick: DEFAULT_ENERGY_PER_TICK,
        },
        result: ItemStack::new(bone_meal, out).unwrap(),
    }
}

// Java: LAYOUT = input(1).battery().output(1).upgrade(4)：输入 0、电池 1、输出 2、升级 3–6。
#[test]
fn the_slots_are_laid_out_like_java() {
    let layout = layout();
    assert_eq!(layout.total_slots(), 7);
    assert_eq!(layout.slot_type(0), Some(SlotType::Input));
    assert_eq!(layout.slot_type(1), Some(SlotType::Battery));
    assert_eq!(layout.slot_type(2), Some(SlotType::Output));
    assert_eq!(layout.upgrade_slots().collect::<Vec<_>>(), [3, 4, 5, 6]);
}

// Java: canWork：输出槽空着可以；同一种物品（isSameItem，不比组件）并且 count + 产物个数 ≤ 上限可以。
#[test]
fn the_output_must_have_room() {
    let [bone, bone_meal, _] = keys();
    let four = ItemStack::new(bone_meal, 4).unwrap();
    assert!(output_fits(None, &four, 64));
    let sixty = ItemStack::new(bone_meal, 60).unwrap();
    assert!(output_fits(Some(&sixty), &four, 64));
    let sixty_one = ItemStack::new(bone_meal, 61).unwrap();
    assert!(!output_fits(Some(&sixty_one), &four, 64));
    assert!(!output_fits(Some(&ItemStack::of(bone)), &four, 64));
}

// Java: finishCrushing：空的输出槽放一份产物（骨头 → 4 个骨粉），否则加；输入扣配方要的个数，
//   扣光了槽变空。
#[test]
fn finishing_moves_the_items() {
    let [bone, bone_meal, grass] = keys();
    let bone_to_meal = recipe(1, bone_meal, 4);
    let mut items = vec![None; 7];
    items[0] = Some(ItemStack::new(bone, 2).unwrap());
    assert!(finish_with(&bone_to_meal, &mut items));
    assert_eq!(items[0].as_ref().map(ItemStack::count), Some(1));
    assert_eq!(items[2].as_ref().map(ItemStack::count), Some(4));
    assert!(finish_with(&bone_to_meal, &mut items));
    assert!(items[0].is_none());
    let output = items[2].as_ref().unwrap();
    assert_eq!((output.item(), output.count()), (bone_meal, 8));
    // 一次吃 8 根草的配方。
    let grass_recipe = recipe(8, bone_meal, 1);
    items[0] = Some(ItemStack::new(grass, 10).unwrap());
    assert!(finish_with(&grass_recipe, &mut items));
    assert_eq!(items[0].as_ref().map(ItemStack::count), Some(2));
    assert_eq!(items[2].as_ref().map(ItemStack::count), Some(9));
}

// Java: getProcessingCapacity = 600 + MAX_OPERATION_ENERGY 1200；没有输入时 processCost = 300 tick × 2 EU/t。
//   一台新放下的打粉机：缓冲 1800 EU，空的，不在工作。
#[test]
fn a_new_macerator_buffers_1800_eu() {
    assert_eq!(Macerator.buffer_rule(), BufferRule::MaxOperation(1200));
    let machine = StandardMachine::with_buffer(POWDER_ELC, Macerator.buffer_rule());
    assert_eq!(machine.energy.storage.capacity(), 1800);
    let cost = Macerator.process_cost(&FakeHost::new(), &[None, None, None]);
    assert_eq!((cost.energy(), cost.ticks()), (600, 300));
}

// FakeHost 上配方表是空的：什么都不能磨，输入槽什么都不收。
#[test]
fn without_recipes_nothing_is_accepted() {
    let [bone, ..] = keys();
    let host = FakeHost::new();
    let items = [Some(ItemStack::of(bone)), None, None];
    assert!(!Macerator.can_work(&host, &items));
    assert!(!MaceratorRules.is_valid_for_slot(
        &HostCx(&host),
        0,
        &ItemStack::of(bone),
        SlotType::Input
    ));
}
