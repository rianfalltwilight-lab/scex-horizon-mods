//! 从 `battery_item.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{HostTransaction, Identifier};

use super::*;

const PLAYER: u128 = 7;
const SLOT: i32 = 0;

// Java: common/item/normal/mio_icif_normal.java
const BAT_ID: &str = "mio_icif:normal/item_bat_lev0";
/// `normal/item_bat_lev0`：10000 EU，100 EU/t，堆叠 16。
const BAT: BatterySpec = BatterySpec::stacking(10_000, 10_000, 100, 16);
const ADV_CHARGE_BAT_ID: &str = "mio_icif:normal/item_advchargebat_lev0";
/// `normal/item_advchargebat_lev0`：400000 EU，1024 EU/t，不可堆叠，默认满电。
const ADV_CHARGE_BAT: BatterySpec = BatterySpec::single(400_000, 400_000, 1024);

const PLACE: ItemPlace = ItemPlace::PlayerSlot {
    player: PLAYER,
    slot: SLOT,
};

/// 一个玩家，物品表里有两种电池（按 Java 的物品属性：堆叠上限和默认电量组件）。
fn world() -> FakeHost {
    let mut host = FakeHost::new();
    let ids = [BAT_ID, ADV_CHARGE_BAT_ID];
    host.registries
        .resolve_items(ids.map(|id| Identifier::parse(id).unwrap()))
        .unwrap();
    for (id, spec) in [(BAT_ID, BAT), (ADV_CHARGE_BAT_ID, ADV_CHARGE_BAT)] {
        host.registries.item_component(
            id,
            "minecraft:max_stack_size",
            Tag::Int(spec.item_max_stack_size() as i32),
        );
        if let Some(default) = spec.default_energy() {
            host.registries
                .item_component(id, ids::components::BATTERY_ENERGY, default.to_tag());
        }
    }
    host.join(PLAYER, 1);
    host
}

fn fresh(host: &FakeHost, id: &str, count: u32) -> ItemStack {
    let key = host.item_key(&Identifier::parse(id).unwrap()).unwrap();
    ItemStack::new(key, count).unwrap()
}

fn hold(host: &mut FakeHost, stack: ItemStack) {
    host.players
        .get_mut(PLAYER)
        .unwrap()
        .slots
        .insert(SLOT, stack);
}

fn held(host: &FakeHost) -> ItemStack {
    host.players.get(PLAYER).unwrap().slots[&SLOT].clone()
}

fn commit<T>(host: &mut FakeHost, f: impl FnOnce(&mut dyn ServerHost, &Transaction) -> T) -> T {
    let server: &mut dyn ServerHost = host;
    let done: Result<T, ()> = server.transaction(|host, tx| Ok(f(host, tx)));
    done.unwrap()
}

/// 在事务里跑再回滚：Java 的 `simulate = true`。
fn simulate<T>(host: &mut FakeHost, f: impl FnOnce(&mut dyn ServerHost, &Transaction) -> T) -> T {
    let server: &mut dyn ServerHost = host;
    let aborted: Result<(), T> = server.transaction(|host, tx| Err(f(host, tx)));
    aborted.unwrap_err()
}

// Java: AbstractBattery 的组件读写落在 Horizon 的物品堆上：
//   可堆叠电池充电后带 `{energy, maxEnergy}`，放完电不带任何组件（和新物品是同一堆）。
//   数值按 Java 规则手算（容量 10000 的普通电池）。
#[test]
fn a_stackable_battery_carries_its_charge_in_the_component() {
    let host = world();
    let mut battery = HostBatteryStack::new(&host, fresh(&host, BAT_ID, 1));
    assert_eq!(BAT.energy(&battery), 0);
    assert_eq!(battery.base_max_stack_size(), 16);
    assert_eq!(BAT.add_energy(&mut battery, 2500), 2500);
    assert_eq!(
        battery.stack().get(&BATTERY_ENERGY),
        Some(BatteryEnergy::new(2500, 10_000))
    );
    // 存档里的样子：组件补丁里一个 compound，两个 long。
    let saved = battery.stack().to_nbt(&host).unwrap();
    let Some(Tag::Compound(components)) = saved.get(&"components".into()) else {
        panic!("no components: {saved:?}");
    };
    assert_eq!(
        components.get(&"mio_icif:battery_energy".into()),
        Some(&Tag::compound([
            ("energy", Tag::Long(2500)),
            ("maxEnergy", Tag::Long(10_000)),
        ]))
    );
    // 有电的不能再叠。
    assert_eq!(BAT.max_stack_size(&battery), 1);

    assert_eq!(BAT.extract_energy(&mut battery, 2500), 2500);
    assert_eq!(battery.into_stack(), fresh(&host, BAT_ID, 1));
}

