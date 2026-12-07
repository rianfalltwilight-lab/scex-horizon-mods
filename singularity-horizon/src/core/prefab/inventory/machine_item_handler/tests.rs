//! 从 `machine_item_handler.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use super::testing::{Pile, Rules, stack};
use super::*;

fn handler(layout: SlotLayout) -> MachineItemHandler {
    MachineItemHandler::new(layout)
}

/// 输入 0、输出 1、电池 2、升级 3。
fn machine() -> MachineItemHandler {
    handler(
        SlotLayout::builder()
            .input(1)
            .output(1)
            .battery()
            .upgrade(1)
            .build(),
    )
}

// Java: isItemValid 的 INPUT 分支：不收电池、不收升级，其余问校验器（没有校验器就收）。
//   isBattery = ItemAPI.isBattery || EmergencyChargePolicy.applies || FeMachineBridge.dischargeable。
#[test]
fn input_slots_refuse_batteries_and_upgrades() {
    let (machine, rules) = (machine(), Rules::default());
    let valid = |item| machine.is_item_valid(&rules, &(), 0, &stack(item, 1));
    assert!(valid("cobblestone"));
    assert!(!valid("battery"));
    assert!(!valid("redstone"));
    assert!(!valid("fe_battery"));
    assert!(!valid("overclocker_upgrade"));
}

// Java: isItemValid：OUTPUT 恒为 false；BATTERY = isBattery；
//   UPGRADE = isUpgrade && validator.acceptsUpgrade；越界的槽位是 false。
// Java GameTest: LaserTowerGameTests（"Dirt is not an upgrade"、"Overclocker must fit the bay"）。
#[test]
fn output_battery_and_upgrade_slots() {
    let (machine, rules) = (machine(), Rules::default());
    let valid = |slot, item| machine.is_item_valid(&rules, &(), slot, &stack(item, 1));
    assert!(!valid(1, "cobblestone"));
    assert!(!valid(1, "battery"));

    assert!(valid(2, "battery"));
    assert!(valid(2, "redstone"));
    assert!(valid(2, "fe_battery"));
    assert!(!valid(2, "cobblestone"));

    assert!(valid(3, "overclocker_upgrade"));
    assert!(!valid(3, "dirt"));
    assert!(!valid(3, "battery"));

    assert!(!valid(4, "cobblestone"));
}

// Java GameTest: CoolantInjectorGameTests（"pulling upgrade refused" / "overclocker accepted"）、
//   Round11536GameTests.onlySuitableUpgrades：升级槽只收机器认的升级（`acceptsUpgrade`）。
#[test]
fn a_machine_can_narrow_its_upgrades() {
    let machine = machine();
    let rules = Rules {
        upgrades_accepted: Some("pulling_upgrade"),
        ..Rules::default()
    };
    assert!(machine.is_item_valid(&rules, &(), 3, &stack("pulling_upgrade", 1)));
    assert!(!machine.is_item_valid(&rules, &(), 3, &stack("overclocker_upgrade", 1)));
}

// Java: isItemValid 的 REACTOR / RTG_PELLET / TURBINE 分支走 SlotItemPredicates；
//   FLUID_INPUT、FLUID_OUTPUT、EXTRA 和其余类型只问校验器。
#[test]
fn typed_slots_use_their_predicates() {
    let machine = handler(
        SlotLayout::builder()
            .reactor(1)
            .rtg_pellet()
            .turbine()
            .fluid_input(1)
            .extra(1)
            .fuel()
            .build(),
    );
    let rules = Rules {
        extra: Some("resin"),
        ..Rules::default()
    };
    let valid = |slot, item| machine.is_item_valid(&rules, &(), slot, &stack(item, 1));
    assert!(valid(0, "uranium_rod") && !valid(0, "rtg_pellet"));
    assert!(valid(1, "rtg_pellet") && !valid(1, "turbine"));
    assert!(valid(2, "turbine") && !valid(2, "uranium_rod"));
    // 流体槽：校验器说了算，电池也行（Java 的这个分支不查 isBattery）。
    assert!(valid(3, "bucket") && valid(3, "battery"));
    assert!(valid(4, "resin") && !valid(4, "dirt"));
    assert!(valid(5, "coal"));
}

