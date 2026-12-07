//! 标准加工机（打粉机、提取机、压缩机、电炉这一类）的状态和每 tick 的流程。
//! Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java（进度、工作声、完成提示音、
//!       红石控制、状态灯、存档）、
//!       core/prefab/blockentity/AbstractStandardMachineBlockEntity.java（`tickProduction`、计时、缓冲）
//!
//! 纯逻辑，不依赖 host。一台机器的一次 tick 是：
//! 1. 红石（或远程开关）不让工作 → 停工，进度保留。
//! 2. 否则 [`StandardMachine::tick`] 里的 `tickProduction`：
//!    - 不能工作（没有输入、没有配方、输出放不下）→ 进度清零、停工；
//!    - 电不够一个 tick → 停工，进度保留；
//!    - 否则扣一个 tick 的电、进度加一；进度到头时做一次操作（产出、消耗输入），进度回 0。
//! 3. 工作时每 40 tick 播一次工作声。
//!
//! 机器专属的部分（有没有配方、怎么产出）通过 [`StandardWork`] 给进来。
//!
//! **这一版只覆盖没有升级的机器。** Java 版同一条 tick 路径上还有这些，都还没搬，各自依赖还没有的
//! 东西（升级物品、电池槽放电、相邻容器）：超频和它带来的“一个 tick 多次操作”、工作周期升级和
//! `MachineWorkStart/CompleteEvent`、储能 / 变压 / 红石反转升级、电池槽放电（`handleBatterySlot`）、
//! 弹出 / 抽入升级（`handleAutomationUpgrades`）、无线充电、空闲休眠（`MachineSleep`）。
//! 详见 PORTING.md“方块实体基类”。

use std::sync::LazyLock;

use mod_api::{Compound, Tag};

use crate::core::api::energy::storage::CableTier;
use crate::core::api::machine::machine_status::MachineStatus;
use crate::core::platform::nbt::{self, NbtDiff, NbtKey, NbtSink, NbtWrite};
use crate::core::runtime::energy::EuStorageError;
use crate::core::runtime::upgrade::{ProcessCost, StandardProcessingTiming};

use super::consts::{
    COMPLETE_SOUND_COOLDOWN, NBT_IS_WORKING, NBT_OPERATION_TICKS, NBT_OVERCLOCK_THROTTLE,
    NBT_PROGRESS, NEVER, OVERCLOCK_THROTTLE_FULL, WORK_SOUND_INTERVAL,
};
use super::energy_block::{EnergyBlock, EnergyKeys};

/// 加工机自己的存档键，预先编码好。
pub struct MachineKeys {
    /// `progress`
    pub progress: NbtKey,
    /// `is_working`
    pub is_working: NbtKey,
    /// `scex_oc_throttle`
    pub overclock_throttle: NbtKey,
    /// `scex_operation_ticks`
    pub operation_ticks: NbtKey,
}

impl MachineKeys {
    /// 全局唯一的一份，第一次用到时编码。
    #[inline]
    pub fn get() -> &'static Self {
        static KEYS: LazyLock<MachineKeys> = LazyLock::new(|| MachineKeys {
            progress: nbt::key(NBT_PROGRESS),
            is_working: nbt::key(NBT_IS_WORKING),
            overclock_throttle: nbt::key(NBT_OVERCLOCK_THROTTLE),
            operation_ticks: nbt::key(NBT_OPERATION_TICKS),
        });
        &KEYS
    }
}

/// 一种标准加工机的固定参数。Java: `AbstractStandardMachineBlockEntity` 构造函数的实参。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StandardMachineSpec {
    /// 基础缓冲，EU。实际容量还要加上一个周期的耗电。Java: `capacity`（`baseCapacity`）
    pub capacity: i64,
    /// 基础输入速率，EU/t。Java: `maxReceive`（`baseMaxReceive`）
    pub max_receive: i64,
    /// 输出速率，EU/t（加工机一般是 0）。Java: `maxExtract`
    pub max_extract: i64,
    /// 一次操作的基础时间，tick。Java: `duration`（`baseMaxProgress`）
    pub duration: i32,
    /// 工作时的基础功率，EU/t。Java: `energyPerTick`
    pub energy_per_tick: i64,
    /// 电压等级。Java: `tier`
    pub cable_tier: CableTier,
    /// 归不归独立电网管。Java: `IndependentSiEnergy.controls(state)`
    pub network_controlled: bool,
}

