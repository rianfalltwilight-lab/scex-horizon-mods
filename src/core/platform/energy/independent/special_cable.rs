//! 特殊导线（检测线、分流线、断路器线、保险丝线）的状态。纯逻辑，不碰 Horizon。
//! Java: core/platform/neoforge/energy/IndependentSpecialCableBlockEntity.java
//!
//! - 检测线一直导通；每 32 tick 看一次上一个 tick 有没有电流过，有就输出 15 的红石信号。
//! - 分流线没有红石信号时导通。
//! - 断路器线：继电器合着、并且没有红石信号时导通。保险丝线：没熔断就导通（不看红石）。
//!   引擎把每笔经过它的输送报给它（[`IndependentSpecialCable::carry`]），过电压时在提交之前让它
//!   断开（[`IndependentSpecialCable::trip_for_voltage`]），每个 tick 结束时评估一次
//!   （[`IndependentSpecialCable::evaluate_protection`]）；导通状态的变化和分流线一样在下一个 tick
//!   开始时发布。
//!
//! 和 Java 的差别：世界的读数（世界时间、红石信号、旁边线缆的包上限）由调用方传进来；要对世界做
//! 的事（改方块状态的 `active`、通知邻居、告警、粒子和声音）不在这里做：状态变了置 [`Self::dirty`]，
//! 继电器的事件作为 [`Report`] 返回，由方块实体的 Part 去做。

use std::sync::LazyLock;

use mod_api::{Compound, Tag};

use crate::core::platform::nbt::{self, NbtDiff, NbtKey, NbtSink, NbtWrite};
use crate::core::runtime::energy::engine::consts::MAX_FLOW;
use crate::core::runtime::energy::engine::protection_relay::{Cause, Event, Kind, ProtectionRelay};

use super::consts::{
    DETECTOR_POLL_TICKS, DETECTOR_SIGNAL, LINE_VOLTAGE_REFRESH_TICKS, NBT_ACTIVE, NBT_POLL_AGE,
    NBT_PROTECTION, NBT_REDSTONE_LEVEL,
};
use super::substitutions::CableKind;

struct Keys {
    active: NbtKey,
    poll_age: NbtKey,
    redstone_level: NbtKey,
    protection: NbtKey,
}

fn keys() -> &'static Keys {
    static KEYS: LazyLock<Keys> = LazyLock::new(|| Keys {
        active: nbt::key(NBT_ACTIVE),
        poll_age: nbt::key(NBT_POLL_AGE),
        redstone_level: nbt::key(NBT_REDSTONE_LEVEL),
        protection: nbt::key(NBT_PROTECTION),
    });
    &KEYS
}

/// 监控面板的告警种类。Java: `GridAlarms.Type` 里保护线用到的五个（`GridAlarms` 本身还没搬）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alarm {
    BreakerTrip,
    BreakerReclose,
    BreakerLockout,
    FuseBlown,
    BreakerReset,
}

/// 继电器的一次动作要对世界做的事。Java: `IndependentSpecialCableBlockEntity.report(world, event)`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    pub alarm: Alarm,
    /// Java: `relay.lastCause().ordinal()`
    pub cause: Cause,
    /// 复位和重合是 0；过电压是那个包，否则是流量。
    pub value: f64,
    /// 线断开了（跳闸、闭锁、熔断）：电火花粒子和关门声；否则是开门声。
    pub opened: bool,
    /// 保险丝熔断：声音换成灭火声。
    pub blown: bool,
}

/// 旁边普通线缆里最低的包上限；一根都没有时是 `i64::MAX`。
/// Java: `refreshLineVoltage()` 里的循环（特殊导线不算；调用方只把普通线缆的额定值传进来）
pub fn lowest_cable_limit(ratings: impl IntoIterator<Item = i64>) -> i64 {
    ratings.into_iter().fold(i64::MAX, i64::min)
}

/// Java: `IndependentSpecialCableBlockEntity`
#[derive(Clone, Debug, PartialEq)]
pub struct IndependentSpecialCable {
    kind: CableKind,
    relay: Option<ProtectionRelay>,
    active: bool,
    sampling_origin: i64,
    last_transfer: i64,
    last_sample: i64,
    restored_age: i32,
    line_voltage_at: i64,
    /// 上次存档之后状态变了。
    dirty: bool,
    /// `active` 变了，方块状态的 `active` 属性还没跟上。
    state_stale: bool,
}

