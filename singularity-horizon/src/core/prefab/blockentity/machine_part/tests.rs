//! 从 `machine_part.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemKey, ModBlockEntity, ModBlockEntityView};

use super::*;
use crate::core::api::energy::energy_packet_policy::EnergyPacketPolicy;
use crate::core::api::energy::storage::CableTier;
use crate::core::prefab::inventory::SlotLayout;

const POS: [i32; 3] = [3, 64, -2];
const COBBLESTONE: &str = "minecraft:cobblestone";
const GRAVEL: &str = "minecraft:gravel";

// Java: common/blockentity/producer/mio_icif_extrator_elc.java 的默认值，只是把一次操作的时间
//   从 300 tick 缩到 5 tick，测试才跑得完。
const SPEC: StandardMachineSpec = StandardMachineSpec {
    capacity: 600,
    max_receive: 32,
    max_extract: 0,
    duration: 5,
    energy_per_tick: 2,
    cable_tier: CableTier::Lv,
    network_controlled: true,
};

/// 把 0 号槽的圆石一个一个变成 1 号槽的沙砾。
struct Crusher {
    handler: MachineItemHandler,
    cobblestone: ItemKey,
    gravel: ItemKey,
}

impl StandardMachineKind for Crusher {
    fn spec(&self) -> StandardMachineSpec {
        SPEC
    }
    fn item_handler(&self) -> &MachineItemHandler {
        &self.handler
    }
    fn can_work(&self, _: &dyn Host, items: &[Option<ItemStack>]) -> bool {
        let has_input = items[0]
            .as_ref()
            .is_some_and(|stack| stack.item() == self.cobblestone);
        let has_room = items[1]
            .as_ref()
            .is_none_or(|stack| stack.item() == self.gravel && stack.count() < 64);
        has_input && has_room
    }
    fn finish_operation(&self, _: &dyn Host, items: &mut [Option<ItemStack>]) -> bool {
        items[0] = items[0].take().and_then(|stack| stack.shrink(1));
        items[1] = match items[1].take() {
            Some(mut output) => {
                output.grow(1).unwrap();
                Some(output)
            }
            None => Some(ItemStack::of(self.gravel)),
        };
        true
    }
}

struct World {
    host: FakeHost,
    kind: Crusher,
    table: MachineTable,
    entity: ModBlockEntity,
}

impl World {
    fn new() -> Self {
        let mut host = FakeHost::new();
        host.registries
            .resolve_items([COBBLESTONE, GRAVEL].map(|id| Identifier::parse(id).unwrap()))
            .unwrap();
        let key =
            |host: &FakeHost, id: &str| host.item_key(&Identifier::parse(id).unwrap()).unwrap();
        let kind = Crusher {
            handler: MachineItemHandler::new(
                SlotLayout::builder().input(1).output(1).battery().build(),
            ),
            cobblestone: key(&host, COBBLESTONE),
            gravel: key(&host, GRAVEL),
        };
        let mut entity = ModBlockEntity::new("mio_icif:test_crusher".into(), Default::default());
        entity.items = vec![None; 3];
        Self {
            host,
            kind,
            table: MachineTable::new(),
            entity,
        }
    }

    fn stack(&self, key: ItemKey, count: u32) -> ItemStack {
        ItemStack::new(key, count).unwrap()
    }

    /// 跑一个 tick，返回（声音等输出，这个 tick 有没有改方块实体）。
    fn tick(&mut self, now: i64, powered: bool) -> (TickOutput, bool) {
        let level = self.host.level.level();
        let mut reply = BlockEntityTickReply::Changed;
        let mut entity = ModBlockEntityView::new(&mut self.entity);
        // 和游戏的派发代码一样：每个监听者开始前打开“第一次改动时留底”。
        entity.__begin_tick_listener();
        let mut event = BlockEntityTickEvent {
            reply: &mut reply,
            pos: POS,
            entity,
        };
        let input = TickInput { now, powered };
        let output = self
            .table
            .tick_with(&self.kind, &self.host, level, &mut event, input);
        let answered = *event.reply;
        event.entity.__finish_tick_listener(answered);
        (output, answered == BlockEntityTickReply::Changed)
    }

    /// 带着电网的进出跑一个 tick（[`MachineTable::tick_with_grid`]）。
    fn tick_grid(&mut self, now: i64, delta: Delta) -> GridTickOutput {
        let level = self.host.level.level();
        let mut reply = BlockEntityTickReply::Changed;
        let mut entity = ModBlockEntityView::new(&mut self.entity);
        entity.__begin_tick_listener();
        let mut event = BlockEntityTickEvent {
            reply: &mut reply,
            pos: POS,
            entity,
        };
        let input = TickInput {
            now,
            powered: false,
        };
        let result = self
            .table
            .tick_with_grid(&self.kind, &self.host, level, &mut event, input, delta);
        let answered = *event.reply;
        event.entity.__finish_tick_listener(answered);
        result
    }

