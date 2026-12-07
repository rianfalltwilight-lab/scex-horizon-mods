//! 独立变压器的状态：缓冲、模式、现在是不是在升压。纯逻辑，不碰 Horizon。
//! Java: core/platform/neoforge/energy/IndependentTransformerBlockEntity.java，以及
//!       core/runtime/energy/IndependentSiEnergy.java 的 `ports()` 里给变压器建端口的那一段和
//!       `interact`（潜行空手右键轮换模式）
//!
//! 和 Java 的差别：Java 的方块实体在线时把缓冲放在一个 `NetworkCell` 里，引擎直接改它；这里缓冲在
//! 方块实体的存档数据里，变压器和别的端点一样在自己的 tick 里对账（PORTING.md “余额放在哪”），
//! 所以没有 `Snapshot` / `isCurrent`：模式变了以后端口参数和已发布的路由签名对不上，引擎就不让它
//! 参加结算（Java: `ports()` 里 `routingSignature` 和 `transformerRouting` 不相等就 `continue`）。
//! 红石信号由调用方读了传进来（Java 是 `level.hasNeighborSignal(worldPosition)`）。

use std::sync::LazyLock;

use mod_api::{Compound, Tag};

use crate::core::api::energy::EnergyPacketPolicy;
use crate::core::platform::nbt::{self, NbtDiff, NbtKey, NbtSink, NbtWrite};
use crate::core::runtime::energy::consts::NBT_ENERGY_FRACTION;
use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::engine::transformer_accounting::{
    Configuration, TransformerError,
};
use crate::core::runtime::energy::independent_si_energy::PortSpec;

use super::consts::{
    HIGH_PACKET_FACTOR, MAX_SAVED_BUFFER, MODE_COUNT, MODE_REDSTONE, MODE_STEP_DOWN, MODE_STEP_UP,
    NBT_ACTIVE, NBT_BUFFER, NBT_BUFFER_FRACTION, NBT_BUFFER_LONG, NBT_MODE, NBT_REDSTONE_SIGNAL,
    TRANSFORMER_TIER,
};

/// 预先编码的存档键。
struct Keys {
    buffer: NbtKey,
    buffer_long: NbtKey,
    buffer_fraction: NbtKey,
    fraction: NbtKey,
    mode: NbtKey,
    active: NbtKey,
    redstone_signal: NbtKey,
}

fn keys() -> &'static Keys {
    static KEYS: LazyLock<Keys> = LazyLock::new(|| Keys {
        buffer: nbt::key(NBT_BUFFER),
        buffer_long: nbt::key(NBT_BUFFER_LONG),
        buffer_fraction: nbt::key(NBT_BUFFER_FRACTION),
        fraction: nbt::key(NBT_ENERGY_FRACTION),
        mode: nbt::key(NBT_MODE),
        active: nbt::key(NBT_ACTIVE),
        redstone_signal: nbt::key(NBT_REDSTONE_SIGNAL),
    });
    &KEYS
}

/// 模式名的翻译键后缀和没有语言文件时的英文。
/// Java: `IndependentSiEnergy.interact` 的 `key` / `fallback`
pub const fn mode_name(mode: i32) -> (&'static str, &'static str) {
    match mode {
        MODE_STEP_UP => ("step_up", "Step-Up Mode"),
        MODE_STEP_DOWN => ("step_down", "Step-Down Mode"),
        _ => ("redstone_control", "Redstone Control"),
    }
}

/// Java: `IndependentTransformerBlockEntity`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndependentTransformer {
    low_packet: i64,
    /// 存档里的缓冲。在范围内时是整数（小数部分在 `saved_fraction`）；范围外的值原样留着。
    saved_buffer: f64,
    saved_fraction: i64,
    saved_mode: i32,
    mode_observed: bool,
    observed_step_up: bool,
}