impl IndependentSpecialCable {
    /// Java: 两个构造函数（检测线一开始不亮，别的一开始导通）
    pub const fn new(kind: CableKind) -> Self {
        let relay = match kind {
            CableKind::Protective(kind) => Some(ProtectionRelay::new(kind)),
            _ => None,
        };
        Self {
            kind,
            relay,
            active: !matches!(kind, CableKind::Detector),
            sampling_origin: 0,
            last_transfer: i64::MIN,
            last_sample: i64::MIN,
            restored_age: 0,
            line_voltage_at: i64::MIN,
            dirty: false,
            state_stale: false,
        }
    }

    pub const fn kind(&self) -> CableKind {
        self.kind
    }

    /// Java: `detector()`
    pub const fn detector(&self) -> bool {
        matches!(self.kind, CableKind::Detector)
    }

    /// 断路器线或保险丝线。Java: `protective()`
    pub const fn protective(&self) -> bool {
        self.relay.is_some()
    }

    /// 保护线的继电器。Java: `relay()`
    pub const fn relay(&self) -> Option<&ProtectionRelay> {
        self.relay.as_ref()
    }

    /// 开关状态（检测线：有没有电流；别的：是不是导通）。
    pub const fn active(&self) -> bool {
        self.active
    }

    /// Java: `conducts()`
    pub const fn conducts(&self) -> bool {
        self.detector() || self.active
    }

    /// 现在是不是导通。`signal`：有没有邻居给它红石信号。Java: `conductsNow()`
    pub const fn conducts_now(&self, signal: bool) -> bool {
        self.detector() || self.closed_by(signal)
    }

    /// 分流线和断路器线：没有红石信号（并且继电器合着）；保险丝：没熔断（不看红石）。
    /// Java: `closedBy(world)`
    const fn closed_by(&self, signal: bool) -> bool {
        match &self.relay {
            None => !signal,
            Some(relay) => relay.conducts() && (matches!(relay.kind(), Kind::Fuse) || !signal),
        }
    }

    /// 输出的红石信号。Java: `signal()`
    pub const fn signal(&self) -> i32 {
        if self.detector() && self.active {
            DETECTOR_SIGNAL
        } else {
            0
        }
    }

    /// 状态变了、还没写进存档数据。
    pub const fn dirty(&self) -> bool {
        self.dirty
    }

    /// 现在的状态已经交给方块实体去存了。
    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// 方块状态的 `active` 属性要改成 [`Self::active`] 吗；问过就算处理了。
    pub fn take_state_stale(&mut self) -> bool {
        std::mem::take(&mut self.state_stale)
    }

    /// Java: `setActive(value)`。变了返回 `true`。
    fn set_active(&mut self, value: bool) -> bool {
        if self.active == value {
            return false;
        }
        self.active = value;
        self.dirty = true;
        self.state_stale = true;
        true
    }

    /// 按红石输入（和继电器）更新导通状态；变了返回 `true`（调用方让拓扑重新观察这个位置）。
    /// 检测线不看输入。Java: `refreshInput()`
    pub fn refresh_input(&mut self, signal: bool) -> bool {
        !self.detector() && self.set_active(self.closed_by(signal))
    }

    /// 一笔输送经过了这根检测线。Java: `delivered()`
    pub fn delivered(&mut self, now: i64) {
        self.last_transfer = now;
    }

    /// 这个 tick 里一笔输送经过这根保护线的能量和它的包（0.1.10.22，G5）。Java: `carry(energy, packet)`
    pub fn carry(&mut self, now: i64, energy: f64, packet: f64) {
        if let Some(relay) = &mut self.relay {
            relay.carry(now, energy, packet);
        }
    }

