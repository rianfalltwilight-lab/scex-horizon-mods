//! 把标准加工机接到 Horizon 的 `BlockEntityPart` 上。
//! Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java 里和世界打交道的部分
//!       （静态 `tick(level, pos, state, blockEntity)`、`saveAdditional` / `loadAdditional`、`getUpdateTag`）
//!
//! 一种机器写一个实现 [`StandardMachineKind`] 的类型（参数、有没有配方、怎么产出），它的
//! `BlockEntityPart` 每个方法只有一行：
//!
//! ```rust,ignore
//! #[mod_api::horizon_part]
//! impl BlockEntityPart for Extractor {
//!     fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
//!         event.ticks = true;
//!     }
//!     fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
//!         self.machines.tick(self, host, event);
//!     }
//!     fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
//!         Some(machine_part::update_tag(&self.spec(), &event.entity.nbt))
//!     }
//!     fn on_chunk_unloaded(&self, host: HostSide, event: &mut OnChunkUnloadedEvent<'_>) { /* machines.forget */ }
//! }
//! ```
//!
//! 第一台真正注册的是打粉机（`src/blockentity/powder_elc.rs`），照它写。
//!
//! # 和电网对账
//!
//! [`MachineTable::tick`] 按“端点要守的规矩”（PORTING.md“引擎胶水”）：tick 开始时存档数据赢
//! （`adopt_saved`），`hooks::take_delta` 取上次对账以来电网送来的电记进储能（记不进的部分
//! `hooks::record_loss`），干完活 `hooks::publish` 报余额和用电器的端口参数
//! （[`EnergyBlock::consumer_port_spec`](super::EnergyBlock::consumer_port_spec)）。中间那段纯逻辑是
//! [`MachineTable::tick_with_grid`]，进出由调用方给，可以测。方块被拆时 Part 的
//! `affect_neighbors_after_removal` 调 `hooks::forget_removed` 和 [`MachineTable::forget`]；区块卸载
//! 只 [`MachineTable::forget`]（电网的账由胶水按区块写回）。
//!
//! # 状态放在哪
//!
//! - **进存档的状态**（余额、进度、是否在工作……）在方块实体的存档数据里，键名和 Java 版相同。
//!   它是唯一的真相：每个 tick 结束时把变了的键写回去，所以任何时候存档都是最新的。
//! - **不进存档的状态**（工作声计时、提示音冷却、现在的计时）在 [`MachineTable`] 里，按
//!   （世界，位置）存着整台 [`StandardMachine`]。这相当于 Java 的方块实体对象。区块卸载、方块
//!   被拆时要 [`MachineTable::forget`]；之后再遇到这个位置就按存档重新建一台。
//! - tick 开始时如果发现存档数据和表里的机器不一样（别的代码用 `merge_data` 改过，例如对外的
//!   能量端口、`/data merge`），以存档数据为准。
//!
//! # 开销
//!
//! 空闲的机器每 tick 只做十来次键查找和比较，不分配，不写方块实体（回答
//! `BlockEntityTickReply::Unchanged`，区块不变脏）。工作中的机器每 tick 进度和余额都变，要写两个
//! 键：键是就地改写的，本模组这边不分配；但 Horizon 在一个 tick 里第一次改方块实体数据时会把
//! 整份数据复制一遍留作回退（`ModBlockEntityView` 的 checkpoint），这部分避不开，见 PORTING.md。

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{LazyLock, Mutex, PoisonError};

use mod_api::{
    BlockEntityTickEvent, BlockEntityTickReply, Compound, Host, ItemStack, LevelRef, ServerHost,
    SoundSource, Tag,
};

use crate::core::platform::energy::hooks;
use crate::core::platform::nbt::{self, NbtKey};
use crate::core::prefab::inventory::MachineItemHandler;
use crate::core::prefab::inventory::consts::NBT_INVENTORY;
use crate::core::prefab::inventory::item_port;
use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::independent_si_energy::{Delta, PortSpec};
use crate::core::runtime::upgrade::ProcessCost;
use crate::ids;