// Java: 不可堆叠电池的默认组件带着初始电量（`buildProperties`），`stack.set` 写回默认值时
//   补丁里不留这一项（`PatchedDataComponentMap.set`）；`stack.remove` 在有默认值时记“已去掉”。
#[test]
fn a_single_battery_reads_the_item_default() {
    let host = world();
    let mut battery = HostBatteryStack::new(&host, fresh(&host, ADV_CHARGE_BAT_ID, 1));
    assert_eq!(ADV_CHARGE_BAT.energy(&battery), 400_000);
    assert_eq!(battery.stack().get(&BATTERY_ENERGY), None);

    assert_eq!(ADV_CHARGE_BAT.extract_energy(&mut battery, 1000), 1000);
    assert_eq!(
        battery.stack().get(&BATTERY_ENERGY),
        Some(BatteryEnergy::new(399_000, 400_000))
    );
    assert_eq!(ADV_CHARGE_BAT.add_energy(&mut battery, 5000), 1000);
    assert_eq!(battery.stack(), &fresh(&host, ADV_CHARGE_BAT_ID, 1));

    // 去掉默认组件之后读不到默认值：走耐久的旧算法（损耗 0 → 满电），然后搬回组件。
    battery.remove_battery_energy();
    assert_eq!(battery.battery_energy(), None);
    assert!(ADV_CHARGE_BAT.migrate_legacy(&mut battery));
    assert_eq!(battery.stack(), &fresh(&host, ADV_CHARGE_BAT_ID, 1));
}

// Java: readLegacyEnergy / dropLegacyEnergyKey 落在 `minecraft:custom_data` 上：旧电量搬进组件，
//   "energy" 键删掉，别的自定义数据留着；只剩这一个键时整个 custom_data 去掉。
#[test]
fn legacy_custom_data_moves_into_the_component() {
    let host = world();
    let mut old = fresh(&host, BAT_ID, 1);
    let custom = Compound::from([
        ("energy".into(), Tag::Long(4000)),
        ("note".into(), Tag::String("keep".into())),
    ]);
    old.set(&CustomData, custom).unwrap();
    let mut battery = HostBatteryStack::new(&host, old);
    assert_eq!(battery.legacy_energy(), Some(4000));
    assert_eq!(BAT.energy(&battery), 4000);
    assert!(BAT.migrate_legacy(&mut battery));
    assert_eq!(
        battery.stack().get(&BATTERY_ENERGY),
        Some(BatteryEnergy::new(4000, 10_000))
    );
    assert_eq!(
        battery.stack().get(&CustomData),
        Some(Compound::from([(
            "note".into(),
            Tag::String("keep".into())
        )]))
    );
    assert_eq!(battery.legacy_energy(), None);

    // 只有 "energy" 一个键：放完电后和新电池完全相同。
    let mut only = fresh(&host, BAT_ID, 1);
    only.set(
        &CustomData,
        Compound::from([("energy".into(), Tag::Int(300))]),
    )
    .unwrap();
    let mut battery = HostBatteryStack::new(&host, only);
    assert_eq!(BAT.extract_energy(&mut battery, 300), 300);
    assert_eq!(battery.into_stack(), fresh(&host, BAT_ID, 1));
}

