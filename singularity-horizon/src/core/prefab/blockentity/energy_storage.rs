//! 储能方块（BatBox、CESU、MFE、MFSU……）的状态：正面输出、其余面输入，红石模式控制输出，以及
//! 它向电网报的端口参数（`PortSpec`）。
//! Java: core/prefab/blockentity/AbstractEnergyStorageBlockEntity.java、
//!       core/runtime/energy/IndependentSiEnergy.java `ports()` / `packetPolicy` / `portPacket` /
//!       `tierReceiverLimit` / `receiverLimit` / `isStorage` 里和储能方块有关的部分
//!
//! 这里是纯数据和规则，不依赖 host。和 Horizon 打交道的部分（方块实体的 tick、对外能量端口）在
//! 各个储能方块的 Part 里（第一个是 `src/blockentity/batbox.rs`）。
//!
//! **没搬**（各自跟对应功能走，见 PORTING.md 3.1）：
//! - 电池组（`StorageBank`，0.1.11.268：相邻同等级的箱子合成一组、均摊能量、共享包数）。没有电池组时
//!   Java 的 `bankAmount()` / `bankCapacity()` 就是自己的余额和容量，`bankMemberAt(side)` 是假，
//!   `getPacketCount()` 是 1，这里按这个写。
//! - 充电槽 / 放电槽（`Items` 键、`processBattery`、`chargeItems`），存档里的 `Items` 键不读不写、原样保留。
//! - 红石输出（`shouldEmitRedstone`、`getRedstoneSignalStrength`、`checkRedstoneOutputChange`）。
//! - 界面、扳手、充电板、FE 推送桥（`scexFeBridge().push()`：归电网管的箱子 Java 里也不推）。

use std::sync::LazyLock;

use mod_api::{Compound, Tag};

use crate::core::api::energy::energy_packet_policy::EnergyPacketPolicy;
use crate::core::api::energy::storage::CableTier;
use crate::core::platform::nbt::{self, NbtDiff, NbtKey, NbtSink, NbtWrite};
use crate::core::runtime::energy::EuStorageError;
use crate::core::runtime::energy::energy_port::PortFaces;
use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::independent_si_energy::{Delta, PortSpec};

use super::consts::{CLASSIC_THRESHOLD_PACKETS, NBT_REDSTONE_MODE, REDSTONE_MODES};
use super::energy_block::EnergyBlock;

/// 没有朝向属性时的输出面：北（面序号 2）。
/// Java: `AbstractEnergyStorageBlockEntity.getOutputSide()` 的 `return Direction.NORTH`
pub const DEFAULT_OUTPUT_FACE: u8 = 2;

/// 一种储能方块的固定参数。Java: 子类传给 `AbstractEnergyStorageBlockEntity` 构造函数的实参，
/// 以及 `usesClassicRedstoneThresholds()`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageSpec {
    /// 容量，EU。
    pub capacity: i64,
    /// 输入速率，EU/t。
    pub max_receive: i64,
    /// 输出速率，EU/t（也是 Java 的 `baseExtract`）。
    pub max_extract: i64,
    /// 电压等级。
    pub tier: CableTier,
    /// 红石模式用经典阈值（只有实测过的四种经典储能方块）。
    pub classic_thresholds: bool,
}

/// 储能方块的存档键，预先编码好。
struct StorageKeys {
    redstone_mode: NbtKey,
}

fn keys() -> &'static StorageKeys {
    static KEYS: LazyLock<StorageKeys> = LazyLock::new(|| StorageKeys {
        redstone_mode: nbt::key(NBT_REDSTONE_MODE),
    });
    &KEYS
}

/// 一个储能方块实体的状态。Java: `AbstractEnergyStorageBlockEntity` 的字段（没有电池组和物品栏）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnergyStorageBlock {
    /// 能量方块的公共状态（余额、速率、远程开关、负荷优先级）。
    pub energy: EnergyBlock,
    /// Java: `redstoneMode`（0–7）
    redstone_mode: i8,
    /// 这个 tick 有没有红石信号（只在模式 5–7 读）。Java: `hasRedstoneInput`
    has_redstone_input: bool,
    /// Java: `baseExtract`（构造时的输出速率）
    base_extract: i64,
    /// Java: `usesClassicRedstoneThresholds()`
    classic_thresholds: bool,
}

/// 储能方块 tick 一次要从世界读的东西。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageTickInput {
    /// 方块状态的朝向（面序号）；没有朝向属性是 `None`。
    pub facing: Option<u8>,
    /// 有没有邻居给红石信号。只有 [`EnergyStorageBlock::needs_signal`] 为真时调用方才需要去读。
    pub signal: bool,
    /// 上次对账以来电网给它的进出（`hooks::take_delta`）。
    pub delta: Delta,
}