impl IndependentTransformer {
    /// Java: 构造函数（`new TransformerAccounting.Configuration(lowPacket, false)` 校验等级）
    pub const fn new(low_packet: i64, initial_mode: i32) -> Result<Self, TransformerError> {
        if let Err(error) = Configuration::new(low_packet, false) {
            return Err(error);
        }
        Ok(Self {
            low_packet,
            saved_buffer: 0.0,
            saved_fraction: 0,
            saved_mode: initial_mode,
            mode_observed: false,
            observed_step_up: false,
        })
    }

    /// Java: `savedMode()`
    pub const fn saved_mode(&self) -> i32 {
        self.saved_mode
    }

    /// 低压侧的包大小（EU）。Java: `lowPacket()`
    pub const fn low_packet(&self) -> i64 {
        self.low_packet
    }

    /// 高压侧的包大小：每级 4 倍。Java: `highPacket()`
    pub const fn high_packet(&self) -> i64 {
        self.low_packet * HIGH_PACKET_FACTOR
    }

    /// 缓冲容量：低压侧额定的 8 倍。Java: `bufferCapacity()`
    pub fn buffer_capacity(&self) -> f64 {
        self.low_packet as f64 * 8.0
    }

    /// 现在缓冲里的整数 EU（缓冲不在可报价范围里时是存档里的原值）。Java: `storedEnergy()`
    pub fn stored_energy(&self) -> f64 {
        match self.balance() {
            Some(balance) => balance.whole() as f64,
            None => self.saved_buffer,
        }
    }

    /// 上次观察到的“正在升压”（存档里的 `active`，也是发给客户端的那个）。
    pub const fn observed_step_up(&self) -> bool {
        self.observed_step_up
    }

    /// 0 / 1 是固定模式，2 是这个独立实现加的自动模式。Java: `validMode()`
    pub const fn valid_mode(&self) -> bool {
        self.saved_mode >= 0 && self.saved_mode <= MODE_REDSTONE
    }

    /// 现在是不是在升压。`signal`：有没有邻居给它红石信号。Java: `stepUpNow()`
    pub const fn step_up_now(&self, signal: bool) -> bool {
        self.saved_mode == MODE_STEP_UP || self.saved_mode == MODE_REDSTONE && signal
    }

    /// 每个世界帧看一次红石输入；“正在升压”和上次看到的不一样时返回 `true`（调用方要同步方块
    /// 实体、改方块状态的 `active`、让拓扑重新观察这个位置）。读档后的第一次只记下，不算变化。
    /// Java: `refreshMode()`
    pub fn refresh_mode(&mut self, signal: bool) -> bool {
        let step_up = self.step_up_now(signal);
        let changed = self.mode_observed && self.observed_step_up != step_up;
        self.mode_observed = true;
        self.observed_step_up = step_up;
        changed
    }

    /// 路由签名：模式或者升降压方向一变它就变。Java: `routingSignature()`
    pub const fn routing_signature(&self, signal: bool) -> i32 {
        // Java 的 int 运算溢出时回绕（存档里的模式可以是任何 int）。
        self.saved_mode
            .wrapping_mul(2)
            .wrapping_add(self.step_up_now(signal) as i32)
    }

    /// 换模式；真的变了返回 `true`。Java: `setSavedMode(mode)`
    pub fn set_saved_mode(&mut self, mode: i32) -> bool {
        if mode == self.saved_mode {
            return false;
        }
        self.saved_mode = mode;
        true
    }

    /// 潜行空手右键：换到下一个模式并返回它。存档里的模式越界时 `floorMod` 也把它拉回 [0, 3)。
    /// Java: `IndependentSiEnergy.interact` `Math.floorMod(transformer.savedMode() + 1, 3)`
    pub fn cycle_mode(&mut self) -> i32 {
        let next = self.saved_mode.wrapping_add(1).rem_euclid(MODE_COUNT);
        self.set_saved_mode(next);
        next
    }