impl StandardMachineSpec {
    /// 不看输入时一次操作的开销。Java: `processCost()` 的默认实现
    /// `ProcessCost.fixed(baseMaxProgress, energyPerTick)`
    #[inline]
    pub const fn base_cost(&self) -> ProcessCost {
        ProcessCost::fixed(self.duration, self.energy_per_tick)
    }
}

/// 能量缓冲（储能容量）怎么定。Java: `getProcessingCapacity()` 和子类对它的覆盖
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BufferRule {
    /// 基础容量 + 一个周期的耗电。Java: `AbstractStandardMachineBlockEntity.getProcessingCapacity()`
    /// = `timing.bufferWithStorage(baseCapacity, 0)`（没有升级时）
    #[default]
    Timing,
    /// 基础容量 + 最难的一次操作的能量（EU），不跟着输入变（换输入时不丢已存的电）。
    /// Java: `mio_icif_powder_elc.getProcessingCapacity()` =
    /// `baseCapacity + 0 + max(ceil(frozenOperationEnergy(MAX_OPERATION_ENERGY × 1 × 1)), parallelBufferExtra())`；
    /// 没有超频时 `frozenOperationEnergy` 原样返回、`parallelBufferExtra()` 是 0
    MaxOperation(i64),
}

/// 机器专属的部分。Java: 子类覆盖的 `canWork()`、`doWork()`、`processCost()`。
pub trait StandardWork {
    /// 现在能不能做一次操作：有输入、有配方、输出放得下。**不看电量**（Java 的 `canWork()` 里的
    /// `hasEnoughEnergy()` 在 `tickProduction` 调用它时总是 true，电量由 `tickProduction` 自己查）。
    /// Java: `canWork()`
    fn can_work(&mut self) -> bool;

    /// 进度到头了：做一次操作（放出产物、消耗输入）。做成了返回 `true`
    /// （Java 的 `doWork()` 走到了 `finishWork()`）。
    /// Java: `doWork()` 在 `progress >= maxProgress` 时的部分
    fn finish_operation(&mut self) -> bool;

    /// 现在这份输入一次操作的开销；跟着输入变（配方自己写了时间和功率的机器）。
    /// Java: `processCost()`
    fn process_cost(&self, spec: &StandardMachineSpec) -> ProcessCost {
        spec.base_cost()
    }
}

/// 一次 tick 的输入：世界那边的两个读数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickInput {
    /// 世界时间。Java: `level.getGameTime()`
    pub now: i64,
    /// 有没有红石信号。Java: `redstoneSignal()`（`level.hasNeighborSignal(pos)`）
    pub powered: bool,
}

/// 一次 tick 之后要在世界里做的事。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickOutput {
    /// 播工作声。Java: `level.playSound(null, pos, getWorkSound(), SoundSource.BLOCKS, 0.5F, 1.0F)`
    pub work_sound: bool,
    /// 播完成提示音。Java: `playCompletionCue()`
    pub completion_cue: bool,
    /// 这个 tick 做成了几次操作。Java: `finishedOperations` 的增量
    pub finished: u32,
    /// Java 在这个 tick 里调用了 `setChanged()`（比较器要重新读）。
    pub set_changed: bool,
}

/// 一台标准加工机。Java: `AbstractStandardMachineBlockEntity` 实例的字段（没有升级的那部分）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandardMachine {
    spec: StandardMachineSpec,
    /// 容量的规则。Java: `getProcessingCapacity()` 的覆盖
    buffer: BufferRule,
    /// Java: `AbstractEnergyBlockEntity` 的部分
    pub energy: EnergyBlock,
    /// Java: `progress`（进存档）
    progress: i32,
    /// Java: `isWorking`（进存档）
    is_working: bool,
    /// Java: `overclockThrottle`（进存档；超频还没搬，这里只是原样保存）
    overclock_throttle: i32,
    /// Java: `maxProgress`（一个周期多少 tick；存档里是 `scex_operation_ticks`）
    max_progress: i32,
    /// Java: `timing`
    timing: StandardProcessingTiming,
    /// Java: `timedCost`
    timed_cost: ProcessCost,
    /// Java: `workSoundTick`（不进存档）
    work_sound_tick: i32,
    /// Java: `lastCompleteSound`（不进存档）
    last_complete_sound: i64,
    /// Java: `lastFinishTick`（不进存档）
    last_finish_tick: i64,
}

