//! 从 `item_port.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{Capability, HostTransaction, Identifier, ItemKey, Tag};

use super::*;
use crate::core::prefab::inventory::machine_item_handler::SlotItemRules;
use crate::core::prefab::inventory::slot_layout::SlotLayout;
use crate::core::prefab::inventory::slot_type::SlotType;

const POS: [i32; 3] = [0, 64, 0];

const COBBLESTONE: &str = "minecraft:cobblestone";
const STONE: &str = "minecraft:stone";
const REDSTONE: &str = "minecraft:redstone";
const ENDER_PEARL: &str = "minecraft:ender_pearl";
const IRON_DUST: &str = "mio_icif:resource/item_iron_dust";
const BATTERY: &str = "mio_icif:normal/item_lithium_battery";
const OVERCLOCKER: &str = "mio_icif:upgrade/overclocker_upgrade";

/// 测试里槽位放在 FakeHost 的容器里（在事务日志里），通过游戏自己的 `ITEMS` 处理器读写：
/// FakeHost 没有实现方块实体的内部槽位（`BlockEntityRef::item_slot`）。
struct GameSlots(Capability<dyn ResourceHandler<ItemResource>>);

impl MachineSlots for GameSlots {
    fn stack(&self, host: &mut dyn ServerHost, slot: usize) -> Option<ItemStack> {
        let resource = self.0.resource(host, slot)?;
        resource.to_stack(self.0.amount(host, slot))
    }

    fn set_stack(
        &self,
        host: &mut dyn ServerHost,
        tx: &Transaction,
        slot: usize,
        stack: Option<ItemStack>,
    ) -> bool {
        if let Some(old) = self.0.resource(host, slot) {
            let count = self.0.amount(host, slot);
            if self.0.extract(host, tx, slot, &old, count) != count {
                return false;
            }
        }
        match stack {
            None => true,
            Some(stack) => {
                let resource = ItemResource::of(&stack);
                self.0.insert(host, tx, slot, &resource, stack.count()) == stack.count()
            }
        }
    }
}

/// 按物品 id 判断种类的规则：红石是应急燃料，锂电池是电池，超频升级是升级；
/// 输入槽只收圆石和末影珍珠（“有配方才收”）。
#[derive(Clone)]
struct Rules {
    redstone: ItemKey,
    battery: ItemKey,
    overclocker: ItemKey,
    recipe_inputs: [ItemKey; 2],
}

impl SlotItemRules<ItemStack, HostCx<'_>> for Rules {
    fn max_stack_size(&self, cx: &HostCx<'_>, stack: &ItemStack) -> u32 {
        max_stack_size(cx.0, stack)
    }
    fn is_si_battery(&self, _: &HostCx<'_>, stack: &ItemStack) -> bool {
        stack.item() == self.battery
    }
    fn is_emergency_charge(&self, _: &HostCx<'_>, stack: &ItemStack) -> bool {
        stack.item() == self.redstone
    }
    fn is_fe_dischargeable(&self, _: &HostCx<'_>, _: &ItemStack) -> bool {
        false
    }
    fn is_upgrade(&self, _: &HostCx<'_>, stack: &ItemStack) -> bool {
        stack.item() == self.overclocker
    }
    fn is_valid_for_slot(
        &self,
        _: &HostCx<'_>,
        _: usize,
        stack: &ItemStack,
        kind: SlotType,
    ) -> bool {
        kind != SlotType::Input || self.recipe_inputs.contains(&stack.item())
    }
}

impl SidedItemRules<ItemStack, HostCx<'_>> for Rules {}

/// 一台“打粉机”：输入 0、输出 1、电池 2、升级 3。
struct World {
    host: FakeHost,
    handler: Arc<MachineItemHandler>,
    rules: Rules,
}

impl World {
    fn new() -> Self {
        let mut host = FakeHost::new();
        let ids = [
            COBBLESTONE,
            STONE,
            REDSTONE,
            ENDER_PEARL,
            IRON_DUST,
            BATTERY,
            OVERCLOCKER,
        ];
        host.registries
            .resolve_items(ids.map(|id| Identifier::parse(id).unwrap()))
            .unwrap();
        host.registries
            .item_component(ENDER_PEARL, "minecraft:max_stack_size", Tag::Int(16));
        host.registries
            .item_component(BATTERY, "minecraft:max_stack_size", Tag::Int(1));
        host.level.block_entity(POS).with_items(4);
        let key =
            |host: &FakeHost, id: &str| host.item_key(&Identifier::parse(id).unwrap()).unwrap();
        let rules = Rules {
            redstone: key(&host, REDSTONE),
            battery: key(&host, BATTERY),
            overclocker: key(&host, OVERCLOCKER),
            recipe_inputs: [key(&host, COBBLESTONE), key(&host, ENDER_PEARL)],
        };
        let layout = SlotLayout::builder()
            .input(1)
            .output(1)
            .battery()
            .upgrade(1)
            .build();
        Self {
            host,
            handler: Arc::new(MachineItemHandler::new(layout)),
            rules,
        }
    }