    /// Java 版存档里的物品栏：20 个圆石、7 个沙砾。
    fn java_inventory(&self) -> Compound {
        let stacks = vec![
            Some(self.stack(self.kind.cobblestone, 20)),
            Some(self.stack(self.kind.gravel, 7)),
            None,
        ];
        item_port::save_inventory(&self.host, &self.kind.handler, &stacks).unwrap()
    }

    fn saved_long(&self, key: &str) -> Option<i64> {
        self.entity
            .nbt
            .get(&key.into())
            .and_then(nbt::numeric_as_long)
    }

    fn count(&self, slot: usize) -> u32 {
        self.entity.items[slot].as_ref().map_or(0, ItemStack::count)
    }
}

// 一台空机器：第一次 tick 把 Java 的那些键写进存档（新放下的方块实体数据是空的），
//   之后的 tick 什么都不改，回答 Unchanged，方块实体的修订号不动。
#[test]
fn an_idle_machine_does_not_touch_its_block_entity() {
    let mut world = World::new();
    let (output, changed) = world.tick(1, false);
    assert_eq!(output, TickOutput::default());
    assert!(changed);
    assert_eq!(world.saved_long("energy"), Some(0));
    assert_eq!(world.saved_long("progress"), Some(0));
    assert_eq!(world.saved_long("scex_operation_ticks"), Some(5));
    assert_eq!(world.table.len(), 1);

    let revision = world.entity.revision();
    for now in 2..=50 {
        let (output, changed) = world.tick(now, false);
        assert_eq!(output, TickOutput::default());
        assert!(!changed);
    }
    assert_eq!(world.entity.revision(), revision);
}

// Java: tickProduction + 提取机式的 doWork（按 Java 规则手算）：周期 5 tick、2 EU/t。
//   3 个圆石、100 EU：15 个 tick 做完 3 次，共 30 EU；每个 tick 的进度和余额都在存档数据里。
//   完成提示音只在第一次响（冷却 60 tick）。做完后机器停下，不再改方块实体。
#[test]
fn a_working_machine_writes_through_every_tick() {
    let mut world = World::new();
    world.entity.items[0] = Some(world.stack(world.kind.cobblestone, 3));
    world.entity.nbt.insert("energy".into(), Tag::Long(100));

    let mut cues = 0;
    for now in 1..=15 {
        let (output, changed) = world.tick(now, false);
        assert!(changed, "tick {now}");
        assert_eq!(output.finished, u32::from(now % 5 == 0), "tick {now}");
        cues += u32::from(output.completion_cue);
        assert_eq!(world.saved_long("energy"), Some(100 - 2 * now));
        assert_eq!(world.saved_long("progress"), Some(now % 5));
        assert_eq!(world.saved_long("is_working"), Some(1));
    }
    assert_eq!(cues, 1);
    assert_eq!((world.count(0), world.count(1)), (0, 3));
    assert_eq!(
        world.entity.items[1].as_ref().map(ItemStack::item),
        Some(world.kind.gravel)
    );

    // 没有输入了：这个 tick 停工（is_working 变 0），之后不再改。
    let (output, changed) = world.tick(16, false);
    assert!(changed && output.set_changed);
    assert_eq!(world.saved_long("is_working"), Some(0));
    assert_eq!(world.saved_long("energy"), Some(70));
    let (_, changed) = world.tick(17, false);
    assert!(!changed);
}

// 存档数据是唯一的真相：别的代码在两个 tick 之间改了它（这里模拟对外端口充进 50 EU、
//   能源管理终端远程断开），机器下一个 tick 就按新的来。
//   Java: canWorkRedstone 在 isRemotelyDisabled() 时为 false。
#[test]
fn outside_writes_to_the_saved_data_win() {
    let mut world = World::new();
    world.entity.items[0] = Some(world.stack(world.kind.cobblestone, 1));
    world.entity.nbt.insert("energy".into(), Tag::Long(4));
    world.tick(1, false);
    world.tick(2, false);
    assert_eq!(world.saved_long("energy"), Some(0));
    assert_eq!(world.saved_long("progress"), Some(2));
    // 没电了：停工，进度保留。
    let (output, _) = world.tick(3, false);
    assert!(output.set_changed);
    assert_eq!(world.saved_long("is_working"), Some(0));

    world.entity.nbt.insert("energy".into(), Tag::Long(50));
    world.tick(4, false);
    assert_eq!(world.saved_long("energy"), Some(48));
    assert_eq!(world.saved_long("progress"), Some(3));

    world
        .entity
        .nbt
        .insert("remote_disabled".into(), Tag::Byte(1));
    world.tick(5, false);
    assert_eq!(world.saved_long("energy"), Some(48));
    assert_eq!(world.saved_long("progress"), Some(3));
    assert_eq!(world.saved_long("is_working"), Some(0));
    // 这个键机器自己不会删。
    assert_eq!(world.saved_long("remote_disabled"), Some(1));
}