// Java: getSlotLimit：REACTOR、RTG_PELLET、HEAT_CONDUCTOR、TURBINE、COIL、SCANNER、MEMORY、TOOL 是 1；
//   UPGRADE 和其余是 64；越界是 0。
// Java GameTest: ResinCollectorGameTests…（EXTRA 槽 `getSlotLimit(0) == 64`）。
#[test]
fn slot_limits_by_type() {
    let machine = handler(
        SlotLayout::builder()
            .reactor(1)
            .rtg_pellet()
            .heat_conductor()
            .turbine()
            .coil()
            .scanner()
            .memory()
            .tool()
            .upgrade(1)
            .extra(1)
            .input(1)
            .output(1)
            .build(),
    );
    let rules = Rules::default();
    let limit = |slot| machine.slot_limit(&rules, &(), slot, None::<&Pile>);
    for slot in 0..8 {
        assert_eq!(limit(slot), 1, "slot {slot}");
    }
    for slot in 8..12 {
        assert_eq!(limit(slot), 64, "slot {slot}");
    }
    assert_eq!(limit(12), 0);
}

// Java: getSlotLimit 的 BATTERY 分支：`EmergencyChargePolicy.stackLimitFor(getStackInSlot(slot), 1)`
//   = 槽里放着应急燃料时是 stackLimit（默认 64），否则是 1。看的是槽里现在的物品。
#[test]
fn the_battery_slot_limit_depends_on_what_it_holds() {
    let (machine, rules) = (machine(), Rules::default());
    assert_eq!(machine.slot_limit(&rules, &(), 2, None::<&Pile>), 1);
    assert_eq!(
        machine.slot_limit(&rules, &(), 2, Some(&stack("battery", 1))),
        1
    );
    assert_eq!(
        machine.slot_limit(&rules, &(), 2, Some(&stack("redstone", 1))),
        64
    );
}

// 上一条规则的后果（按 Java 源码手算）：往空的电池槽放 64 个红石，第一次只进 1 个
// （空槽的上限是 1），第二次槽里已经是红石，上限 64，再进 63 个。
#[test]
fn redstone_enters_an_empty_battery_slot_one_at_a_time_first() {
    let (machine, rules) = (machine(), Rules::default());
    let mut slot = None;
    let rest = machine.insert_into(&rules, &(), 2, &mut slot, stack("redstone", 64), false);
    assert_eq!(rest, Some(stack("redstone", 63)));
    assert_eq!(slot, Some(stack("redstone", 1)));
    let rest = machine.insert_into(&rules, &(), 2, &mut slot, stack("redstone", 63), false);
    assert_eq!(rest, None);
    assert_eq!(slot, Some(stack("redstone", 64)));
    // 满了。
    let rest = machine.insert_into(&rules, &(), 2, &mut slot, stack("redstone", 1), false);
    assert_eq!(rest, Some(stack("redstone", 1)));
}

// Java GameTest: ResinCollectorGameTests.extraSlotRejectsOtherItemsSimulatesAndSurvivesSaveLoad
//   （一个 EXTRA 槽，校验器只收树脂）。
#[test]
fn the_resin_collector_slot() {
    let machine = handler(SlotLayout::builder().extra(1).build());
    let rules = Rules {
        extra: Some("resin"),
        ..Rules::default()
    };
    let mut stacks = vec![None];
    // "Wrong inventory size or capacity"
    assert_eq!(machine.slots(), 1);
    assert_eq!(machine.slot_limit(&rules, &(), 0, None::<&Pile>), 64);
    // "Non-resin item was accepted"：退回 3 个。
    let rest = machine.insert_item(&rules, &(), &mut stacks, 0, stack("dirt", 3), false);
    assert_eq!(rest, Some(stack("dirt", 3)));
    // "Simulation changed storage"
    let rest = machine.insert_item(&rules, &(), &mut stacks, 0, stack("resin", 20), true);
    assert_eq!(rest, None);
    assert_eq!(stacks[0], None);
    let rest = machine.insert_item(&rules, &(), &mut stacks, 0, stack("resin", 20), false);
    assert_eq!(rest, None);
    // "Simulated extraction changed storage"
    let out = machine.extract_item(&rules, &(), &mut stacks, 0, 5, true);
    assert_eq!(out, Some(stack("resin", 5)));
    assert_eq!(stacks[0], Some(stack("resin", 20)));
    // "Real extraction lost or duplicated resin"
    let out = machine.extract_item(&rules, &(), &mut stacks, 0, 5, false);
    assert_eq!(out, Some(stack("resin", 5)));
    assert_eq!(stacks[0], Some(stack("resin", 15)));
}