use super::consts::{
    COMPLETE_SOUND_PITCH_BASE, COMPLETE_SOUND_PITCH_SPREAD, COMPLETE_SOUND_VOLUME,
    WORK_SOUND_PITCH, WORK_SOUND_VOLUME,
};
use super::energy_block::EnergyKeys;
use super::standard_machine::{
    BufferRule, MachineKeys, StandardMachine, StandardMachineSpec, StandardWork, TickInput,
    TickOutput,
};

/// 一种标准加工机：固定参数和机器专属的逻辑。Java: `AbstractStandardMachineBlockEntity` 的一个子类。
pub trait StandardMachineKind: Send + Sync + 'static {
    /// 固定参数。Java: 构造函数传给基类的实参
    fn spec(&self) -> StandardMachineSpec;

    /// 槽位布局和规则。Java: `slotLayout` / `itemHandler`
    fn item_handler(&self) -> &MachineItemHandler;

    /// 现在能不能做一次操作（有输入、有配方、输出放得下），不看电量。Java: `canWork()`
    fn can_work(&self, host: &dyn Host, items: &[Option<ItemStack>]) -> bool;

    /// 做一次操作：放出产物、消耗输入。做成了返回 `true`。Java: `doWork()` 里进度到头的部分
    fn finish_operation(&self, host: &dyn Host, items: &mut [Option<ItemStack>]) -> bool;

    /// 现在这份输入一次操作的开销。Java: `processCost()`
    fn process_cost(&self, _host: &dyn Host, _items: &[Option<ItemStack>]) -> ProcessCost {
        self.spec().base_cost()
    }

    /// 能量缓冲怎么定；默认是基类的“基础容量 + 一个周期的耗电”。
    /// Java: `getProcessingCapacity()`（打粉机等覆盖了它）
    fn buffer_rule(&self) -> BufferRule {
        BufferRule::Timing
    }

    /// 工作时每 40 tick 播一次的声音；默认没有。
    /// Java: `getWorkSound()`。它的默认值来自 `MachinePresentation.workSound()`，而本体在
    /// `CommonCoreBootstrap` 里把它配置成了 `() -> null`，所以标准机器在服务端不播工作声
    /// （循环音效是客户端按状态灯播的）。
    fn work_sound(&self) -> Option<&'static str> {
        None
    }
}

/// Java 版放物品栏的键，预先编码好。
fn inventory_key() -> &'static NbtKey {
    static KEY: LazyLock<NbtKey> = LazyLock::new(|| nbt::key(NBT_INVENTORY));
    &KEY
}

/// 把 [`StandardMachineKind`]（要 host 和槽位）接成纯逻辑要的 [`StandardWork`]。
/// 槽位先只读地借着；第一次真的要改（做成一次操作）时才复制一份。
struct HostWork<'a, K: ?Sized> {
    kind: &'a K,
    host: &'a dyn Host,
    base: &'a [Option<ItemStack>],
    changed: Option<Vec<Option<ItemStack>>>,
}

impl<K: StandardMachineKind + ?Sized> HostWork<'_, K> {
    fn items(&self) -> &[Option<ItemStack>] {
        self.changed.as_deref().unwrap_or(self.base)
    }
}

impl<K: StandardMachineKind + ?Sized> StandardWork for HostWork<'_, K> {
    fn can_work(&mut self) -> bool {
        self.kind.can_work(self.host, self.items())
    }

    fn finish_operation(&mut self) -> bool {
        let items = self.changed.get_or_insert_with(|| self.base.to_vec());
        self.kind.finish_operation(self.host, items)
    }

    fn process_cost(&self, _: &StandardMachineSpec) -> ProcessCost {
        self.kind.process_cost(self.host, self.items())
    }
}

/// [`MachineTable::tick_with_grid`] 的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridTickOutput {
    /// 要在世界里做的事（声音）。
    pub output: TickOutput,
    /// 要报给电网的端口参数（`hooks::publish`）。
    pub port: Option<PortSpec>,
    /// 要报给电网的余额。
    pub balance: EnergyAmount,
    /// 没能记进储能的进出（`hooks::record_loss`）。
    pub unapplied: Delta,
}

/// 一种机器在所有已加载位置上的实例。每种机器的 Part 持有一张。
#[derive(Default)]
pub struct MachineTable {
    machines: Mutex<HashMap<(LevelRef, [i32; 3]), StandardMachine>>,
}