impl StandardMachine {
    /// 一台新放下的机器。Java: 构造函数，加上第一次 `recalculateUpgradeStats()`（没有升级）。
    #[inline]
    pub fn new(spec: StandardMachineSpec) -> Self {
        Self::with_buffer(spec, BufferRule::Timing)
    }

    /// 同 [`Self::new`]，容量按 `buffer` 定。
    pub fn with_buffer(spec: StandardMachineSpec, buffer: BufferRule) -> Self {
        let mut energy = EnergyBlock::new(
            spec.capacity,
            spec.max_receive,
            spec.max_extract,
            spec.cable_tier,
            spec.network_controlled,
        );
        // Java: AbstractProcessingMachineBlockEntity 构造函数里的 `setAsConsumer()`
        energy.set_as_consumer();
        let cost = spec.base_cost();
        let timing = StandardProcessingTiming::without_upgrades(cost.ticks(), cost.power());
        let mut machine = Self {
            spec,
            buffer,
            energy,
            progress: 0,
            is_working: false,
            overclock_throttle: OVERCLOCK_THROTTLE_FULL,
            max_progress: timing.ticks,
            timing,
            timed_cost: cost,
            work_sound_tick: 0,
            last_complete_sound: NEVER,
            last_finish_tick: NEVER,
        };
        machine.apply_buffer();
        machine
    }

    // ------------------------------------------------------------ 读

    /// Java: `getProgress()`
    #[inline]
    pub const fn progress(&self) -> i32 {
        self.progress
    }

    /// Java: `getMaxProgress()`
    #[inline]
    pub const fn max_progress(&self) -> i32 {
        self.max_progress
    }

    /// Java: `isWorking()`
    #[inline]
    pub const fn is_working(&self) -> bool {
        self.is_working
    }

    /// 这种机器的固定参数。
    #[inline]
    pub const fn spec(&self) -> &StandardMachineSpec {
        &self.spec
    }

    /// 现在的计时。Java: `timing`
    #[inline]
    pub const fn timing(&self) -> StandardProcessingTiming {
        self.timing
    }

    /// 工作时每 tick 耗电，EU。Java: `getEffectiveEnergyPerTick()`（没有周期系数时）
    #[inline]
    pub const fn effective_energy_per_tick(&self) -> i64 {
        self.timing.energy_per_tick
    }

    /// 进度的百分比，0 到 100。Java: `getWorkProgress()`
    #[inline]
    pub const fn work_progress(&self) -> i32 {
        if self.max_progress <= 0 {
            0
        } else {
            // Java 的 int 乘法溢出时回绕。
            self.progress.wrapping_mul(100) / self.max_progress
        }
    }

    /// 给界面看的进度：刚做完一次操作的那一两个 tick 显示满格，不然很快的机器进度条看起来不动。
    /// Java: `getDisplayProgress()`
    #[inline]
    pub const fn display_progress(&self, now: i64) -> i32 {
        if self.progress == 0 && now - self.last_finish_tick <= 1 {
            self.max_progress
        } else {
            self.progress
        }
    }

    /// 电够不够一个 tick。Java: `hasEnoughEnergy()`
    #[inline]
    pub const fn has_enough_energy(&self) -> bool {
        self.energy.storage.amount() >= self.timing.energy_per_tick
    }

    /// 红石和远程开关让不让工作：被远程断开时不让；否则没有红石信号才让。
    /// Java: `canWorkRedstone()`（没有红石反转升级时）
    #[inline]
    pub const fn can_work_redstone(&self, powered: bool) -> bool {
        !self.energy.is_remotely_disabled() && !powered
    }

