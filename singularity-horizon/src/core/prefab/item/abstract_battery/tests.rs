//! 从 `abstract_battery.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use super::testing::Pile;
use super::*;

// Java: common/item/normal/mio_icif_normal.java 的注册
//   `new mio_icif_bat(props, maxEnergy, initialEnergy, texture, chargeRate[, maxStackSize[, emptyStackSize]])`。
/// `normal/item_bat_lev0`：10000 EU，100 EU/t，堆叠 16。
const BAT: BatterySpec = BatterySpec::stacking(10_000, 10_000, 100, 16);
/// `normal/item_advchargebat_lev0`：400000 EU，1024 EU/t，不可堆叠。
const ADV_CHARGE_BAT: BatterySpec = BatterySpec::single(400_000, 400_000, 1024);
/// `normal/item_crystal_lev0`：1000000 EU，2048 EU/t，堆叠 16。
const CRYSTAL: BatterySpec = BatterySpec::stacking(1_000_000, 1_000_000, 2048, 16);
/// `normal/item_lapotron_crystal_lev0`：10000000 EU，8192 EU/t，堆叠 16。
const LAPOTRON: BatterySpec = BatterySpec::stacking(10_000_000, 10_000_000, 8192, 16);
/// `normal/item_super_lapotron_crystal`：1 亿 EU，8192 EU/t，本身堆叠 1，空的时候 16。
const SUPER_LAPOTRON: BatterySpec =
    BatterySpec::stacking_when_empty(100_000_000, 100_000_000, 8192, 1, 16);

/// Java GameTest 里的 `Round1103GameTests.CRYSTALS`。
const CRYSTALS: [BatterySpec; 3] = [CRYSTAL, LAPOTRON, SUPER_LAPOTRON];

/// Java GameTest: `Round1103GameTests.empty(path)`：`setEnergy(s, 0)`（超级兰波顿晶体默认是满的）。
fn empty(spec: &BatterySpec) -> Pile {
    let mut pile = Pile::fresh(spec);
    spec.set_energy(&mut pile, 0);
    pile
}

// Java: mio_icif_normal.java 里每种电池的充电速率（“按等级”的那张表）和堆叠参数；
//   AbstractBattery 构造函数：stackable = maxStackSize > 1，
//   emptyStackSize = clamp(max(maxStackSize, emptyStackSize), 1, 99)。
#[test]
fn specs_follow_the_java_registrations() {
    // (maxEnergy, chargeRate, maxStackSize, emptyStackSize)，emptyStackSize 省略时等于 maxStackSize。
    let registered: [(&str, i64, i64, i32, i32); 12] = [
        ("normal/item_bat_lev0", 10_000, 100, 16, 16),
        ("normal/item_chargebat_lev0", 40_000, 128, 1, 1),
        ("normal/item_advbat_lev0", 100_000, 256, 16, 16),
        ("normal/item_advchargebat_lev0", 400_000, 1024, 1, 1),
        ("normal/item_crystal_lev0", 1_000_000, 2048, 16, 16),
        ("normal/item_crystal_chargebat_lev0", 4_000_000, 8192, 1, 1),
        (
            "normal/item_lapotron_crystal_lev0",
            10_000_000,
            8192,
            16,
            16,
        ),
        (
            "normal/item_lamacrystal_chargebat_lev0",
            40_000_000,
            32_768,
            1,
            1,
        ),
        (
            "normal/item_super_lapotron_crystal",
            100_000_000,
            8192,
            1,
            16,
        ),
        (
            "normal/item_charging_super_lapotron_crystal",
            400_000_000,
            8192,
            1,
            1,
        ),
        ("normal/item_lithium_battery", 50_000, 128, 16, 16),
        ("normal/item_adv_lithium_battery", 200_000, 128, 16, 16),
    ];
    for (id, max, rate, stack, empty_stack) in registered {
        // 这些注册的 initialEnergy 都等于 maxEnergy。
        let spec = BatterySpec::stacking_when_empty(max, max, rate, stack, empty_stack);
        assert_eq!(spec.max_energy(), max, "{id}");
        assert_eq!(spec.charge_rate(), rate, "{id}");
        assert_eq!(spec.is_stackable(), stack > 1, "{id}");
        assert_eq!(spec.empty_stack_size(), empty_stack as u32, "{id}");
        assert_eq!(spec.item_max_stack_size(), stack as u32, "{id}");
        // 不可堆叠的：默认组件带着初始电量（这里是满的）；可堆叠的没有默认组件。
        let default = (stack == 1).then_some(BatteryEnergy::new(max, max));
        assert_eq!(spec.default_energy(), default, "{id}");
        assert!(spec.provides_energy(), "{id}");
    }
}