    /// 下一次 [`Self::refresh_line_voltage`] 会不会真的去看旁边的线缆（保护线，并且离上次看过了
    /// 一秒）。调用方用它决定要不要先读邻居。
    pub fn line_voltage_due(&self, now: i64) -> bool {
        self.relay.is_some()
            && (self.line_voltage_at == i64::MIN
                || now.wrapping_sub(self.line_voltage_at) >= LINE_VOLTAGE_REFRESH_TICKS)
    }

    /// 这根保护线所在线路的最大的包，给“自动”的额定电压用：旁边普通线缆里最低的包上限
    /// （`lowest` 现算，一根都没有给 `i64::MAX`）；没有或者不低于继电器的上限时是 0。最多每秒重新
    /// 算一次。Java: `refreshLineVoltage()`（0.1.11.34，W5）
    pub fn refresh_line_voltage(&mut self, now: i64, lowest: impl FnOnce() -> i64) -> i64 {
        let due = self.line_voltage_due(now);
        let Some(relay) = &mut self.relay else {
            return 0;
        };
        if !due {
            return relay.line_voltage();
        }
        self.line_voltage_at = now;
        let limit = lowest();
        relay.set_line_voltage(if limit == i64::MAX || limit >= MAX_FLOW {
            0
        } else {
            limit
        });
        relay.line_voltage()
    }

    /// 一个 `packet` EU 的包会不会让这根保护线立即断开。Java: `voltageExceeded(packet)`
    pub fn voltage_exceeded(
        &mut self,
        packet: f64,
        now: i64,
        lowest: impl FnOnce() -> i64,
    ) -> bool {
        if self.relay.is_none() {
            return false;
        }
        self.refresh_line_voltage(now, lowest);
        self.relay
            .as_ref()
            .is_some_and(|relay| relay.voltage_exceeded(packet))
    }

    /// 因为过电压断开（引擎在提交输送之前调用）。Java: `tripForVoltage()`
    pub fn trip_for_voltage(&mut self, now: i64) -> Option<Report> {
        let event = self.relay.as_mut()?.trip_now(now, Cause::Overvoltage);
        self.report(event)
    }

    /// 一个 tick 结束：过载、重合、冷却。Java: `evaluateProtection()`
    pub fn evaluate_protection(&mut self, now: i64) -> Option<Report> {
        let event = self.relay.as_mut()?.evaluate(now);
        self.report(event)
    }

    /// 玩家改设置（服务端，调用方已经检查过权限）。Java: `configure(ratedFlow, ratedVoltage, delay, autoReclose)`
    pub fn configure(&mut self, rated_flow: i64, rated_voltage: i64, delay: i32, reclose: bool) {
        if let Some(relay) = &mut self.relay {
            relay.configure(rated_flow, rated_voltage, delay, reclose);
            self.dirty = true;
        }
    }

    /// 玩家合上断开的断路器，或者恢复熔断的保险丝。状态没变是 `None`。Java: `resetProtection()`
    pub fn reset_protection(&mut self, now: i64) -> Option<Report> {
        let event = self.relay.as_mut()?.reset(now);
        self.report(event)
    }

    /// Java: `report(world, event)` 里算出来的那些量
    fn report(&mut self, event: Event) -> Option<Report> {
        let relay = self.relay.as_ref()?;
        let alarm = match event {
            Event::None => return None,
            Event::Trip => Alarm::BreakerTrip,
            Event::Reclose => Alarm::BreakerReclose,
            Event::Lockout => Alarm::BreakerLockout,
            Event::Blown => Alarm::FuseBlown,
            Event::Reset => Alarm::BreakerReset,
        };
        let value = if matches!(event, Event::Reset | Event::Reclose) {
            0.0
        } else if relay.last_cause() == Cause::Overvoltage {
            relay.last_voltage()
        } else {
            relay.last_flow()
        };
        let report = Report {
            alarm,
            cause: relay.last_cause(),
            value,
            opened: matches!(event, Event::Trip | Event::Lockout | Event::Blown),
            blown: event == Event::Blown,
        };
        self.dirty = true;
        Some(report)
    }