    /// 这个方向下的档位。Java: `new TransformerAccounting.Configuration(lowPacket, stepUp)`
    pub fn limits(&self, step_up: bool) -> Configuration {
        // 构造函数已经校验过 `low_packet`，这里不会失败。
        Configuration::new(self.low_packet, step_up).unwrap_or_else(|_| unreachable!())
    }

    /// 可以拿去报价的缓冲；存档里的值不在范围里（非有限、负数、超过 2^53）时是 `None`，那个值留着
    /// 不动，等以后的迁移。Java: `snapshot()` 里建 `NetworkCell` 的那一段
    pub fn balance(&self) -> Option<EnergyAmount> {
        let buffer = self.saved_buffer;
        if !buffer.is_finite() || !(0.0..=MAX_SAVED_BUFFER).contains(&buffer) {
            return None;
        }
        // Java: `Math.rint(savedBuffer) == savedBuffer ? new EnergyAmount((long) savedBuffer, savedFraction)
        //        : EnergyAmount.fromDouble(savedBuffer)`
        if buffer.round_ties_even() == buffer {
            EnergyAmount::new(buffer as i64, self.saved_fraction).ok()
        } else {
            EnergyAmount::from_double(buffer).ok()
        }
    }

    /// 记下新的缓冲。Java: `revokeCell()`（`savedBuffer = quote.amount(); savedFraction = quote.fraction()`）
    pub fn set_balance(&mut self, balance: EnergyAmount) {
        self.saved_buffer = balance.whole() as f64;
        self.saved_fraction = balance.fraction();
    }

    /// 把存档里的缓冲整理成“整数 + 小数”的写法（Java 第一次 `snapshot()` 建 cell 之后，存档写的就是
    /// cell 的整数和小数部分）。范围外的值不动。返回整理后的缓冲。
    pub fn materialize(&mut self) -> Option<EnergyAmount> {
        let balance = self.balance()?;
        self.set_balance(balance);
        Some(balance)
    }

    /// 把电网记的进出记进缓冲（对账）。出账比缓冲多的部分扣不动（缓冲停在 0），返回这部分；缓冲
    /// 不在可报价范围里时什么都不动。Java 没有对应物：Java 的引擎直接改 cell。
    pub fn apply_delta(&mut self, credit: EnergyAmount, debit: EnergyAmount) -> EnergyAmount {
        let Some(balance) = self.materialize() else {
            return EnergyAmount::ZERO;
        };
        let credited = balance.try_add(credit).unwrap_or(balance);
        let paid = debit.min(credited);
        self.set_balance(credited.try_sub(paid).unwrap_or(EnergyAmount::ZERO));
        debit.try_sub(paid).unwrap_or(EnergyAmount::ZERO)
    }

    /// 给引擎的端口参数。`facing` 是方块朝向的面序号（`Direction.ordinal()`）：这一面是高压侧，
    /// 其余五面是低压侧；升压时低压侧输入、高压侧输出，降压反过来。模式不合法或者缓冲不在范围里
    /// 时没有端口。
    ///
    /// Java: `IndependentSiEnergy.ports()` 的变压器分支 + `ratedInput`（变压器每 tick 的输入上限是
    /// `outputPacket * outputPackets`，不是 `inputLimit`）+ `isStorage`（变压器不是储能）+
    /// `fairReceivers`（优先级恒为普通）。变压器是中继：手里有多少发多少，可以不满一包。
    pub fn port_spec(&self, facing: u8, signal: bool) -> Option<PortSpec> {
        if !self.valid_mode() || facing >= 6 {
            return None;
        }
        self.balance()?;
        let step_up = self.step_up_now(signal);
        let limits = self.limits(step_up);
        let high = 1u8 << facing;
        let low = ALL_FACES ^ high;
        let (inputs, outputs) = if step_up { (low, high) } else { (high, low) };
        let packets = limits.output_packets();
        let policy = EnergyPacketPolicy::new(limits.output_packet(), packets, true).ok()?;
        Some(PortSpec {
            capacity: limits.capacity(),
            max_receive: limits.output_packet().saturating_mul(i64::from(packets)),
            inputs,
            outputs,
            policy,
            storage: false,
            dispatchable: false,
            tier: TRANSFORMER_TIER,
            routing: self.routing_signature(signal),
            // Java: `receiverLimit`：`sink.transformer.limits().inputLimit()`
            packet_limit: limits.input_limit(),
            overload_free: false,
        })
    }

