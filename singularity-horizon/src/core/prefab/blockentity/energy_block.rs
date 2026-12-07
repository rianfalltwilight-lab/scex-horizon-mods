//! 所有 EU 方块实体（机器、发电机、储能）共有的状态：储能、电源标志、远程开关、负荷优先级。
//! Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java
//!
//! 这里是纯数据和规则，不依赖 host。存档格式（键名、标签类型）和 Java 版逐项相同，1.21.1 的
//! 旧存档载入后这些键直接能读。
//!
//! 和 Java 的几处对应关系：
//! - Java 的基类字段 `isPowerSource` / `powerOutput` 和储能里的同名字段是两份，`setAsConsumer()`
//!   只清基类那一份。这里照样是两份。
//! - 对外的 FE / EU 额度账本（`FeLedger`，Java 的 `scexFe`）**不在这个结构里**：它的计数器是
//!   每 tick 的临时状态，不进存档；机器自己的 tick 也不经过它。它由对外端口那一侧保管
//!   （见 `machine_part.rs`）。存档里的 `scex_fe_uncertain_output` 键这里不读不写，原样保留。
//! - 电网端点的登记（`onLoad` / `setRemoved` 里的 `IndependentSiEnergy.changed`）属于电网引擎。

use std::sync::LazyLock;

use mod_api::{Compound, Tag};

use crate::core::api::energy::energy_packet_policy::EnergyPacketPolicy;
use crate::core::api::energy::grid::LoadPriority;
use crate::core::api::energy::storage::CableTier;
use crate::core::api::machine::machine_status::MachineStatus;
use crate::core::platform::nbt::{self, NbtDiff, NbtKey, NbtSink, NbtWrite};
use crate::core::runtime::energy::consts::{NBT_CABLE_TIER, NBT_ENERGY, NBT_ENERGY_FRACTION};
use crate::core::runtime::energy::energy_port::PortFaces;
use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::independent_si_energy::{Delta, PortSpec};
use crate::core::runtime::energy::{CustomEuEnergyStorage, EuStorageError};

use super::consts::{
    DEFAULT_CABLE_TIER, DEFAULT_CAPACITY, DEFAULT_MAX_EXTRACT, DEFAULT_MAX_RECEIVE,
    NBT_IS_POWER_SOURCE, NBT_LOAD_PRIORITY, NBT_POWER_OUTPUT, NBT_REMOTE_DISABLED,
};

/// 能量方块的存档键，预先编码好（每 tick 读写时不再分配）。
pub struct EnergyKeys {
    /// `energy`
    pub energy: NbtKey,
    /// `scex_energy_fraction`
    pub energy_fraction: NbtKey,
    /// `cable_tier`
    pub cable_tier: NbtKey,
    /// `is_power_source`
    pub is_power_source: NbtKey,
    /// `power_output`
    pub power_output: NbtKey,
    /// `remote_disabled`
    pub remote_disabled: NbtKey,
    /// `load_priority`
    pub load_priority: NbtKey,
}

impl EnergyKeys {
    /// 全局唯一的一份，第一次用到时编码。
    #[inline]
    pub fn get() -> &'static Self {
        static KEYS: LazyLock<EnergyKeys> = LazyLock::new(|| EnergyKeys {
            energy: nbt::key(NBT_ENERGY),
            energy_fraction: nbt::key(NBT_ENERGY_FRACTION),
            cable_tier: nbt::key(NBT_CABLE_TIER),
            is_power_source: nbt::key(NBT_IS_POWER_SOURCE),
            power_output: nbt::key(NBT_POWER_OUTPUT),
            remote_disabled: nbt::key(NBT_REMOTE_DISABLED),
            load_priority: nbt::key(NBT_LOAD_PRIORITY),
        });
        &KEYS
    }
}

/// 一个 EU 方块实体的能量状态。Java: `AbstractEnergyBlockEntity` 的字段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnergyBlock {
    /// Java: `energyStorage`
    pub storage: CustomEuEnergyStorage,
    /// Java: `isPowerSource`
    is_power_source: bool,
    /// Java: `powerOutput`
    power_output: i64,
    /// 被能源管理终端远程断开。Java: `remoteDisabled`
    remote_disabled: bool,
    /// Java: `loadPriority`
    load_priority: LoadPriority,
}