    /// 正面状态灯：工作中是绿；被红石停掉、有输入有电却跑不了（输出满、没配方）、没输入但有电
    /// 是红；有输入（或者不需要输入）但电不够是琥珀色；空着又没电是熄灭。
    /// Java: `AbstractProcessingMachineBlockEntity.machineStatus()`
    ///
    /// `has_input_slots` 是机器有没有输入槽，`has_input` 是输入槽里有没有东西。
    pub const fn machine_status(
        &self,
        run_flag: bool,
        powered: bool,
        has_input_slots: bool,
        has_input: bool,
    ) -> MachineStatus {
        if self.is_working || run_flag {
            return MachineStatus::Running;
        }
        if !self.can_work_redstone(powered) {
            return MachineStatus::Blocked;
        }
        let stored = self.energy.storage.amount();
        // Java: `Math.max(1, normalTickEnergy())`
        let need = if self.timing.energy_per_tick < 1 {
            1
        } else {
            self.timing.energy_per_tick
        };
        if !has_input_slots || has_input {
            if stored < need {
                MachineStatus::NoPower
            } else {
                MachineStatus::Blocked
            }
        } else if stored > 0 {
            MachineStatus::Blocked
        } else {
            MachineStatus::Off
        }
    }

    // ------------------------------------------------------------ 计时和缓冲

    /// 按现在的计时设容量和输入速率。
    /// Java: `recalculateUpgradeStats()` 的后半段：`setCapacity(getProcessingCapacity())`、
    /// `setMaxReceive(getEffectiveMaxReceive())`（没有升级时）。
    ///
    /// Java 只在升级槽变化、读档、改超频滑块时重算；配方开销跟着输入变（[`Self::retime`]）时不重算。
    fn apply_buffer(&mut self) {
        // Java: AbstractStandardMachineBlockEntity.getProcessingCapacity =
        //       `timing.bufferWithStorage(baseCapacity, upgradeStats.getEnergyStorageCount())`
        let capacity = match self.buffer {
            BufferRule::Timing => self.timing.buffer_with_storage(self.spec.capacity, 0),
            BufferRule::MaxOperation(energy) => self.spec.capacity.saturating_add(energy),
        };
        self.energy.storage.set_capacity(capacity);
        // Java: getEffectiveMaxReceive = `Math.max(baseMaxReceive, getEffectiveCableTier().getPowerRating())`
        let max_receive = self
            .spec
            .max_receive
            .max(self.spec.cable_tier.power_rating());
        self.energy.storage.set_max_receive(max_receive);
    }

    /// 开销变了：重新计时，已有的进度按新旧周期长度的比例换算。
    /// Java: `AbstractStandardMachineBlockEntity.updateProcessingParameters()`
    fn retime(&mut self, cost: ProcessCost) {
        if cost == self.timed_cost {
            return;
        }
        self.timed_cost = cost;
        self.timing = StandardProcessingTiming::without_upgrades(cost.ticks(), cost.power());
        let previous = self.max_progress;
        self.max_progress = self.timing.ticks;
        if previous > 0 && previous != self.max_progress {
            // Java: `(int) Math.min(maxProgress - 1L, (long) ((double) progress * maxProgress / previousLength))`
            let scaled = (f64::from(self.progress) * f64::from(self.max_progress)
                / f64::from(previous)) as i64;
            self.progress = scaled.min(i64::from(self.max_progress) - 1) as i32;
        }
    }

    // ------------------------------------------------------------ tick

    /// 一个服务器 tick。Java: `AbstractProcessingMachineBlockEntity.tick(level, pos, state, blockEntity)`
    pub fn tick<W: StandardWork + ?Sized>(&mut self, work: &mut W, input: TickInput) -> TickOutput {
        let mut output = TickOutput::default();
        if self.can_work_redstone(input.powered) {
            self.tick_production(work, input.now, &mut output);
        } else {
            self.stop_work();
        }
        // 工作声：工作时每 WORK_SOUND_INTERVAL 个 tick 一次。
        if self.is_working {
            self.work_sound_tick += 1;
            if self.work_sound_tick >= WORK_SOUND_INTERVAL {
                self.work_sound_tick = 0;
                output.work_sound = true;
            }
        } else {
            self.work_sound_tick = 0;
        }
        output
    }