// NeoForge ItemStackHandler.insertItem（见文件开头的说明）：上限 = min(槽位上限, 物品的堆叠上限)；
//   槽里有东西时物品和组件都要相同，上限减去已有的个数；放不下的部分退回。
#[test]
fn insert_merges_up_to_the_limit() {
    let (machine, rules) = (machine(), Rules::default());
    let mut slot = Some(stack("cobblestone", 60));
    let rest = machine.insert_into(&rules, &(), 0, &mut slot, stack("cobblestone", 10), true);
    assert_eq!(rest, Some(stack("cobblestone", 6)));
    assert_eq!(slot, Some(stack("cobblestone", 60)));
    let rest = machine.insert_into(&rules, &(), 0, &mut slot, stack("cobblestone", 10), false);
    assert_eq!(rest, Some(stack("cobblestone", 6)));
    assert_eq!(slot, Some(stack("cobblestone", 64)));

    // 别的物品、组件不同的同种物品：原样退回。
    let rest = machine.insert_into(&rules, &(), 0, &mut slot, stack("stone", 1), false);
    assert_eq!(rest, Some(stack("stone", 1)));
    let tagged = Pile {
        tag: 1,
        ..stack("cobblestone", 1)
    };
    let mut partial = Some(stack("cobblestone", 1));
    let rest = machine.insert_into(&rules, &(), 0, &mut partial, tagged.clone(), false);
    assert_eq!(rest, Some(tagged));

    // 物品自己的堆叠上限更小时按它算：末影珍珠 16。
    let mut pearls = None;
    let rest = machine.insert_into(&rules, &(), 0, &mut pearls, stack("ender_pearl", 20), false);
    assert_eq!(rest, Some(stack("ender_pearl", 4)));
    assert_eq!(pearls, Some(stack("ender_pearl", 16)));

    // 越界的槽位、输出槽：原样退回。Java: `if (!isValidSlotIndex(slot)) return stack;`
    let mut none = None;
    let rest = machine.insert_into(&rules, &(), 9, &mut none, stack("stone", 1), false);
    assert_eq!((rest, none.clone()), (Some(stack("stone", 1)), None));
    let rest = machine.insert_into(&rules, &(), 1, &mut none, stack("stone", 1), false);
    assert_eq!((rest, none), (Some(stack("stone", 1)), None));
}

// NeoForge ItemStackHandler.extractItem（见文件开头的说明）：取出量 = min(amount, 物品的堆叠上限)；
//   不够时全取走、槽变空；amount 是 0、槽是空的、越界时什么都取不出。
//   取出不看槽位类型（输入槽也能取：机器自己消耗原料用的就是这个）。
#[test]
fn extract_takes_up_to_the_amount() {
    let (machine, rules) = (machine(), Rules::default());
    let mut slot = Some(stack("cobblestone", 10));
    assert_eq!(
        machine.extract_from(&rules, &(), 0, &mut slot, 0, false),
        None
    );
    assert_eq!(
        machine.extract_from(&rules, &(), 0, &mut slot, 4, false),
        Some(stack("cobblestone", 4))
    );
    assert_eq!(
        machine.extract_from(&rules, &(), 0, &mut slot, 99, true),
        Some(stack("cobblestone", 6))
    );
    assert_eq!(slot, Some(stack("cobblestone", 6)));
    assert_eq!(
        machine.extract_from(&rules, &(), 0, &mut slot, 99, false),
        Some(stack("cobblestone", 6))
    );
    assert_eq!(slot, None);
    assert_eq!(
        machine.extract_from(&rules, &(), 0, &mut slot, 1, false),
        None
    );
    let mut other = Some(stack("cobblestone", 1));
    assert_eq!(
        machine.extract_from(&rules, &(), 9, &mut other, 1, false),
        None
    );

    let mut stacks = vec![None, Some(stack("iron_dust", 2))];
    assert_eq!(
        machine.extract_item(&rules, &(), &mut stacks, 1, 1, false),
        Some(stack("iron_dust", 1))
    );
    assert_eq!(
        machine.extract_item(&rules, &(), &mut stacks, 7, 1, false),
        None
    );
}