// Java: AbstractBattery 构造函数和 buildProperties 的夹取（按源码手算）：
//   maxEnergy 为负 → 0；initialEnergy 夹到 0..=max(0, maxEnergy)，默认组件的第二个值是没夹过的
//   maxEnergy；emptyStackSize 至少是 maxStackSize，夹到 1..=99。
#[test]
fn constructor_clamps_like_java() {
    let negative = BatterySpec::single(-5, 100, 32);
    assert_eq!(negative.max_energy(), 0);
    assert_eq!(negative.default_energy(), Some(BatteryEnergy::new(0, -5)));

    let over = BatterySpec::single(1000, 5000, 32);
    assert_eq!(over.default_energy(), Some(BatteryEnergy::new(1000, 1000)));
    let under = BatterySpec::single(1000, -1, 32);
    assert_eq!(under.default_energy(), Some(BatteryEnergy::new(0, 1000)));

    assert_eq!(
        BatterySpec::stacking_when_empty(1, 1, 1, 16, 4).empty_stack_size(),
        16
    );
    assert_eq!(
        BatterySpec::stacking_when_empty(1, 1, 1, 1, 200).empty_stack_size(),
        99
    );
    assert_eq!(
        BatterySpec::stacking_when_empty(1, 1, 1, 0, 0).empty_stack_size(),
        1
    );
    assert!(!BatterySpec::stacking_when_empty(1, 1, 1, 0, 0).is_stackable());
    assert_eq!(
        BatterySpec::stacking_when_empty(1, 1, 1, 0, 0).item_max_stack_size(),
        1
    );
}

// Java GameTest: Round1103GameTests.emptyCrystalsStackChargedOnesDoNot
#[test]
fn empty_crystals_stack_charged_ones_do_not() {
    for spec in &CRYSTALS {
        let (a, b) = (empty(spec), empty(spec));
        // "empty crystals do not stack"
        assert!(a.same_components(&b));
        assert_eq!(spec.max_stack_size(&a), 16);
        // "a crafted crystal differs from an empty one"
        let mut crafted = empty(spec);
        spec.on_crafted(&mut crafted);
        assert!(a.same_components(&crafted));
        // "the creative crystal differs"
        let mut creative = Pile::fresh(spec);
        spec.make_default_instance(&mut creative);
        assert!(a.same_components(&creative));

        // "a charged crystal stacks"
        let mut charged = empty(spec);
        spec.set_energy(&mut charged, 1000);
        assert_eq!(spec.energy(&charged), 1000);
        assert_eq!(spec.max_stack_size(&charged), 1);
        // "two equal charged crystals could merge"
        let copy = charged.clone();
        assert!(charged.same_components(&copy));
        assert_eq!(spec.max_stack_size(&copy), 1);
        // "a discharged crystal does not stack with an empty one"
        spec.set_energy(&mut charged, 0);
        assert!(a.same_components(&charged));
        assert_eq!(spec.max_stack_size(&charged), 16);

        // "a saved empty stack changed"：存读（这里是整理）之后还是同一种空电池。
        let mut loaded = a.clone().with_count(5);
        spec.verify_components_after_load(&mut loaded);
        assert_eq!(loaded.count, 5);
        assert!(a.same_components(&loaded));
    }

    // "an old empty crystal still differs"：0.1.10.2 的存档给合成出来的、放完电的晶体写了显式
    // 的 0 电量；读档后是一个普通的空晶体。（Java 只测了能量水晶和兰波顿水晶。）
    for spec in [&CRYSTAL, &LAPOTRON] {
        let mut old = Pile::fresh(spec);
        old.own = Some(BatteryEnergy::new(0, spec.max_energy()));
        spec.verify_components_after_load(&mut old);
        assert!(old.same_components(&empty(spec)));
    }

    // "a full super lapotron crystal lost charge or stacks"：默认组件是满的，存读后还是满的、不堆叠。
    let mut full = Pile::fresh(&SUPER_LAPOTRON);
    SUPER_LAPOTRON.verify_components_after_load(&mut full);
    assert_eq!(SUPER_LAPOTRON.energy(&full), SUPER_LAPOTRON.max_energy());
    assert_eq!(SUPER_LAPOTRON.max_stack_size(&full), 1);
}