    /// Java: `loadAdditional(tag, registries)`
    pub fn load(&mut self, tag: &Compound) {
        let keys = keys();
        // 旧存档用 buffer_long / buffer_fraction / redstone_signal。
        if tag.contains_key(&keys.buffer_long) {
            self.saved_buffer = nbt::get_long_at(tag, &keys.buffer_long) as f64;
            let fraction = nbt::get_double_at(tag, &keys.buffer_fraction);
            // 旧存档存的是 EU 的小数，新存档存的是 2^-52 EU 的个数。
            let decoded = if fraction.is_finite() && (0.0..1.0).contains(&fraction) {
                EnergyAmount::from_double(fraction).unwrap_or(EnergyAmount::ZERO)
            } else {
                EnergyAmount::ZERO
            };
            self.saved_buffer += decoded.whole() as f64;
            self.saved_fraction = decoded.fraction();
        } else {
            self.saved_buffer = nbt::get_double_at(tag, &keys.buffer);
            self.saved_fraction = nbt::get_long_at(tag, &keys.fraction);
        }
        if !(0..EnergyAmount::UNITS).contains(&self.saved_fraction) {
            self.saved_fraction = 0;
        }
        if tag.contains_key(&keys.mode) {
            self.saved_mode = nbt::get_int_at(tag, &keys.mode);
        }
        self.mode_observed = false;
        self.observed_step_up =
            nbt::get_bool_at(tag, &keys.active) || nbt::get_bool_at(tag, &keys.redstone_signal);
    }

    /// Java: `saveAdditional(tag, registries)` 写的四个键。
    pub fn save<S: NbtSink>(&self, sink: &mut S) {
        let keys = keys();
        sink.put(&keys.buffer, Tag::Double(self.saved_buffer.to_bits()));
        sink.put(&keys.fraction, Tag::Long(self.saved_fraction));
        sink.put(&keys.mode, Tag::Int(self.saved_mode));
        sink.put(&keys.active, Tag::Byte(i8::from(self.observed_step_up)));
    }

    /// 把状态写进存档数据；有键变了返回 `true`。写之前去掉旧格式的键，否则下次读档它们会盖住新值
    /// （Java 的 `saveAdditional` 写进一个新的 compound，旧键自然不在里面）。
    pub fn write(&self, tag: &mut Compound) -> bool {
        let keys = keys();
        let mut write = NbtWrite::new(tag);
        write.remove(&keys.buffer_long);
        write.remove(&keys.buffer_fraction);
        write.remove(&keys.redstone_signal);
        self.save(&mut write);
        write.changed
    }

    /// 存档数据和现在的状态有没有不同（只比较，不写，不分配）。
    pub fn differs_from(&self, tag: &Compound) -> bool {
        let keys = keys();
        let mut diff = NbtDiff::new(tag);
        diff.remove(&keys.buffer_long);
        diff.remove(&keys.buffer_fraction);
        diff.remove(&keys.redstone_signal);
        self.save(&mut diff);
        diff.differs
    }

    /// 发给客户端的数据：只有模式和升压标志；缓冲是服务端数据（0.1.10.17，E-2）。
    /// Java: `getUpdateTag(registries)`
    pub fn update_tag(&self) -> Compound {
        let keys = keys();
        let mut tag = Compound::new();
        tag.insert(keys.mode.clone(), Tag::Int(self.saved_mode));
        let active = Tag::Byte(i8::from(self.observed_step_up));
        tag.insert(keys.active.clone(), active);
        tag
    }
}

#[cfg(test)]
#[path = "transformer_tests.rs"]
mod tests;