impl EnergyBlock {
    /// Java: `AbstractEnergyBlockEntity(pos, state, type, capacity, maxReceive, maxExtract, cableTier)`。
    ///
    /// `network_controlled` 是 Java 的 `IndependentSiEnergy.controls(state)`：这个方块归不归独立电网
    /// 管（除了两个容量为 0 的流体分配器，都归）。由调用方按方块给出。
    pub fn new(
        capacity: i64,
        max_receive: i64,
        max_extract: i64,
        cable_tier: CableTier,
        network_controlled: bool,
    ) -> Self {
        let mut storage =
            CustomEuEnergyStorage::new(capacity, max_receive, max_extract, cable_tier);
        // 新建的储能没有托管，这一步不会失败。
        let _ = storage.set_network_controlled(network_controlled);
        Self {
            storage,
            is_power_source: false,
            power_output: 0,
            remote_disabled: false,
            load_priority: LoadPriority::Normal,
        }
    }

    /// 默认参数：10000 EU，进出各 100 EU/t，LV。
    /// Java: `AbstractEnergyBlockEntity(pos, state, type)`
    #[inline]
    pub fn with_defaults(network_controlled: bool) -> Self {
        Self::new(
            DEFAULT_CAPACITY,
            DEFAULT_MAX_RECEIVE,
            DEFAULT_MAX_EXTRACT,
            DEFAULT_CABLE_TIER,
            network_controlled,
        )
    }

    // ------------------------------------------------------------ 电源 / 用电器

    /// Java: `setAsPowerSource(powerOutput)`（基类和储能两份都设）
    pub fn set_as_power_source(&mut self, power_output: i64) {
        self.is_power_source = true;
        self.power_output = power_output;
        self.storage.set_as_power_source(power_output);
    }

    /// Java: `setAsConsumer()`（只清基类这一份，储能里的不动）
    pub fn set_as_consumer(&mut self) {
        self.is_power_source = false;
        self.power_output = 0;
    }

    /// Java: `isPowerSource()`
    #[inline]
    pub const fn is_power_source(&self) -> bool {
        self.is_power_source
    }

    /// 不是电源时为 0。Java: `getPowerOutput()`
    #[inline]
    pub const fn power_output(&self) -> i64 {
        if self.is_power_source {
            self.power_output
        } else {
            0
        }
    }

    // ------------------------------------------------------------ 远程开关和优先级

    /// Java: `isRemotelyDisabled()`
    #[inline]
    pub const fn is_remotely_disabled(&self) -> bool {
        self.remote_disabled
    }

    /// 返回有没有变。变了的话调用方要标记保存，并通知电网这个端点的面变了
    /// （Java: `setChanged()`、`IndependentSiEnergy.conductorPortsChanged` / `changed`）。
    /// Java: `setRemotelyDisabled(disabled)`
    pub fn set_remotely_disabled(&mut self, disabled: bool) -> bool {
        if self.remote_disabled == disabled {
            return false;
        }
        self.remote_disabled = disabled;
        true
    }

    /// Java: `loadPriority()`
    #[inline]
    pub const fn load_priority(&self) -> LoadPriority {
        self.load_priority
    }

    /// 返回有没有变（变了的话调用方要标记保存）。新优先级从下一轮电网结算起生效。
    /// Java: `setLoadPriority(priority)`
    pub fn set_load_priority(&mut self, priority: LoadPriority) -> bool {
        if priority == self.load_priority {
            return false;
        }
        self.load_priority = priority;
        true
    }

    // ------------------------------------------------------------ 机器自己用电、发电

    /// 机器自己用电，不受输出速率限制。返回用掉的量。
    /// Java: `useEnergy(amount, simulate)` / `apiUseEnergy`
    #[inline]
    pub fn use_energy(&mut self, amount: i64, simulate: bool) -> i64 {
        self.storage.consume_energy_internal(amount, simulate)
    }

    /// 用掉 `amount`，不够时有多少用多少并返回 `false`。
    /// Java: `IUpgradableBlock.useEnergy(amount)` = `apiUseEnergy(amount, false) >= amount`
    #[inline]
    pub fn use_energy_fully(&mut self, amount: i64) -> bool {
        self.use_energy(amount, false) >= amount
    }

    /// 机器自己发电，不受输入速率限制。返回存下的量。
    /// Java: `generateEnergy(amount, simulate)` / `apiGenerateEnergy`
    ///
    /// Java 在这里还通知 `EnergyProductionListeners`（清洁能源进度用），那一步由调用方做。
    #[inline]
    pub fn generate_energy(&mut self, amount: i64, simulate: bool) -> i64 {
        self.storage.generate_energy_internal(amount, simulate)
    }