// Java GameTest: Round1103GameTests.aStackIsNeverChargedAsOne（电池本身的三条断言；
//   "a stack exposes FE storage" 在 battery_fe_capability.rs，充电槽的部分属于储能方块）。
#[test]
fn a_stack_is_never_charged_as_one() {
    for spec in &CRYSTALS {
        let mut stack = empty(spec).with_count(4);
        // "addEnergy charged a stack"
        assert_eq!(spec.add_energy(&mut stack, 1000), 0);
        // "setEnergy charged a stack of 4"
        spec.set_energy(&mut stack, 1000);
        assert_eq!(spec.energy(&stack), 0);
        assert_eq!(spec.extract_energy(&mut stack, 1), 0);
    }
}

// Java: addEnergy / extractEnergy / isFull / isEmpty（按源码手算，容量 10000 的普通电池）。
#[test]
fn charging_and_discharging_stop_at_the_ends() {
    let mut battery = Pile::fresh(&BAT);
    assert!(BAT.is_empty(&battery) && !BAT.is_full(&battery));
    assert_eq!(BAT.add_energy(&mut battery, 0), 0);
    assert_eq!(BAT.add_energy(&mut battery, -5), 0);
    assert_eq!(BAT.add_energy(&mut battery, 6000), 6000);
    assert_eq!(battery.own, Some(BatteryEnergy::new(6000, 10_000)));
    assert_eq!(BAT.add_energy(&mut battery, 6000), 4000);
    assert!(BAT.is_full(&battery) && !BAT.is_damaged(&battery));
    assert_eq!(BAT.add_energy(&mut battery, 1), 0);

    assert_eq!(BAT.extract_energy(&mut battery, 2500), 2500);
    assert_eq!(BAT.energy(&battery), 7500);
    assert!(BAT.is_damaged(&battery));
    assert_eq!(BAT.durability_percent(&battery), 0.75);
    assert_eq!(BAT.extract_energy(&mut battery, 99_999), 7500);
    assert_eq!(BAT.extract_energy(&mut battery, 1), 0);
    // 放完电的可堆叠电池不带电量组件，和新的相同。
    assert!(battery.same_components(&Pile::fresh(&BAT)));

    // setEnergy 夹到 0..=max。
    BAT.set_energy(&mut battery, 50_000);
    assert_eq!(BAT.energy(&battery), 10_000);
    BAT.set_energy(&mut battery, -1);
    assert_eq!(BAT.energy(&battery), 0);
}