    /// Java: `AbstractStandardMachineBlockEntity.tickProduction()`（不并行、没有工作周期升级）
    fn tick_production<W: StandardWork + ?Sized>(
        &mut self,
        work: &mut W,
        now: i64,
        output: &mut TickOutput,
    ) {
        // 开销跟着输入变的机器：输入换了就重新计时。
        self.retime(work.process_cost(&self.spec));
        // 断电时也检查输入和输出：配方不成立就清进度；配方成立只是没电，进度保留。
        if !work.can_work() {
            output.set_changed |= self.progress != 0 || self.is_working;
            self.progress = 0;
            self.stop_work();
            return;
        }
        if !self.has_enough_energy() {
            output.set_changed |= self.is_working;
            self.stop_work();
            return;
        }
        if !self.consume_energy() {
            self.stop_work();
            return;
        }
        self.is_working = true;
        self.progress += 1;
        if self.progress < self.max_progress {
            return;
        }
        // 一个周期到头：做 `timing.operations` 次操作，每次都重新检查配方、输入数量和输出空间。
        for _ in 0..self.timing.operations {
            if !work.can_work() {
                break;
            }
            self.progress = self.max_progress;
            if work.finish_operation() {
                self.finish_work(now, output);
            }
        }
        self.progress = 0;
        self.is_working = true;
        output.set_changed = true;
    }

    /// Java: `stopWork()`
    #[inline]
    fn stop_work(&mut self) {
        self.is_working = false;
    }

    /// 扣一个 tick 的电。Java: `consumeEnergy()`
    #[inline]
    fn consume_energy(&mut self) -> bool {
        let wanted = self.timing.energy_per_tick;
        self.energy.use_energy(wanted, false) >= wanted
    }

    /// Java: `finishWork()`
    fn finish_work(&mut self, now: i64, output: &mut TickOutput) {
        output.finished += 1;
        self.progress = 0;
        self.is_working = false;
        self.last_finish_tick = now;
        // Java: playCompletionCue()：同一台机器每 COMPLETE_SOUND_COOLDOWN 个 tick 最多一次。
        if now - self.last_complete_sound >= COMPLETE_SOUND_COOLDOWN {
            self.last_complete_sound = now;
            output.completion_cue = true;
        }
    }

    // ------------------------------------------------------------ 存档

    /// 存档里有哪些键、各是什么值（能量的部分加上加工机自己的）。
    /// Java: `AbstractStandardMachineBlockEntity.saveAdditional` 整条继承链
    ///
    /// 物品栏不在这里：Horizon 把它放在方块实体自己的槽位里。Java 版另外几个键
    /// （`scex_item_output_pending`、`scex_item_input_pending`、`scex_work_cycle`、流体缓冲）属于
    /// 还没搬的功能，这里不读不写，存档里有的话原样留着。
    pub fn write<S: NbtSink>(&self, sink: &mut S) -> Result<(), EuStorageError> {
        let keys = MachineKeys::get();
        self.energy.write(sink)?;
        sink.put(&keys.progress, Tag::Int(self.progress));
        sink.put(&keys.is_working, Tag::Byte(i8::from(self.is_working)));
        if self.overclock_throttle == OVERCLOCK_THROTTLE_FULL {
            sink.remove(&keys.overclock_throttle);
        } else {
            sink.put(&keys.overclock_throttle, Tag::Int(self.overclock_throttle));
        }
        sink.put(&keys.operation_ticks, Tag::Int(self.max_progress));
        Ok(())
    }

    /// 写进方块实体数据，返回有没有任何键变了。
    pub fn save(&self, tag: &mut Compound) -> Result<bool, EuStorageError> {
        let mut write = NbtWrite::new(tag);
        self.write(&mut write)?;
        Ok(write.changed)
    }

    /// 存档里的内容和现在的状态有没有不同。不分配。
    pub fn differs_from(&self, tag: &Compound) -> Result<bool, EuStorageError> {
        let mut diff = NbtDiff::new(tag);
        self.write(&mut diff)?;
        Ok(diff.differs)
    }