// 红石信号停住机器：不扣电、进度保留。Java: tick 里的 `if (!canWorkRedstone()) stopWork()`。
#[test]
fn a_redstone_signal_pauses_the_machine() {
    let mut world = World::new();
    world.entity.items[0] = Some(world.stack(world.kind.cobblestone, 1));
    world.entity.nbt.insert("energy".into(), Tag::Long(100));
    world.tick(1, false);
    world.tick(2, true);
    world.tick(3, true);
    assert_eq!(world.saved_long("energy"), Some(98));
    assert_eq!(world.saved_long("progress"), Some(1));
    assert_eq!(world.saved_long("is_working"), Some(0));
    world.tick(4, false);
    assert_eq!(world.saved_long("progress"), Some(2));
}

// 区块卸载再加载（表里的实例丢掉，存档数据留着）：进度和余额接着来。
// Java: saveAdditional → loadAdditional。
#[test]
fn a_reloaded_machine_continues_from_its_saved_data() {
    let mut world = World::new();
    world.entity.items[0] = Some(world.stack(world.kind.cobblestone, 1));
    world.entity.nbt.insert("energy".into(), Tag::Long(100));
    for now in 1..=3 {
        world.tick(now, false);
    }
    let level = world.host.level.level();
    assert_eq!(
        world.table.peek(level, POS, StandardMachine::progress),
        Some(3)
    );
    world.table.forget(level, POS);
    assert!(world.table.is_empty());

    world.tick(4, false);
    assert_eq!(world.saved_long("progress"), Some(4));
    let (output, _) = world.tick(5, false);
    assert_eq!(output.finished, 1);
    assert_eq!(world.count(1), 1);
    assert_eq!(world.saved_long("energy"), Some(90));
}

// Java 版的存档把物品栏放在 `inventory` 键里（`{Size, Items: [{Slot, Item}]}`）；第一次 tick
//   搬进 Horizon 的槽位并删掉这个键。机器接着用搬过来的输入工作。
// Java: MachineItemHandler.serializeNBT / deserializeNBT
#[test]
fn a_java_save_moves_its_inventory_into_the_slots() {
    let mut world = World::new();
    let inventory = world.java_inventory();
    world
        .entity
        .nbt
        .insert("inventory".into(), Tag::Compound(inventory));
    world.entity.nbt.insert("energy".into(), Tag::Long(100));
    world.entity.nbt.insert("progress".into(), Tag::Int(4));

    let (output, changed) = world.tick(1, false);
    assert!(changed);
    assert!(!world.entity.nbt.contains_key(&"inventory".into()));
    // 旧存档没有 scex_operation_ticks：进度 4 原样用，这个 tick 就做完一次。
    assert_eq!(output.finished, 1);
    assert_eq!((world.count(0), world.count(1)), (19, 8));
}

// 槽位里已经有东西时不搬也不删 `inventory`（不覆盖已有的物品）。这是本移植自己的保护规则，
//   Java 版没有这种情况。
#[test]
fn an_occupied_machine_keeps_its_slots() {
    let mut world = World::new();
    world.entity.items[2] = Some(world.stack(world.kind.gravel, 1));
    let inventory = world.java_inventory();
    world
        .entity
        .nbt
        .insert("inventory".into(), Tag::Compound(inventory));
    world.tick(1, false);
    assert!(world.entity.nbt.contains_key(&"inventory".into()));
    assert_eq!((world.count(0), world.count(2)), (0, 1));
}

// Java: getUpdateTag：energy、scex_energy_fraction（归电网管时）、cable_tier、is_power_source、
//   power_output、progress、is_working、scex_operation_ticks；别的键（物品栏、远程开关）不发。
#[test]
fn the_update_tag_is_a_subset_of_the_saved_data() {
    let mut world = World::new();
    world.entity.items[0] = Some(world.stack(world.kind.cobblestone, 1));
    world.entity.nbt.insert("energy".into(), Tag::Long(100));
    world
        .entity
        .nbt
        .insert("remote_disabled".into(), Tag::Byte(0));
    world.tick(1, false);
    let tag = update_tag(&SPEC, &world.entity.nbt);
    let keys: Vec<String> = tag.keys().map(|key| key.to_string_lossy()).collect();
    assert_eq!(
        keys,
        [
            "cable_tier",
            "energy",
            "is_power_source",
            "is_working",
            "power_output",
            "progress",
            "scex_energy_fraction",
            "scex_operation_ticks"
        ]
    );
    assert_eq!(tag.get(&"energy".into()), Some(&Tag::Long(98)));
    assert_eq!(tag.get(&"progress".into()), Some(&Tag::Int(1)));

    let standalone = StandardMachineSpec {
        network_controlled: false,
        ..SPEC
    };
    let tag = update_tag(&standalone, &world.entity.nbt);
    assert!(!tag.contains_key(&"scex_energy_fraction".into()));
    assert_eq!(tag.len(), 7);
}