// Java: 不可堆叠电池的默认组件带着初始电量；`stack.set` 写回默认值时这一堆不再带自己的值；
//   放到 0 时写的是显式的 `{0, max}`（只有可堆叠的才去掉组件）。
#[test]
fn a_single_battery_keeps_its_charge_in_the_default_component() {
    let mut battery = Pile::fresh(&ADV_CHARGE_BAT);
    assert_eq!(ADV_CHARGE_BAT.energy(&battery), 400_000);
    assert_eq!(ADV_CHARGE_BAT.extract_energy(&mut battery, 1024), 1024);
    assert_eq!(battery.own, Some(BatteryEnergy::new(398_976, 400_000)));
    assert_eq!(ADV_CHARGE_BAT.add_energy(&mut battery, 5000), 1024);
    assert!(battery.same_components(&Pile::fresh(&ADV_CHARGE_BAT)));

    ADV_CHARGE_BAT.set_energy(&mut battery, 0);
    assert_eq!(battery.own, Some(BatteryEnergy::new(0, 400_000)));
    assert!(!battery.removed);
    // emptyStackSize 是 1：堆叠上限不看电量。
    assert_eq!(ADV_CHARGE_BAT.max_stack_size(&battery), 1);
    // 已经有电的合成结果不动；没电的写成 0。
    let mut crafted = Pile::fresh(&ADV_CHARGE_BAT);
    ADV_CHARGE_BAT.on_crafted(&mut crafted);
    assert_eq!(ADV_CHARGE_BAT.energy(&crafted), 400_000);
}

// Java: readLegacyEnergy / migrateLegacyEnergy / dropLegacyEnergyKey（按源码手算）：
//   可堆叠电池的旧电量在 CUSTOM_DATA 的 "energy" 键里，第一次用到时搬进组件并删掉这个键。
#[test]
fn legacy_custom_data_energy_migrates_once() {
    let mut old = Pile::fresh(&BAT);
    old.custom_energy = Some(4000);
    // 只读：读得到旧电量，不改这一堆。
    assert_eq!(BAT.energy(&old), 4000);
    assert_eq!(old.custom_energy, Some(4000));
    assert_eq!(BAT.max_stack_size(&old), 1);

    assert!(BAT.migrate_legacy(&mut old));
    assert_eq!(old.own, Some(BatteryEnergy::new(4000, 10_000)));
    assert_eq!(old.custom_energy, None);
    assert!(!BAT.migrate_legacy(&mut old));

    // 充放电会先搬迁：旧电量 4000，再充 100。
    let mut charging = Pile::fresh(&BAT);
    charging.custom_energy = Some(4000);
    assert_eq!(BAT.add_energy(&mut charging, 100), 100);
    assert_eq!(charging.own, Some(BatteryEnergy::new(4100, 10_000)));
    assert_eq!(charging.custom_energy, None);

    // 放到 0：组件去掉，旧键也没有了，电量不会“回来”。
    let mut draining = Pile::fresh(&BAT);
    draining.custom_energy = Some(4000);
    assert_eq!(BAT.extract_energy(&mut draining, 9999), 4000);
    assert!(draining.same_components(&Pile::fresh(&BAT)));
    assert_eq!(BAT.energy(&draining), 0);

    // 超过容量的旧电量夹到容量。
    let mut huge = Pile::fresh(&BAT);
    huge.custom_energy = Some(99_999);
    assert_eq!(BAT.energy(&huge), 10_000);
    assert!(BAT.migrate_legacy(&mut huge));
    assert_eq!(huge.own, Some(BatteryEnergy::new(10_000, 10_000)));

    // 0 或负的旧电量不搬迁，读出来是 0。
    let mut zero = Pile::fresh(&BAT);
    zero.custom_energy = Some(0);
    assert_eq!(BAT.energy(&zero), 0);
    assert!(!BAT.migrate_legacy(&mut zero));
    assert_eq!(zero.custom_energy, Some(0));
}

// Java: verifyComponentsAfterLoad（按源码手算）：只管可堆叠的电池；显式的 0 电量去掉；
//   已经有组件（搬迁过）或者不大于 0 的旧键删掉；还没搬迁的正电量旧键留着。
#[test]
fn loading_tidies_stale_data() {
    let mut stale = Pile::fresh(&BAT);
    stale.own = Some(BatteryEnergy::new(500, 10_000));
    stale.custom_energy = Some(4000);
    BAT.verify_components_after_load(&mut stale);
    assert_eq!(stale.own, Some(BatteryEnergy::new(500, 10_000)));
    assert_eq!(stale.custom_energy, None);

    let mut empty_key = Pile::fresh(&BAT);
    empty_key.custom_energy = Some(0);
    BAT.verify_components_after_load(&mut empty_key);
    assert!(empty_key.same_components(&Pile::fresh(&BAT)));

    let mut pending = Pile::fresh(&BAT);
    pending.custom_energy = Some(4000);
    BAT.verify_components_after_load(&mut pending);
    assert_eq!(pending.custom_energy, Some(4000));

    // 不可堆叠的不整理：显式的 0 留着。
    let mut single = Pile::fresh(&ADV_CHARGE_BAT);
    single.own = Some(BatteryEnergy::new(0, 400_000));
    single.custom_energy = Some(7);
    ADV_CHARGE_BAT.verify_components_after_load(&mut single);
    assert_eq!(single.own, Some(BatteryEnergy::new(0, 400_000)));
    assert_eq!(single.custom_energy, Some(7));
}