// Java: canInsertFromSide：槽位类型必须是 allowedType，并且 isItemValid；
//   canExtractFromSide：槽位类型在 allowedTypes 里。
#[test]
fn side_helpers_filter_by_slot_type() {
    let (machine, rules) = (machine(), Rules::default());
    let cobble = stack("cobblestone", 1);
    assert!(machine.can_insert_from_side(&rules, &(), 0, &cobble, SlotType::Input));
    assert!(!machine.can_insert_from_side(&rules, &(), 0, &cobble, SlotType::Battery));
    assert!(!machine.can_insert_from_side(&rules, &(), 0, &stack("battery", 1), SlotType::Input));
    assert!(!machine.can_insert_from_side(&rules, &(), 9, &cobble, SlotType::Input));

    assert!(machine.can_extract_from_side(1, &[SlotType::Output]));
    assert!(machine.can_extract_from_side(2, &[SlotType::Output, SlotType::Battery]));
    assert!(!machine.can_extract_from_side(0, &[SlotType::Output]));
    assert!(!machine.can_extract_from_side(1, &[]));
    assert!(!machine.can_extract_from_side(9, &[SlotType::Output]));
}

// Java: scexCommitSlots：全部槽位的现状和 expected 相符（ItemStack.matches：物品、个数、组件）才替换；
//   长度不一致、槽位越界、槽位重复、任何一个不符都返回 false 且什么都不改。
#[test]
fn commit_slots_is_all_or_nothing() {
    let machine = machine();
    let start = vec![Some(stack("iron_ore", 3)), None, None, None];
    let mut stacks = start.clone();

    // 消耗 1 个矿、产出 2 个粉。
    assert!(machine.commit_slots(
        &mut stacks,
        &[0, 1],
        &[Some(stack("iron_ore", 3)), None],
        &[Some(stack("iron_ore", 2)), Some(stack("iron_dust", 2))],
    ));
    assert_eq!(
        stacks,
        [
            Some(stack("iron_ore", 2)),
            Some(stack("iron_dust", 2)),
            None,
            None
        ]
    );

    let committed = stacks.clone();
    let two = Some(stack("iron_ore", 2));
    let dust = Some(stack("iron_dust", 2));
    // 个数对不上（现在是 2 个矿，不是 3 个）。
    assert!(!machine.commit_slots(&mut stacks, &[0], &[Some(stack("iron_ore", 3))], &[None]));
    // 第二个槽对不上：第一个槽也不能动。
    assert!(!machine.commit_slots(&mut stacks, &[0, 1], &[two.clone(), None], &[None, None]));
    // 槽位重复。
    assert!(!machine.commit_slots(
        &mut stacks,
        &[0, 0],
        &[two.clone(), two.clone()],
        &[None, None]
    ));
    // 槽位越界、长度不一致。
    assert!(!machine.commit_slots(&mut stacks, &[4], &[None], &[None]));
    let one_expected = std::slice::from_ref(&two);
    assert!(!machine.commit_slots(&mut stacks, &[0, 1], one_expected, &[None, None]));
    assert!(!machine.commit_slots(&mut stacks, &[0], one_expected, &[]));
    assert_eq!(stacks, committed);
    // 组件不同也算对不上。
    let tagged = Some(Pile {
        tag: 1,
        ..stack("iron_dust", 2)
    });
    assert!(!machine.commit_slots(&mut stacks, &[1], &[tagged], &[None]));
    // 提交不查槽位规则：可以直接写输出槽。
    assert!(machine.commit_slots(&mut stacks, &[1], &[dust], &[None]));
    assert_eq!(stacks[1], None);
}