    fn resource(&self, id: &str) -> ItemResource {
        let key = self.host.item_key(&Identifier::parse(id).unwrap()).unwrap();
        ItemResource::of(&ItemStack::of(key))
    }

    fn stack(&self, id: &str, count: u32) -> ItemStack {
        self.resource(id).to_stack(count).unwrap()
    }

    /// 某个面上的处理器。
    fn items(&mut self, side: Option<Direction>) -> MachineItems<GameSlots, Rules> {
        let level = self.host.level.level();
        let server: &mut dyn ServerHost = &mut self.host;
        let raw = level.capability(server, &ITEMS, POS, None).unwrap();
        MachineItems {
            slots: GameSlots(raw),
            handler: self.handler.clone(),
            rules: self.rules.clone(),
            side,
        }
    }

    /// 直接摆好槽位（机器内部的写法，不经过自动化规则）。
    fn put(&mut self, slot: usize, id: &str, count: u32) {
        let stack = self.stack(id, count);
        self.host
            .level
            .block_entity(POS)
            .items
            .as_mut()
            .unwrap()
            .slots[slot] = Some(stack);
    }

    fn held(&self, slot: usize) -> Option<(String, u32)> {
        let entity = self.host.level.block_entity_at(POS).unwrap();
        let stack = entity.items.as_ref().unwrap().slots[slot].as_ref()?;
        Some((stack.item().id(&self.host), stack.count()))
    }

    fn commit<T>(&mut self, f: impl FnOnce(&mut dyn ServerHost, &Transaction) -> T) -> T {
        let server: &mut dyn ServerHost = &mut self.host;
        let done: Result<T, ()> = server.transaction(|host, tx| Ok(f(host, tx)));
        done.unwrap()
    }

    fn abort<T>(&mut self, f: impl FnOnce(&mut dyn ServerHost, &Transaction) -> T) -> T {
        let server: &mut dyn ServerHost = &mut self.host;
        let aborted: Result<(), T> = server.transaction(|host, tx| Err(f(host, tx)));
        aborted.unwrap_err()
    }
}

fn held(id: &str, count: u32) -> Option<(String, u32)> {
    Some((id.to_owned(), count))
}

// Java: SidedItemHandler.insertItem → canInsertItem → itemHandler.insertItem。
//   输入槽收有配方的物品；没配方的、电池、升级不收；输出槽和升级槽对自动化不开放。
// Java GameTest: Round111300GameTests.inputChecksIgnoreTheCount
//   （"the macerator takes one cobblestone"、"the furnace takes no stick"）。
#[test]
fn automation_inserts_only_where_the_machine_allows() {
    let mut world = World::new();
    let items = world.items(Some(Direction::Up));
    let (cobble, stone) = (world.resource(COBBLESTONE), world.resource(STONE));
    let (redstone, upgrade) = (world.resource(REDSTONE), world.resource(OVERCLOCKER));

    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 0, &cobble, 10)),
        10
    );
    assert_eq!(world.held(0), held(COBBLESTONE, 10));
    // 没有配方的物品。
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 0, &stone, 1)),
        0
    );
    // 输出槽、升级槽。
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 1, &cobble, 1)),
        0
    );
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 3, &upgrade, 1)),
        0
    );
    // 红石（应急燃料）算电池：不进输入槽。
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 0, &redstone, 1)),
        0
    );
    // 越界的槽位。
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 9, &cobble, 1)),
        0
    );
    // 再放 60 个圆石：只剩 54 个的空间。
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 0, &cobble, 60)),
        54
    );
    assert_eq!(world.held(0), held(COBBLESTONE, 64));
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 0, &cobble, 1)),
        0
    );
    assert_eq!(
        (world.held(1), world.held(2), world.held(3)),
        (None, None, None)
    );
}