impl MachineTable {
    /// 一张空表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 表里有几台机器。
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// 表是不是空的。
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(LevelRef, [i32; 3]), StandardMachine>> {
        // 机器的状态都是普通数据，上一次持锁的代码 panic 了也照常用。
        self.machines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 这个位置的机器不在了（区块卸载、方块被拆）：丢掉表里的实例。
    /// Java: 方块实体对象被回收。在 Part 的 `on_chunk_unloaded` 和 `affect_neighbors_after_removal`
    /// （`pre_remove_side_effects` 拿不到维度）里调用。
    pub fn forget(&self, level: LevelRef, pos: [i32; 3]) {
        self.lock().remove(&(level, pos));
    }

    /// 看一眼这个位置的机器（测试和诊断用）。
    pub fn peek<T>(
        &self,
        level: LevelRef,
        pos: [i32; 3],
        read: impl FnOnce(&StandardMachine) -> T,
    ) -> Option<T> {
        self.lock().get(&(level, pos)).map(read)
    }

    /// 一个服务器 tick，世界那边的读数由调用方给，没有电网的进出。返回要在世界里做的事（声音）。
    /// 见 [`Self::tick_with_grid`]。
    #[inline]
    pub fn tick_with<K: StandardMachineKind + ?Sized>(
        &self,
        kind: &K,
        host: &dyn Host,
        level: LevelRef,
        event: &mut BlockEntityTickEvent<'_>,
        input: TickInput,
    ) -> TickOutput {
        self.tick_with_grid(kind, host, level, event, input, Delta::default())
            .output
    }

    /// 一个服务器 tick，世界那边的读数和电网的进出（`hooks::take_delta` 的结果）由调用方给。
    /// 顺序是“端点要守的规矩”的 1–3 步中间那段：存档数据赢 → 记进出 → 干活 → 算要报的端口参数和
    /// 余额。报（`hooks::publish`）和记丢失由调用方做。
    ///
    /// 什么都没变时把 `event.reply` 设成 `Unchanged`，并且整个过程不通过可变引用碰方块实体。
    pub fn tick_with_grid<K: StandardMachineKind + ?Sized>(
        &self,
        kind: &K,
        host: &dyn Host,
        level: LevelRef,
        event: &mut BlockEntityTickEvent<'_>,
        input: TickInput,
        delta: Delta,
    ) -> GridTickOutput {
        let mut machines = self.lock();
        let mut dirty = false;
        let machine = match machines.entry((level, event.pos)) {
            Entry::Occupied(entry) => {
                let machine = entry.into_mut();
                // 存档数据被别的代码改过：以它为准。
                if machine.differs_from(&event.entity.nbt).unwrap_or(false) {
                    let _ = machine.adopt_saved(&event.entity.nbt);
                }
                machine
            }
            Entry::Vacant(entry) => {
                // 第一次见到这个位置：Java 的构造函数 + loadAdditional。
                dirty |= migrate_inventory(kind, host, event);
                let mut machine = StandardMachine::with_buffer(kind.spec(), kind.buffer_rule());
                let _ = machine.load(&event.entity.nbt);
                entry.insert(machine)
            }
        };

        // 电网送来的电先记进储能，这个 tick 就能用。Java 的引擎在上一个 tick 结束时直接改储能。
        // 记不进去（不该发生）的整个算作丢失。
        let unapplied = machine.energy.apply_delta(delta).unwrap_or(delta);

        let (output, changed_items) = {
            let mut work = HostWork {
                kind,
                host,
                base: &event.entity.items,
                changed: None,
            };
            let output = machine.tick(&mut work, input);
            (output, work.changed)
        };

        if let Some(items) = changed_items
            && event.entity.items != items
        {
            event.entity.items = items;
            dirty = true;
        }
        // 先比较，真的不同才写：写会让 Horizon 复制整份方块实体数据。
        if machine.differs_from(&event.entity.nbt).unwrap_or(false) {
            dirty |= machine.save(&mut event.entity.nbt).unwrap_or(false);
        }
        if !dirty {
            *event.reply = BlockEntityTickReply::Unchanged;
        }
        GridTickOutput {
            output,
            port: machine.energy.consumer_port_spec(),
            balance: machine.energy.balance(),
            unapplied,
        }
    }

    /// 一个服务器 tick：从 host 读世界时间和红石信号，跑 [`Self::tick_with`]，然后播声音。
    /// Java: `AbstractProcessingMachineBlockEntity.tick(level, pos, state, blockEntity)`
    pub fn tick<K: StandardMachineKind + ?Sized>(
        &self,
        kind: &K,
        host: &mut dyn ServerHost,
        event: &mut BlockEntityTickEvent<'_>,
    ) {
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let pos = event.pos;
        let input = TickInput {
            now: level.game_time(&*host).unwrap_or(0),
            powered: level.has_neighbor_signal(&*host, pos),
        };
        // 端点要守的规矩：取进出 → 干活 → 报余额和端口参数。
        let delta = hooks::take_delta(level, pos);
        let result = self.tick_with_grid(kind, &*host, level, event, input, delta);
        hooks::record_loss(result.unapplied);
        if let Some(spec) = result.port {
            hooks::publish(&*host, level, pos, spec, result.balance);
        }
        let output = result.output;
        // Java: `level.playSound(null, pos, …)`：在方块中心播。
        let [x, y, z] = pos;
        let center = [f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5];
        if output.work_sound
            && let Some(sound) = kind.work_sound()
        {
            level.play_sound(
                host,
                sound,
                center,
                SoundSource::Blocks,
                WORK_SOUND_VOLUME,
                WORK_SOUND_PITCH,
            );
        }
        if output.completion_cue {
            // Java 的音高是 `0.96F + level.random.nextFloat() * 0.08F`。这里先用范围的中点：
            // 怎么从 Horizon 取世界的随机数（并且像 Java 那样消耗它）还没确认，见 PORTING.md。
            let pitch = COMPLETE_SOUND_PITCH_BASE + COMPLETE_SOUND_PITCH_SPREAD / 2.0;
            level.play_sound(
                host,
                ids::sounds::MACHINE_COMPLETE,
                center,
                SoundSource::Blocks,
                COMPLETE_SOUND_VOLUME,
                pitch,
            );
        }
    }
}

/// 旧存档（Java 版）的物品栏在方块实体数据的 `inventory` 键里；Horizon 的物品在方块实体自己的
/// 槽位里。第一次 tick 时把它搬过去并删掉这个键。返回有没有改动方块实体。
///
/// 只在槽位全空时搬：槽位里已经有东西说明搬过了（或者这是 Horizon 上新放的机器），这时不动
/// 槽位，也不删这个键。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java loadAdditional
//       `itemHandler.deserializeNBT(registries, tag.getCompound("inventory"))`
fn migrate_inventory<K: StandardMachineKind + ?Sized>(
    kind: &K,
    host: &dyn Host,
    event: &mut BlockEntityTickEvent<'_>,
) -> bool {
    let key = inventory_key();
    let Some(Tag::Compound(saved)) = event.entity.nbt.get(key) else {
        return false;
    };
    if event.entity.items.iter().any(Option::is_some) {
        return false;
    }
    let mut stacks = event.entity.items.clone();
    item_port::load_inventory(host, kind.item_handler(), saved, &mut stacks);
    event.entity.items = stacks;
    event.entity.nbt.remove(key);
    true
}

/// 发给客户端的数据：能量的几个键加上进度。从存档数据里原样取（存档数据每 tick 都是最新的）。
/// 在 Part 的 `block_entity_update_tag` 里调用。
/// Java: `AbstractStandardMachineBlockEntity.getUpdateTag` 整条继承链
pub fn update_tag(spec: &StandardMachineSpec, saved: &Compound) -> Compound {
    let energy = EnergyKeys::get();
    let machine = MachineKeys::get();
    let mut tag = Compound::new();
    let mut copy = |key: &NbtKey| {
        if let Some(value) = saved.get(key) {
            tag.insert(key.clone(), value.clone());
        }
    };
    copy(&energy.energy);
    // Java: 小数部分只有归电网管的储能才发。
    if spec.network_controlled {
        copy(&energy.energy_fraction);
    }
    copy(&energy.cable_tier);
    copy(&energy.is_power_source);
    copy(&energy.power_output);
    copy(&machine.progress);
    copy(&machine.is_working);
    copy(&machine.operation_ticks);
    tag
}

#[cfg(test)]
mod tests;