// Java: BatteryFeCapability 接在 `Capabilities.EnergyStorage.ITEM` 上；这里是 `ITEM_ENERGY` 的
//   处理器，物品在玩家的物品栏里。数值按 Java 规则手算：速率 100 EU/t = 400 FE。
#[test]
fn fe_goes_in_and_out_of_a_battery_where_it_lives() {
    let mut host = world();
    let battery = fresh(&host, BAT_ID, 1);
    hold(&mut host, battery);
    let energy = BatteryItemEnergy::new(PLACE, BAT);

    assert_eq!(energy.amount(&mut host), 0);
    assert_eq!(energy.capacity(&mut host), 40_000);
    // 模拟：回滚后物品没变。
    assert_eq!(
        simulate(&mut host, |host, tx| energy.insert(host, tx, 1000)),
        400
    );
    assert_eq!(held(&host), fresh(&host, BAT_ID, 1));
    // 不足 4 FE 不动。
    assert_eq!(commit(&mut host, |host, tx| energy.insert(host, tx, 3)), 0);
    assert_eq!(
        commit(&mut host, |host, tx| energy.insert(host, tx, 1000)),
        400
    );
    assert_eq!(energy.amount(&mut host), 400);
    assert_eq!(
        held(&host).get(&BATTERY_ENERGY),
        Some(BatteryEnergy::new(100, 10_000))
    );
    // 超过 Integer.MAX_VALUE 的请求量按 Integer.MAX_VALUE 处理，仍受速率限制。
    assert_eq!(
        commit(&mut host, |host, tx| energy.insert(host, tx, u32::MAX)),
        400
    );
    assert_eq!(
        commit(&mut host, |host, tx| energy.extract(host, tx, 600)),
        400
    );
    assert_eq!(
        simulate(&mut host, |host, tx| energy.extract(host, tx, 600)),
        400
    );
    assert_eq!(energy.amount(&mut host), 400);
    assert_eq!(
        commit(&mut host, |host, tx| energy.extract(host, tx, 600)),
        400
    );
    // 放完电：和新电池是同一堆。
    assert_eq!(held(&host), fresh(&host, BAT_ID, 1));
    assert_eq!(
        commit(&mut host, |host, tx| energy.extract(host, tx, 600)),
        0
    );
}

// Java GameTest: Round1103GameTests.aStackIsNeverChargedAsOne
//   （"a stack exposes FE storage"：一堆 4 个空电池没有 FE 接口，也充不进去）。
#[test]
fn a_stack_of_batteries_has_no_fe_storage() {
    let mut host = world();
    let stack = fresh(&host, BAT_ID, 4);
    hold(&mut host, stack);
    let energy = BatteryItemEnergy::new(PLACE, BAT);
    assert_eq!(energy.amount(&mut host), 0);
    assert_eq!(
        commit(&mut host, |host, tx| energy.insert(host, tx, 4000)),
        0
    );
    assert_eq!(held(&host), fresh(&host, BAT_ID, 4));

    // 位置空了也一样。
    host.players.get_mut(PLAYER).unwrap().slots.remove(&SLOT);
    assert_eq!(energy.amount(&mut host), 0);
    assert_eq!(
        commit(&mut host, |host, tx| energy.insert(host, tx, 4000)),
        0
    );
}

// Java: 默认满电的不可堆叠电池经 FE 接口放电再充回：充回默认电量后物品堆不带自己的组件值。
#[test]
fn fe_round_trip_on_a_single_battery() {
    let mut host = world();
    let battery = fresh(&host, ADV_CHARGE_BAT_ID, 1);
    hold(&mut host, battery);
    let energy = BatteryItemEnergy::new(PLACE, ADV_CHARGE_BAT);
    assert_eq!(energy.amount(&mut host), 1_600_000);
    assert_eq!(
        commit(&mut host, |host, tx| energy.insert(host, tx, 4096)),
        0
    );
    // 速率 1024 EU/t = 4096 FE。
    assert_eq!(
        commit(&mut host, |host, tx| energy.extract(host, tx, 10_000)),
        4096
    );
    assert_eq!(
        held(&host).get(&BATTERY_ENERGY),
        Some(BatteryEnergy::new(398_976, 400_000))
    );
    assert_eq!(
        commit(&mut host, |host, tx| energy.insert(host, tx, 10_000)),
        4096
    );
    assert_eq!(held(&host), fresh(&host, ADV_CHARGE_BAT_ID, 1));
}