    /// 读档。不进存档的字段（工作声计时、提示音冷却）不动。
    /// Java: `AbstractStandardMachineBlockEntity.loadAdditional` 整条继承链
    pub fn load(&mut self, tag: &Compound) -> Result<(), EuStorageError> {
        let keys = MachineKeys::get();
        // AbstractEnergyBlockEntity.loadAdditional
        self.energy.load(tag)?;
        // AbstractProcessingMachineBlockEntity.loadAdditional
        self.overclock_throttle = if tag.contains_key(&keys.overclock_throttle) {
            nbt::get_int_at(tag, &keys.overclock_throttle).clamp(0, OVERCLOCK_THROTTLE_FULL)
        } else {
            OVERCLOCK_THROTTLE_FULL
        };
        if tag.contains_key(&keys.progress) {
            self.progress = nbt::get_int_at(tag, &keys.progress);
        }
        if tag.contains_key(&keys.is_working) {
            self.is_working = nbt::get_bool_at(tag, &keys.is_working);
        }
        // `recalculateUpgradeStats()`：容量和输入速率按现在的计时。
        self.apply_buffer();
        // 能量基类先于升级读档；这里按最终的容量再读一次，超过容量的余额保留。
        // Java: `if (tag.contains("energy", Tag.TAG_ANY_NUMERIC)) { … }`
        let energy_keys = EnergyKeys::get();
        if let Some(saved) = tag.get(&energy_keys.energy).and_then(nbt::numeric_as_long) {
            self.energy.storage.set_energy_keeping_excess(saved)?;
        }
        self.energy
            .storage
            .load_fraction(nbt::get_long_at(tag, &energy_keys.energy_fraction))?;
        // AbstractStandardMachineBlockEntity.restoreTaggedProgress：新存档写明了进度属于多长的周期，
        // 按比例换算到现在的周期；没有这个键的旧存档进度原样用。
        if let Some(Tag::Int(saved_duration)) = tag.get(&keys.operation_ticks) {
            let saved_duration = i64::from((*saved_duration).max(1));
            let saved_progress = i64::from(nbt::get_int_at(tag, &keys.progress).max(0));
            let scaled = saved_progress * i64::from(self.max_progress) / saved_duration;
            self.progress = scaled.min(i64::from(self.max_progress) - 1) as i32;
        }
        Ok(())
    }

    /// 存档数据在两个 tick 之间被别的代码改过（对外的能量端口、能源管理终端、`/data merge`）：
    /// 把进存档的字段按它重新读一遍。和 [`Self::load`] 不同，这里不重算缓冲、不换算进度，
    /// 不进存档的字段也不动：机器还是原来那一台，只是这些值被人改了。不分配。
    ///
    /// Java 里没有对应的方法：那边别的代码直接改方块实体对象的字段。
    pub fn adopt_saved(&mut self, tag: &Compound) -> Result<(), EuStorageError> {
        let keys = MachineKeys::get();
        self.energy.load(tag)?;
        self.overclock_throttle = if tag.contains_key(&keys.overclock_throttle) {
            nbt::get_int_at(tag, &keys.overclock_throttle).clamp(0, OVERCLOCK_THROTTLE_FULL)
        } else {
            OVERCLOCK_THROTTLE_FULL
        };
        if tag.contains_key(&keys.progress) {
            self.progress = nbt::get_int_at(tag, &keys.progress);
        }
        if tag.contains_key(&keys.is_working) {
            self.is_working = nbt::get_bool_at(tag, &keys.is_working);
        }
        Ok(())
    }

    /// 发给客户端的那部分。
    /// Java: `AbstractStandardMachineBlockEntity.getUpdateTag` 整条继承链
    /// （能量的部分 + `progress`、`is_working`、`scex_operation_ticks`；物品栏默认不发）
    pub fn write_update_tag(&self, tag: &mut Compound) -> Result<(), EuStorageError> {
        let keys = MachineKeys::get();
        self.energy.write_update_tag(tag)?;
        nbt::put_at(tag, &keys.progress, Tag::Int(self.progress));
        nbt::put_at(tag, &keys.is_working, Tag::Byte(i8::from(self.is_working)));
        nbt::put_at(tag, &keys.operation_ticks, Tag::Int(self.max_progress));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