// Java: readLegacyEnergy 的不可堆叠分支（按源码手算）：没有电量组件时（默认组件被去掉）
//   电量 = maxEnergy - max(0, damage)，大于 0 就搬进组件。
#[test]
fn a_single_battery_without_the_component_reads_its_durability() {
    let mut worn = Pile::fresh(&ADV_CHARGE_BAT);
    worn.removed = true;
    worn.damage = 100_000;
    assert_eq!(ADV_CHARGE_BAT.energy(&worn), 300_000);
    assert!(ADV_CHARGE_BAT.migrate_legacy(&mut worn));
    assert_eq!(worn.own, Some(BatteryEnergy::new(300_000, 400_000)));
    assert!(!worn.removed);

    let mut spent = Pile::fresh(&ADV_CHARGE_BAT);
    spent.removed = true;
    spent.damage = 400_000;
    assert_eq!(ADV_CHARGE_BAT.energy(&spent), 0);
    assert!(!ADV_CHARGE_BAT.migrate_legacy(&mut spent));
    assert!(spent.removed);
}

// Java: getBarWidth = round(13.0 * energy / max)；getBarColor = round(255 * (1 - ratio)) << 16
//   | round(255 * ratio) << 8（按源码手算）。
#[test]
fn the_bar_goes_from_red_to_green() {
    let mut battery = Pile::fresh(&BAT);
    assert_eq!(BAT.bar_width(&battery), 0);
    assert_eq!(BAT.bar_color(&battery), 0xFF_00_00);

    BAT.set_energy(&mut battery, 10_000);
    assert_eq!(BAT.bar_width(&battery), 13);
    assert_eq!(BAT.bar_color(&battery), 0x00_FF_00);

    // 13 * 0.5 = 6.5 → 7；255 * 0.5 = 127.5 → 128（两边都是）。
    BAT.set_energy(&mut battery, 5000);
    assert_eq!(BAT.bar_width(&battery), 7);
    assert_eq!(BAT.bar_color(&battery), 0x80_80_00);

    // 13 * 0.25 = 3.25 → 3；255 * 0.75 = 191.25 → 191，255 * 0.25 = 63.75 → 64。
    BAT.set_energy(&mut battery, 2500);
    assert_eq!(BAT.bar_width(&battery), 3);
    assert_eq!(BAT.bar_color(&battery), 0xBF_40_00);

    // 容量为 0 的电池：宽度 0，全红。
    let none = BatterySpec::single(0, 0, 1);
    let pile = Pile::fresh(&none);
    assert_eq!(none.bar_width(&pile), 0);
    assert_eq!(none.bar_color(&pile), 0xFF_00_00);
}

// Java: AbstractBattery.formatEu = String.format(Locale.ROOT, "%,d", eu)
//   （源码注释里的例子：400,000,000）。
#[test]
fn eu_amounts_group_their_digits() {
    assert_eq!(format_eu(400_000_000), "400,000,000");
    assert_eq!(format_eu(0), "0");
    assert_eq!(format_eu(999), "999");
    assert_eq!(format_eu(1000), "1,000");
    assert_eq!(format_eu(10_000), "10,000");
    assert_eq!(format_eu(-1_234_567), "-1,234,567");
    assert_eq!(format_eu(i64::MAX), "9,223,372,036,854,775,807");
}