// Java: getSlotLimit 的 BATTERY 分支（槽里放着应急燃料才是 64，否则 1）加上 canInsertItem
//   的“已满不收”：电池槽放一个电池就满；红石第一次进 1 个，之后能叠到 64。
#[test]
fn the_battery_slot_takes_one_battery_or_a_stack_of_redstone() {
    let mut world = World::new();
    let items = world.items(Some(Direction::Up));
    let (battery, redstone) = (world.resource(BATTERY), world.resource(REDSTONE));
    let cobble = world.resource(COBBLESTONE);

    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 2, &cobble, 1)),
        0
    );
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 2, &battery, 1)),
        1
    );
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 2, &battery, 1)),
        0
    );
    assert_eq!(world.held(2), held(BATTERY, 1));

    world
        .host
        .level
        .block_entity(POS)
        .items
        .as_mut()
        .unwrap()
        .slots[2] = None;
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 2, &redstone, 64)),
        1
    );
    assert_eq!(
        world.commit(|host, tx| items.insert(host, tx, 2, &redstone, 64)),
        63
    );
    assert_eq!(world.held(2), held(REDSTONE, 64));
}

// Java: SidedItemHandler.extractItem → canExtractItem（只有输出槽）→ itemHandler.extractItem。
#[test]
fn automation_extracts_from_outputs_only() {
    let mut world = World::new();
    world.put(0, COBBLESTONE, 8);
    world.put(1, IRON_DUST, 5);
    world.put(2, REDSTONE, 3);
    let items = world.items(Some(Direction::Down));
    let (cobble, dust) = (world.resource(COBBLESTONE), world.resource(IRON_DUST));
    let redstone = world.resource(REDSTONE);

    assert_eq!(
        world.commit(|host, tx| items.extract(host, tx, 0, &cobble, 8)),
        0
    );
    assert_eq!(
        world.commit(|host, tx| items.extract(host, tx, 2, &redstone, 3)),
        0
    );
    // 槽里不是这种物品。
    assert_eq!(
        world.commit(|host, tx| items.extract(host, tx, 1, &cobble, 5)),
        0
    );
    assert_eq!(
        world.commit(|host, tx| items.extract(host, tx, 1, &dust, 0)),
        0
    );
    assert_eq!(
        world.commit(|host, tx| items.extract(host, tx, 1, &dust, 2)),
        2
    );
    assert_eq!(world.held(1), held(IRON_DUST, 3));
    assert_eq!(
        world.commit(|host, tx| items.extract(host, tx, 1, &dust, 99)),
        3
    );
    assert_eq!(world.held(1), None);
    assert_eq!(world.held(0), held(COBBLESTONE, 8));
    assert_eq!(world.held(2), held(REDSTONE, 3));
}

// 事务回滚：放入、取出都不留痕迹（Java 的 `simulate = true`）。
// Java GameTest: ResinCollectorGameTests…（"Simulation changed storage"、
//   "Simulated extraction changed storage"）。
#[test]
fn an_aborted_transaction_changes_nothing() {
    let mut world = World::new();
    world.put(1, IRON_DUST, 5);
    let items = world.items(None);
    let (cobble, dust) = (world.resource(COBBLESTONE), world.resource(IRON_DUST));

    assert_eq!(
        world.abort(|host, tx| items.insert(host, tx, 0, &cobble, 20)),
        20
    );
    assert_eq!(world.held(0), None);
    assert_eq!(
        world.abort(|host, tx| items.extract(host, tx, 1, &dust, 5)),
        5
    );
    assert_eq!(world.held(1), held(IRON_DUST, 5));
}

// Java: SidedItemHandler 的只读方法：getSlots（全部槽位）、getStackInSlot、getSlotLimit、
//   isItemValid（= isItemValidForSlot，机器自己的校验）。
//   容量按 getStackLimit：min(槽位上限, 物品的堆叠上限)，末影珍珠是 16。
#[test]
fn the_handler_reads_slots_limits_and_validity() {
    let mut world = World::new();
    world.put(0, COBBLESTONE, 8);
    let items = world.items(Some(Direction::North));
    let (cobble, stone) = (world.resource(COBBLESTONE), world.resource(STONE));
    let (pearl, battery) = (world.resource(ENDER_PEARL), world.resource(BATTERY));
    let redstone = world.resource(REDSTONE);
    let host: &mut dyn ServerHost = &mut world.host;

    assert_eq!(items.size(host), 4);
    assert!(items.resource(host, 0).is_some_and(|held| held == cobble));
    assert_eq!(items.amount(host, 0), 8);
    assert!(items.resource(host, 1).is_none());
    assert_eq!(items.amount(host, 1), 0);
    assert_eq!(items.amount(host, 9), 0);

    assert_eq!(items.capacity(host, 0, &cobble), 64);
    assert_eq!(items.capacity(host, 0, &pearl), 16);
    // 空的电池槽上限是 1（放着红石时才是 64）。
    assert_eq!(items.capacity(host, 2, &battery), 1);
    assert_eq!(items.capacity(host, 2, &redstone), 1);
    assert_eq!(items.capacity(host, 9, &cobble), 0);

    // 输入槽：有配方才有效。别的槽这台机器没有额外限制。
    assert!(items.is_valid(host, 0, &cobble));
    assert!(!items.is_valid(host, 0, &stone));
    assert!(items.is_valid(host, 1, &stone));
    assert!(!items.is_valid(host, 9, &cobble));
}