impl EnergyStorageBlock {
    /// Java: `AbstractEnergyStorageBlockEntity(pos, state, type, capacity, maxReceive, maxExtract, cableTier)`
    /// （储能方块都归电网管：`IndependentSiEnergy.controls(state)` 只排除两个流体分配器）
    pub fn new(spec: StorageSpec) -> Self {
        Self {
            energy: EnergyBlock::new(
                spec.capacity,
                spec.max_receive,
                spec.max_extract,
                spec.tier,
                true,
            ),
            redstone_mode: 0,
            has_redstone_input: false,
            base_extract: spec.max_extract,
            classic_thresholds: spec.classic_thresholds,
        }
    }

    /// 按存档数据建一份。
    pub fn from_saved(spec: StorageSpec, tag: &Compound) -> Result<Self, EuStorageError> {
        let mut block = Self::new(spec);
        block.load(tag)?;
        Ok(block)
    }

    // ------------------------------------------------------------ 红石

    /// Java: `getRedstoneMode()`
    #[inline]
    pub const fn redstone_mode(&self) -> i8 {
        self.redstone_mode
    }

    /// 返回有没有变。超出 0–7 的值不收。Java: `setRedstoneMode(mode)`
    pub fn set_redstone_mode(&mut self, mode: i8) -> bool {
        if (0..REDSTONE_MODES).contains(&mode) && mode != self.redstone_mode {
            self.redstone_mode = mode;
            return true;
        }
        false
    }

    /// 这个模式要不要读红石信号（只有 5、6、7 读）。Java: `updateRedstoneInput` 的
    /// `if (this.redstoneMode < 5 || this.redstoneMode > 7)`
    #[inline]
    pub const fn needs_signal(&self) -> bool {
        self.redstone_mode >= 5 && self.redstone_mode <= 7
    }

    /// Java: `updateRedstoneInput(level, pos)`（`signal` 是 `level.hasNeighborSignal(pos)`）
    #[inline]
    pub fn update_redstone_input(&mut self, signal: bool) {
        self.has_redstone_input = self.needs_signal() && signal;
    }

    /// Java: `hasRedstoneInput()`
    #[inline]
    pub const fn has_redstone_input(&self) -> bool {
        self.has_redstone_input
    }

    /// 现在该不该向外送电。Java: `shouldEmitEnergy()`（电池组的余额和容量就是自己的）
    pub fn should_emit_energy(&self) -> bool {
        let storage = &self.energy.storage;
        match self.redstone_mode {
            // 有红石信号时停止输出。
            5 => !self.has_redstone_input,
            // 有红石信号时只放出接近满的那部分。
            6 if self.has_redstone_input => {
                if self.classic_thresholds {
                    let threshold = storage.capacity().saturating_sub(
                        CLASSIC_THRESHOLD_PACKETS.saturating_mul(self.base_extract),
                    );
                    storage.amount() > threshold
                } else {
                    storage.amount() >= storage.capacity()
                }
            }
            // 只有有红石信号时输出。
            7 => self.has_redstone_input,
            _ => true,
        }
    }

    /// Java: `updateEnergyOutput()`
    #[inline]
    pub fn update_energy_output(&mut self) {
        let emit = self.should_emit_energy();
        self.energy.storage.set_output_enabled(emit);
    }

    // ------------------------------------------------------------ 电网

    /// 把电网的进出记进储能。返回没记进去的部分：进账超出空间（不该发生：电网按报上的空间送电）、
    /// 出账超过余额（两次对账之间别的代码把余额改小了）。Java 的引擎直接改储能，没有这一步。
    pub fn apply_delta(&mut self, delta: Delta) -> Result<Delta, EuStorageError> {
        let storage = &mut self.energy.storage;
        let credited = storage.generate_energy_exact(delta.credit, false)?;
        let debited = storage.consume_energy_exact(delta.debit, false)?;
        Ok(Delta {
            credit: delta.credit.try_sub(credited)?,
            debit: delta.debit.try_sub(debited)?,
        })
    }

    /// 输出面（面序号）。Java: `getOutputSide()`：`FACING`，没有就北。
    /// （`HORIZONTAL_FACING` 那一支由调用方读方块状态时一起处理：它把两种属性都当成 `facing`。）
    #[inline]
    pub const fn output_face(facing: Option<u8>) -> u8 {
        match facing {
            Some(face) if face < 6 => face,
            _ => DEFAULT_OUTPUT_FACE,
        }
    }

    /// 对外端口在 `side` 面上收不收电、送不送电；`side` 为 `None` 是不分面的访问。
    /// Java: `LedgerEuPort.accepts()` / `emits()` 对储能方块的部分：
    /// `side == null || canConsumePowerFromSide(side)` / `side == null || canProvidePowerFromSide(side)`
    pub const fn port_faces(output: u8, side: Option<u8>) -> PortFaces {
        match side {
            Some(side) => PortFaces {
                accepts: side != output,
                emits: side == output,
            },
            None => PortFaces {
                accepts: true,
                emits: true,
            },
        }
    }