    /// 带小数的发电（只有归电网管的储能能用），返回存下的量。`eu` 不大于 0 或是 NaN 时为 0。
    /// Java: `produce(eu)`
    pub fn produce(&mut self, eu: f64) -> Result<f64, EuStorageError> {
        // Java: `if (!(eu > 0)) return 0;`
        if eu.is_nan() || eu <= 0.0 {
            return Ok(0.0);
        }
        let amount = EnergyAmount::from_double(eu)?;
        Ok(self
            .storage
            .generate_energy_exact(amount, false)?
            .to_double())
    }

    // ------------------------------------------------------------ 状态灯和端口

    /// 状态灯的默认算法：方块状态的运行标志（`lit` / `active` / `working` / `running` 里任何一个）
    /// 为真就是绿的，否则熄灭。加工机和发电机有自己更细的算法。
    /// Java: `machineStatus()`
    #[inline]
    pub const fn machine_status(run_flag: bool) -> MachineStatus {
        if run_flag {
            MachineStatus::Running
        } else {
            MachineStatus::Off
        }
    }

    /// 一个面对外是收电还是送电：能接线的面上，用电器收电，电源送电。
    /// Java: `LedgerEuPort.accepts()` / `emits()` 对普通机器的部分（`canConnect(side)`、
    /// `!isPowerSource()` / `isPowerSource()`）。
    ///
    /// Java 的同一处还有三种例外，各自的方块实体自己处理：导线两个都是 false；储能方块按面
    /// （`canConsumePowerFromSide` / `canProvidePowerFromSide`）；按需发电的电源还要看 `outputFaces()`。
    /// “方块实体还在、区块在 tick”（`live()`）由端口那一侧检查。
    #[inline]
    pub const fn port_faces(&self, can_connect: bool) -> PortFaces {
        PortFaces {
            accepts: can_connect && !self.is_power_source,
            emits: can_connect && self.is_power_source,
        }
    }

    // ------------------------------------------------------------ 电网

    /// 把电网的进出记进储能（“端点要守的规矩”第 1 步）。返回没记进去的部分：进账超出空间、
    /// 出账超过余额。Java 的引擎直接改储能，没有这一步。
    pub fn apply_delta(&mut self, delta: Delta) -> Result<Delta, EuStorageError> {
        let credited = self.storage.generate_energy_exact(delta.credit, false)?;
        let debited = self.storage.consume_energy_exact(delta.debit, false)?;
        Ok(Delta {
            credit: delta.credit.try_sub(credited)?,
            debit: delta.debit.try_sub(debited)?,
        })
    }

    /// 一个用电器（不是电源、不是储能方块）向电网报的端口参数。
    /// Java: IndependentSiEnergy.java `ports()` 对一台普通机器算出来的那一行：
    /// - 默认角色是“六面都是输入、没有输出”（`int inputs = 63, outputs = 0`）；`isPowerSource()`
    ///   为假，所以不走发电机那一支；
    /// - `&= connectFaces(faced)`（`IEnergyBlock.canConnect(side)`，基类六面全开）和
    ///   `&= electricalFaces`（不是线缆，六面全开）；被远程断开时两个都是 0；
    /// - 包策略 `packetPolicy`：不是 `IEnergySource`，包数 1；`partial = true`；包大小
    ///   `portPacket` = `tierReceiverLimit` = `getEffectiveCableTier().getPowerRating()`（不是登记的
    ///   发电机，`generatorPacket` 原样返回这个值）；
    /// - 受电端的包上限 `receiverLimit` = 同一个 `tierReceiverLimit`（`IEnergyBlock` 总有等级，
    ///   所以“标准加工机用 `quote.maxReceive()`”那一支走不到）；
    /// - 容量 `ownedCapacity` = `getEffectiveCapacity()`（加工机是 `getProcessingCapacity()`，也就是
    ///   储能现在的容量）；`quote.maxReceive()` = 储能的输入速率；
    /// - `isStorage` 为假（`BuiltinEnergyProfiles` 把加工机登记成 `Role.CONSUMER`，不是储能）；
    /// - 负荷优先级的序号。
    ///
    /// 等级用储能自己的（没有变压升级时就是机器的等级）。包策略只在包大小 <= 0 时构造失败，
    /// 这里不会发生；失败时给 `None`。
    pub fn consumer_port_spec(&self) -> Option<PortSpec> {
        let storage = &self.storage;
        let inputs = if self.remote_disabled { 0 } else { ALL_FACES };
        let packet = storage.cable_tier().power_rating();
        let policy = EnergyPacketPolicy::new(packet.max(1), 1, true).ok()?;
        Some(PortSpec {
            capacity: storage.capacity(),
            max_receive: storage.max_receive(),
            inputs,
            outputs: 0,
            policy,
            storage: false,
            dispatchable: false,
            tier: self.load_priority as u8,
            routing: 0,
            packet_limit: packet,
            overload_free: false,
        })
    }