// `insert_any`（NeoForge 不带槽位的 insert，漏斗往里推用的就是它）：从 0 号槽开始逐个试，
//   圆石进输入槽，红石进电池槽（一次只进 1 个，见上），升级哪也进不去。
#[test]
fn indexless_insertion_finds_the_right_slot() {
    let mut world = World::new();
    let items = world.items(Some(Direction::Up));
    let (cobble, redstone) = (world.resource(COBBLESTONE), world.resource(REDSTONE));
    let upgrade = world.resource(OVERCLOCKER);

    assert_eq!(
        world.commit(|host, tx| items.insert_any(host, tx, &cobble, 5)),
        5
    );
    assert_eq!(
        world.commit(|host, tx| items.insert_any(host, tx, &redstone, 5)),
        1
    );
    assert_eq!(
        world.commit(|host, tx| items.insert_any(host, tx, &upgrade, 1)),
        0
    );
    assert_eq!(world.held(0), held(COBBLESTONE, 5));
    assert_eq!(world.held(2), held(REDSTONE, 1));
    assert_eq!(world.held(3), None);
}

// 物品自己带 `minecraft:max_stack_size` 组件时按它算；带“去掉这个组件”的标记时是 1；
//   都没有时用物品的默认值。Java: `ItemStack.getMaxStackSize()`。
#[test]
fn max_stack_size_honours_the_component_patch() {
    let world = World::new();
    let plain = world.stack(COBBLESTONE, 1);
    assert_eq!(max_stack_size(&world.host, &plain), 64);
    assert_eq!(
        max_stack_size(&world.host, &world.stack(ENDER_PEARL, 1)),
        16
    );

    let mut patched = plain.clone();
    patched
        .set_components(Compound::from([(
            "minecraft:max_stack_size".into(),
            Tag::Int(8),
        )]))
        .unwrap();
    assert_eq!(max_stack_size(&world.host, &patched), 8);

    let mut removed = plain;
    removed
        .set_components(Compound::from([(
            "!minecraft:max_stack_size".into(),
            Tag::Compound(Compound::new()),
        )]))
        .unwrap();
    assert_eq!(max_stack_size(&world.host, &removed), 1);
}

// Java: MachineItemHandler.serializeNBT / deserializeNBT，物品用 ItemStack.save / ItemStack.parse：
//   `{Size, Items: [{Slot, Item: {id, count}}]}`。
// Java GameTest: ResinCollectorGameTests…（"Save/load lost resin"）。
#[test]
fn the_inventory_round_trips_through_the_java_layout() {
    let world = World::new();
    let stacks = vec![
        Some(world.stack(COBBLESTONE, 20)),
        None,
        Some(world.stack(REDSTONE, 3)),
        None,
    ];
    let saved = save_inventory(&world.host, &world.handler, &stacks).unwrap();
    assert_eq!(saved.get(&"Size".into()), Some(&Tag::Int(4)));
    let Some(Tag::List(items)) = saved.get(&"Items".into()) else {
        panic!("Items is not a list: {saved:?}");
    };
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].get("Slot"), Some(&Tag::Int(0)));
    let item = items[0].get("Item").unwrap();
    assert_eq!(item.get("id"), Some(&Tag::String(COBBLESTONE.into())));
    assert_eq!(item.get("count"), Some(&Tag::Int(20)));
    assert_eq!(items[1].get("Slot"), Some(&Tag::Int(2)));

    let mut restored = vec![Some(world.stack(STONE, 1)); 4];
    load_inventory(&world.host, &world.handler, &saved, &mut restored);
    assert_eq!(restored, stacks);
}