    /// 向电网报的端口参数。Java: `ports()` 对一个储能方块算出来的那一行：
    /// - 输入面 = `canConsumePowerFromSide`（除了输出面）、输出面 = `canProvidePowerFromSide`（输出面）；
    ///   再 `&= connectFaces`（基类六面全开）和 `&= electricalFaces`（不是线缆，六面全开）；
    /// - `!quote.outputEnabled()` 时没有输出面；被远程断开时两个都是 0；
    /// - 包大小 `max(1, portPacket)`，`portPacket` = 登记的发电包，没有就是 `tierReceiverLimit`
    ///   （`IEnergyBlock.getEffectiveCableTier().getPowerRating()`）；包数是 `getPacketCount()`（没有
    ///   电池组是 1）；可以发不满一包（代码里 `partial = true`，注释说的“储能只发整包”和代码不符，照代码）；
    /// - 受电端的包上限 `receiverLimit` = 同一个 `tierReceiverLimit`；
    /// - `quote.maxReceive()` = 储能的输入速率；容量 `ownedCapacity`；`isStorage` 为真；
    /// - 负荷优先级的序号。
    ///
    /// 包策略的构造只在包大小 <= 0 或包数越界时失败，这里不会发生；失败时给 `None`。
    pub fn port_spec(&self, facing: Option<u8>) -> Option<PortSpec> {
        let storage = &self.energy.storage;
        let output = 1u8 << Self::output_face(facing);
        let (mut inputs, mut outputs) = (ALL_FACES & !output, output);
        if !storage.is_output_enabled() {
            outputs = 0;
        }
        if self.energy.is_remotely_disabled() {
            inputs = 0;
            outputs = 0;
        }
        let packet = storage.cable_tier().power_rating();
        let policy = EnergyPacketPolicy::new(packet.max(1), 1, true).ok()?;
        Some(PortSpec {
            capacity: storage.capacity(),
            max_receive: storage.max_receive(),
            inputs,
            outputs,
            policy,
            storage: true,
            dispatchable: false,
            tier: self.energy.load_priority() as u8,
            routing: 0,
            packet_limit: packet,
            overload_free: false,
        })
    }

    /// 方块实体 tick 里和电网有关的那一段（“端点要守的规矩”的 1–3 步中间的部分）：记进出 → 读红石 →
    /// 定输出开关 → 算端口参数。返回（端口参数，没记进去的进出）。
    /// Java: `AbstractEnergyStorageBlockEntity.tick` 的 `updateRedstoneInput` + `updateEnergyOutput`；
    /// 进出在 Java 里由引擎直接记进储能。
    pub fn tick(
        &mut self,
        input: StorageTickInput,
    ) -> Result<(Option<PortSpec>, Delta), EuStorageError> {
        let unapplied = self.apply_delta(input.delta)?;
        self.update_redstone_input(input.signal);
        self.update_energy_output();
        Ok((self.port_spec(input.facing), unapplied))
    }

    /// 向电网报的余额。
    #[inline]
    pub const fn balance(&self) -> EnergyAmount {
        self.energy.storage.exact_amount()
    }

    // ------------------------------------------------------------ 存档

    /// 存档里有哪些键（不含物品栏）。Java: `saveAdditional`（基类的键 + `RedstoneMode`）
    pub fn write<S: NbtSink>(&self, sink: &mut S) -> Result<(), EuStorageError> {
        self.energy.write(sink)?;
        sink.put(&keys().redstone_mode, Tag::Byte(self.redstone_mode));
        Ok(())
    }

    /// 写进存档数据，值没变的键不动。返回有没有任何键变了。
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

    /// 从存档数据读。`RedstoneMode` 有这个键才读，按 byte 取（Java 读档不检查范围）。
    /// Java: `loadAdditional`
    pub fn load(&mut self, tag: &Compound) -> Result<(), EuStorageError> {
        self.energy.load(tag)?;
        if let Some(mode) = tag.get(&keys().redstone_mode) {
            // Java: `tag.getByte("RedstoneMode")`：数值标签取低 8 位，别的类型是 0。
            self.redstone_mode = nbt::numeric_as_long(mode).map_or(0, |mode| mode as i8);
        }
        Ok(())
    }

    /// 发给客户端的那部分。Java: `getUpdateTag`（基类的 + `RedstoneMode`；物品栏不发）
    pub fn write_update_tag(&self, tag: &mut Compound) -> Result<(), EuStorageError> {
        self.energy.write_update_tag(tag)?;
        nbt::put_at(tag, &keys().redstone_mode, Tag::Byte(self.redstone_mode));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