    /// 向电网报的余额。
    #[inline]
    pub const fn balance(&self) -> EnergyAmount {
        self.storage.exact_amount()
    }

    // ------------------------------------------------------------ 存档

    /// 把状态写进方块实体数据。值没变的键不动；键已经存在时就地改写，不分配。
    /// 返回有没有任何键变了。有托管未结算时不能存。
    /// Java: `saveAdditional(tag, registries)`
    pub fn save(&self, tag: &mut Compound) -> Result<bool, EuStorageError> {
        let mut write = NbtWrite::new(tag);
        self.write(&mut write)?;
        Ok(write.changed)
    }

    /// 存档里的内容和现在的状态有没有不同（也就是 [`Self::save`] 会不会改动它）。不分配。
    pub fn differs_from(&self, tag: &Compound) -> Result<bool, EuStorageError> {
        let mut diff = NbtDiff::new(tag);
        self.write(&mut diff)?;
        Ok(diff.differs)
    }

    /// 存档里有哪些键、各是什么值。Java: `saveAdditional(tag, registries)`
    pub fn write<S: NbtSink>(&self, sink: &mut S) -> Result<(), EuStorageError> {
        let keys = EnergyKeys::get();
        let fraction = self.storage.saved_fraction()?;
        sink.put(&keys.energy, Tag::Long(self.storage.amount()));
        sink.put(&keys.energy_fraction, Tag::Long(fraction));
        sink.put_string(&keys.cable_tier, self.storage.cable_tier().name());
        sink.put(
            &keys.is_power_source,
            Tag::Byte(i8::from(self.is_power_source)),
        );
        sink.put(&keys.power_output, Tag::Long(self.power_output));
        if self.remote_disabled {
            sink.put(&keys.remote_disabled, Tag::Byte(1));
        } else {
            sink.remove(&keys.remote_disabled);
        }
        if self.load_priority == LoadPriority::Normal {
            sink.remove(&keys.load_priority);
        } else {
            sink.put_string(&keys.load_priority, self.load_priority.name());
        }
        Ok(())
    }

    /// 从方块实体数据读回状态。不分配。
    /// Java: `loadAdditional(tag, registries)`
    ///
    /// - `energy` 只认 long 和 int（更早的存档是 int）；别的类型或没有这个键时余额不动。
    /// - `is_power_source` 有这个键才读；`power_output` 是 long 才读。
    /// - `load_priority` 不认识的名字保持普通级。
    pub fn load(&mut self, tag: &Compound) -> Result<(), EuStorageError> {
        let keys = EnergyKeys::get();
        match tag.get(&keys.energy) {
            Some(Tag::Long(energy)) => self.storage.set_energy(*energy)?,
            Some(Tag::Int(energy)) => self.storage.set_energy(i64::from(*energy))?,
            _ => {}
        }
        self.storage
            .load_fraction(nbt::get_long_at(tag, &keys.energy_fraction))?;
        self.remote_disabled = nbt::get_bool_at(tag, &keys.remote_disabled);
        self.load_priority = match tag.get(&keys.load_priority) {
            Some(saved) => LoadPriority::VALUES
                .into_iter()
                .find(|priority| nbt::string_is(saved, priority.name()))
                .unwrap_or(LoadPriority::Normal),
            None => LoadPriority::Normal,
        };
        if tag.contains_key(&keys.is_power_source) {
            self.is_power_source = nbt::get_bool_at(tag, &keys.is_power_source);
        }
        if let Some(Tag::Long(power_output)) = tag.get(&keys.power_output) {
            self.power_output = *power_output;
        }
        Ok(())
    }

    /// 发给客户端的那部分。小数部分只有归电网管的储能才发。
    /// Java: `getUpdateTag(registries)`
    pub fn write_update_tag(&self, tag: &mut Compound) -> Result<(), EuStorageError> {
        let keys = EnergyKeys::get();
        nbt::put_at(tag, &keys.energy, Tag::Long(self.storage.amount()));
        if self.storage.network_controlled() {
            let fraction = self.storage.saved_fraction()?;
            nbt::put_at(tag, &keys.energy_fraction, Tag::Long(fraction));
        }
        nbt::put_string_at(tag, &keys.cable_tier, self.storage.cable_tier().name());
        nbt::put_at(
            tag,
            &keys.is_power_source,
            Tag::Byte(i8::from(self.is_power_source)),
        );
        nbt::put_at(tag, &keys.power_output, Tag::Long(self.power_output));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