fn credit(eu: i64) -> Delta {
    Delta {
        credit: EnergyAmount::of(eu).unwrap(),
        debit: EnergyAmount::ZERO,
    }
}

// 端点要守的规矩：电网送来的电在这个 tick 开始时记进储能，同一个 tick 就能用；报的余额是干完活
//   之后的。Java: 引擎在上一个 tick 结束时直接 `generateEnergy`，机器下一个 tick 看到的就是它。
#[test]
fn grid_credit_is_usable_in_the_same_tick() {
    let mut world = World::new();
    world.entity.items[0] = Some(world.stack(world.kind.cobblestone, 1));
    let result = world.tick_grid(1, credit(32));
    assert_eq!(result.unapplied, Delta::default());
    assert_eq!(result.balance, EnergyAmount::of(30).unwrap());
    assert_eq!(world.saved_long("energy"), Some(30));
    assert_eq!(world.saved_long("is_working"), Some(1));
}

// 储能满了记不进的部分原样还给调用方（`hooks::record_loss`）：缓冲 600 + 一个周期 10 = 610 EU。
#[test]
fn credit_past_the_buffer_comes_back_unapplied() {
    let mut world = World::new();
    let result = world.tick_grid(1, credit(700));
    assert_eq!(result.unapplied, credit(90));
    assert_eq!(result.balance, EnergyAmount::of(610).unwrap());
}

// Java: IndependentSiEnergy.ports() 对一台 LV 加工机：六面输入（63）、不输出、包 32 EU（LV 额定）、
//   1 个包、可以部分接收，受电端上限 32，容量 = 加工容量，额定输入 32，不是储能；被远程断开时两个面
//   掩码都是 0。
#[test]
fn a_machine_publishes_a_consumer_port() {
    let mut world = World::new();
    let port = world.tick_grid(1, Delta::default()).port.unwrap();
    assert_eq!((port.inputs, port.outputs), (63, 0));
    assert_eq!(port.policy, EnergyPacketPolicy::new(32, 1, true).unwrap());
    assert_eq!(port.packet_limit, 32);
    assert_eq!((port.capacity, port.max_receive), (610, 32));
    assert!(!port.storage && !port.dispatchable && !port.overload_free);
    assert_eq!(port.routing, 0);

    world
        .entity
        .nbt
        .insert("remote_disabled".into(), Tag::Byte(1));
    let port = world.tick_grid(2, Delta::default()).port.unwrap();
    assert_eq!((port.inputs, port.outputs), (0, 0));
}

// Java: mio_icif_powder_elc.getProcessingCapacity = baseCapacity + MAX_OPERATION_ENERGY（不按周期算）。
#[test]
fn a_max_operation_buffer_is_capacity_plus_the_operation() {
    struct Big(Crusher);
    impl StandardMachineKind for Big {
        fn spec(&self) -> StandardMachineSpec {
            self.0.spec()
        }
        fn item_handler(&self) -> &MachineItemHandler {
            &self.0.handler
        }
        fn can_work(&self, host: &dyn Host, items: &[Option<ItemStack>]) -> bool {
            self.0.can_work(host, items)
        }
        fn finish_operation(&self, host: &dyn Host, items: &mut [Option<ItemStack>]) -> bool {
            self.0.finish_operation(host, items)
        }
        fn buffer_rule(&self) -> BufferRule {
            BufferRule::MaxOperation(1200)
        }
    }
    let world = World::new();
    let big = Big(world.kind);
    let table = MachineTable::new();
    let mut entity = world.entity;
    let level = world.host.level.level();
    let mut reply = BlockEntityTickReply::Changed;
    let mut event = BlockEntityTickEvent {
        reply: &mut reply,
        pos: POS,
        entity: ModBlockEntityView::new(&mut entity),
    };
    let input = TickInput {
        now: 1,
        powered: false,
    };
    let result = table.tick_with_grid(&big, &world.host, level, &mut event, input, credit(2000));
    assert_eq!(result.port.unwrap().capacity, 1800);
    assert_eq!(result.unapplied, credit(200));
}