    /// 检测线每 32 tick 看一次“上一个完成的 tick 有没有电流过”，不锁存轮询间隔里别处的脉冲。
    /// 亮灭变了返回 `true`。Java: `sampleDetector()`
    pub fn sample_detector(&mut self, now: i64) -> bool {
        if !self.detector()
            || now == self.last_sample
            || now <= self.sampling_origin
            || (now - self.sampling_origin) % DETECTOR_POLL_TICKS != 0
        {
            return false;
        }
        self.last_sample = now;
        // 这个 tick 开始时的补结算可能已经在这个 tick 里送过电了。
        let flowing = self.last_transfer != i64::MIN && self.last_transfer >= now - 1;
        self.set_active(flowing)
    }

    /// 方块实体进了一个世界（放下、读档）：轮询的起点从存档里的相位算，电流的记录清掉。
    /// Java: `setLevel(newLevel)`
    pub fn set_level(&mut self, game_time: i64) {
        self.sampling_origin = game_time - i64::from(self.restored_age);
        self.last_transfer = i64::MIN;
        self.last_sample = i64::MIN;
    }

    /// 现在的轮询相位。Java: `Math.floorMod(level.getGameTime() - samplingOrigin, 32L)`
    pub fn poll_age(&self, now: i64) -> i32 {
        (now - self.sampling_origin).rem_euclid(DETECTOR_POLL_TICKS) as i32
    }

    /// `level_time`：方块实体已经在世界里时是世界时间，否则 `None`。Java: `loadAdditional(tag, registries)`
    pub fn load(&mut self, tag: &Compound, level_time: Option<i64>) {
        let keys = keys();
        if tag.contains_key(&keys.active) {
            self.active = nbt::get_bool_at(tag, &keys.active);
        }
        let age = nbt::get_int_at(tag, &keys.poll_age);
        self.restored_age = age.rem_euclid(DETECTOR_POLL_TICKS as i32);
        if let Some(now) = level_time {
            self.sampling_origin = now - i64::from(self.restored_age);
        }
        self.last_transfer = i64::MIN;
        self.last_sample = i64::MIN;
        if let Some(relay) = &mut self.relay
            && tag.contains_key(&keys.protection)
        {
            relay.load(nbt::get_long_array_at(tag, &keys.protection));
        }
        self.dirty = false;
    }

    /// `poll_age`：要存的轮询相位（Java 在存档的那一刻算；这里由调用方决定什么时候更新它，
    /// 见 `EnergyGlue::cable_tick`）。Java: `saveAdditional(tag, registries)`
    pub fn save<S: NbtSink>(&self, sink: &mut S, poll_age: i32) {
        let keys = keys();
        sink.put(&keys.active, Tag::Byte(i8::from(self.active)));
        sink.put(&keys.poll_age, Tag::Int(poll_age));
        if self.detector() {
            sink.put(&keys.redstone_level, Tag::Int(self.signal()));
        }
        if let Some(relay) = &self.relay {
            sink.put_longs(&keys.protection, &relay.save());
        }
    }

    /// 把状态写进存档数据并清掉 [`Self::dirty`]；有键变了返回 `true`。
    pub fn write(&mut self, tag: &mut Compound, poll_age: i32) -> bool {
        let mut write = NbtWrite::new(tag);
        self.save(&mut write, poll_age);
        self.dirty = false;
        write.changed
    }

    /// 存档数据里除了轮询相位以外的键和现在的状态有没有不同（只比较，不写，不分配）。
    pub fn differs_from(&self, tag: &Compound) -> bool {
        let saved_age = nbt::get_int_at(tag, &keys().poll_age);
        let mut diff = NbtDiff::new(tag);
        self.save(&mut diff, saved_age);
        diff.differs
    }

    /// 发给客户端的数据：开关状态；保护线另外发设置和状态（给它的设置界面）。
    /// Java: `getUpdateTag(registries)`
    pub fn update_tag(&self) -> Compound {
        let keys = keys();
        let mut tag = Compound::new();
        tag.insert(keys.active.clone(), Tag::Byte(i8::from(self.active)));
        if let Some(relay) = &self.relay {
            let saved = Tag::LongArray(relay.save().to_vec());
            tag.insert(keys.protection.clone(), saved);
        }
        tag
    }
}

#[cfg(test)]
#[path = "special_cable_tests.rs"]
mod tests;