fn compound(entries: impl IntoIterator<Item = (&'static str, Tag)>) -> Compound {
    entries
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
}

fn encode(stack: &Pile) -> Option<Compound> {
    Some(compound([
        ("id", Tag::String(stack.item.into())),
        ("count", Tag::Int(stack.count as i32)),
    ]))
}

fn decode(tag: &Compound) -> Option<Pile> {
    let item = match tag.get(&"id".into())? {
        Tag::String(id) => id.to_string().ok()?,
        _ => return None,
    };
    let item = ["iron_ore", "iron_dust", "resin"]
        .into_iter()
        .find(|known| *known == item)?;
    Some(stack(item, nbt::get_int(tag, "count") as u32))
}

// Java: serializeNBT：`{Size: int, Items: [{Slot: int, Item: stack.save()}]}`，只列非空的槽。
// Java GameTest: ResinCollectorGameTests…（"Save/load lost resin"：存 20 个树脂，读回 20 个）。
#[test]
fn saves_in_the_java_layout_and_loads_back() {
    let machine = machine();
    let stacks = vec![
        Some(stack("iron_ore", 3)),
        None,
        None,
        Some(stack("resin", 20)),
    ];
    let saved = machine.save_stacks(&stacks, encode).unwrap();
    let item = |slot, id: &'static str, count| {
        Tag::Compound(compound([
            ("Slot", Tag::Int(slot)),
            (
                "Item",
                Tag::Compound(compound([
                    ("id", Tag::String(id.into())),
                    ("count", Tag::Int(count)),
                ])),
            ),
        ]))
    };
    assert_eq!(
        saved,
        compound([
            ("Size", Tag::Int(4)),
            (
                "Items",
                Tag::List(vec![item(0, "iron_ore", 3), item(3, "resin", 20)])
            ),
        ])
    );

    let mut restored = vec![Some(stack("iron_dust", 1)); 4];
    machine.load_stacks(&saved, &mut restored, decode);
    assert_eq!(restored, stacks);
}

// Java: deserializeNBT：先清空；`loadCount = Math.min(savedSize, getSlots())`；只放
//   `0 <= Slot < loadCount` 的项；物品解析失败的槽是空的；同一个槽后面的覆盖前面的。
#[test]
fn loading_follows_the_java_rules() {
    let machine = machine();
    let entry = |slot: Tag, id: &'static str| {
        Tag::Compound(compound([
            ("Slot", slot),
            (
                "Item",
                Tag::Compound(compound([
                    ("id", Tag::String(id.into())),
                    ("count", Tag::Int(1)),
                ])),
            ),
        ]))
    };
    let items = Tag::List(vec![
        entry(Tag::Int(0), "iron_ore"),
        entry(Tag::Int(1), "unknown_item"),
        entry(Tag::Int(2), "iron_dust"),
        entry(Tag::Int(-1), "resin"),
        entry(Tag::Int(9), "resin"),
        // 原版容器的写法是 byte；getInt 也读得出来。
        entry(Tag::Byte(3), "resin"),
        entry(Tag::Int(0), "iron_dust"),
    ]);

    // 存档比现在的物品栏大（Size 6 > 4 个槽）：读前 4 个槽。
    let mut stacks = vec![Some(stack("resin", 9)); 4];
    let tag = compound([("Size", Tag::Int(6)), ("Items", items.clone())]);
    machine.load_stacks(&tag, &mut stacks, decode);
    assert_eq!(
        stacks,
        [
            Some(stack("iron_dust", 1)),
            None,
            Some(stack("iron_dust", 1)),
            Some(stack("resin", 1)),
        ]
    );

    // 存档比现在的物品栏小（Size 2）：只读槽 0、1，其余清空。
    let mut stacks = vec![Some(stack("resin", 9)); 4];
    let tag = compound([("Size", Tag::Int(2)), ("Items", items.clone())]);
    machine.load_stacks(&tag, &mut stacks, decode);
    assert_eq!(stacks, [Some(stack("iron_dust", 1)), None, None, None]);

    // 没有 Size 键：getInt 给 0，什么都不读，全部清空。
    let mut stacks = vec![Some(stack("resin", 9)); 4];
    machine.load_stacks(&compound([("Items", items)]), &mut stacks, decode);
    assert_eq!(stacks, [None, None, None, None]);
}
