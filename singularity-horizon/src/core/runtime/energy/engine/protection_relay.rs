//! 一根断路器线或保险丝线的保护逻辑（0.1.10.22，G5）。
//! Java: core/runtime/energy/engine/ProtectionRelay.java
//!
//! 纯计算：线缆把每个 tick 通过的能量和最大的包交给它，由它决定线缆何时断开、断路器何时重合。
//! - 过载（反时限）：流量超过额定时，热状态每 tick 增加 `(r² − 1) / (3 × 延时)`（`r` = 流量 / 额定流量），到 1 断开；
//!   不超过额定时每 tick 冷却 `1 / (4 × 延时)`。
//! - 短路：流量达到额定的 10 倍，当 tick 断开。
//! - 过电压：包大于额定电压时立即断开（由引擎在提交输送之前检查）。
//! - 重合闸（断路器）：自动重合时 60 tick 后合上；600 tick 稳定期内第 4 次跳闸则闭锁，直到玩家复位。
//! - 保险丝只熔断一次。
//! - 0.1.11.34：额定流量 0 = 未设置（没有过载和短路元件）；额定电压 0 = 跟随线路，−1 = 关闭。
//!
//! 存档是 10 个 long（特殊导线的 `protection` 键），格式和 Java 相同。

use super::consts::{
    BREAKER_DEFAULT_DELAY, FUSE_DEFAULT_DELAY, INSTANT_RATIO, MAX_DELAY, MAX_FLOW, MAX_RECLOSES,
    MIN_DELAY, MIN_FLOW, OLD_BREAKER_DEFAULT_FLOW, OLD_FUSE_DEFAULT_FLOW, RECLOSE_TICKS,
    RELAY_FORMAT, SETTLE_TICKS, VOLTAGE_AUTO, VOLTAGE_OFF,
};

/// Java: `ProtectionRelay.Kind`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Breaker = 0,
    Fuse = 1,
}

/// Java: `ProtectionRelay.State`（存档里存序号）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum State {
    Closed = 0,
    Tripped = 1,
    LockedOut = 2,
    Blown = 3,
}

impl State {
    const VALUES: [Self; 4] = [Self::Closed, Self::Tripped, Self::LockedOut, Self::Blown];
}

/// Java: `ProtectionRelay.Cause`（存档里存序号）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Cause {
    None = 0,
    Overload = 1,
    ShortCircuit = 2,
    Overvoltage = 3,
}

impl Cause {
    const VALUES: [Self; 4] = [
        Self::None,
        Self::Overload,
        Self::ShortCircuit,
        Self::Overvoltage,
    ];
}

/// Java: `ProtectionRelay.Event`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Event {
    None = 0,
    Trip = 1,
    Reclose = 2,
    Lockout = 3,
    Blown = 4,
    Reset = 5,
}

/// 存档的长度（0.1.11.34 起；更早的是 9 个）。
pub const SAVED_LEN: usize = 10;

/// Java: `ProtectionRelay`
#[derive(Clone, Debug, PartialEq)]
pub struct ProtectionRelay {
    kind: Kind,
    rated_flow: i64,
    rated_voltage: i64,
    line_voltage: i64,
    delay: i32,
    auto_reclose: bool,
    state: State,
    last_cause: Cause,
    heat: f64,
    last_flow: f64,
    last_voltage: f64,
    reclose_in: i32,
    recent_trips: i32,
    closed_at: i64,
    last_trip_at: i64,
    flow_tick: i64,
    flow: f64,
    voltage: f64,
}

impl ProtectionRelay {
    /// 新的继电器：流量未设置、电压跟随线路；保险丝延时 5、不重合，断路器延时 20、自动重合。
    /// Java: `new ProtectionRelay(kind)`
    pub const fn new(kind: Kind) -> Self {
        let fuse = matches!(kind, Kind::Fuse);
        Self {
            kind,
            rated_flow: 0,
            rated_voltage: VOLTAGE_AUTO,
            line_voltage: 0,
            delay: if fuse {
                FUSE_DEFAULT_DELAY
            } else {
                BREAKER_DEFAULT_DELAY
            },
            auto_reclose: !fuse,
            state: State::Closed,
            last_cause: Cause::None,
            heat: 0.0,
            last_flow: 0.0,
            last_voltage: 0.0,
            reclose_in: 0,
            recent_trips: 0,
            closed_at: i64::MIN / 2,
            last_trip_at: i64::MIN / 2,
            flow_tick: i64::MIN,
            flow: 0.0,
            voltage: 0.0,
        }
    }

    #[inline]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    #[inline]
    pub const fn state(&self) -> State {
        self.state
    }

    #[inline]
    pub const fn last_cause(&self) -> Cause {
        self.last_cause
    }

    #[inline]
    pub const fn rated_flow(&self) -> i64 {
        self.rated_flow
    }

    #[inline]
    pub const fn rated_voltage(&self) -> i64 {
        self.rated_voltage
    }

    /// 线路上最大的包（0 = 不知道：旁边没有线缆）。不进存档。Java: `lineVoltage()`
    #[inline]
    pub const fn line_voltage(&self) -> i64 {
        self.line_voltage
    }

    /// Java: `setLineVoltage(packet)`
    #[inline]
    pub fn set_line_voltage(&mut self, packet: i64) {
        self.line_voltage = packet.max(0);
    }

    /// 高于它线缆就断开的电压（0 = 没有）：额定电压，或者自动时线路的电压。Java: `effectiveVoltage()`
    #[inline]
    pub const fn effective_voltage(&self) -> i64 {
        if self.rated_voltage > 0 {
            self.rated_voltage
        } else if self.rated_voltage == VOLTAGE_AUTO {
            self.line_voltage
        } else {
            0
        }
    }

    /// 没有设额定流量（没有过载元件）。Java: `flowUnset()`
    #[inline]
    pub const fn flow_unset(&self) -> bool {
        self.rated_flow <= 0
    }

    #[inline]
    pub const fn delay(&self) -> i32 {
        self.delay
    }

    #[inline]
    pub const fn auto_reclose(&self) -> bool {
        self.auto_reclose
    }

    #[inline]
    pub const fn heat(&self) -> f64 {
        self.heat
    }

    #[inline]
    pub const fn last_flow(&self) -> f64 {
        self.last_flow
    }

    #[inline]
    pub const fn last_voltage(&self) -> f64 {
        self.last_voltage
    }

    #[inline]
    pub const fn reclose_in(&self) -> i32 {
        self.reclose_in
    }

    #[inline]
    pub const fn recent_trips(&self) -> i32 {
        self.recent_trips
    }

    #[inline]
    pub const fn last_trip_at(&self) -> i64 {
        self.last_trip_at
    }

    /// 线缆导通。Java: `conducts()`
    #[inline]
    pub const fn conducts(&self) -> bool {
        matches!(self.state, State::Closed)
    }

    /// 把设置夹进范围；保险丝从不重合。Java: `configure(ratedFlow, ratedVoltage, delay, autoReclose)`
    pub fn configure(
        &mut self,
        rated_flow: i64,
        rated_voltage: i64,
        delay: i32,
        auto_reclose: bool,
    ) {
        self.rated_flow = rated_flow.clamp(MIN_FLOW, MAX_FLOW);
        self.rated_voltage = rated_voltage.clamp(VOLTAGE_OFF, MAX_FLOW);
        self.delay = delay.clamp(MIN_DELAY, MAX_DELAY);
        self.auto_reclose = self.kind == Kind::Breaker && auto_reclose;
    }

    /// 第 `tick` 个 tick 通过的能量（多笔输送相加）和它的包。Java: `carry(tick, energy, packet)`
    #[inline]
    pub fn carry(&mut self, tick: i64, energy: f64, packet: f64) {
        if tick != self.flow_tick {
            self.flow_tick = tick;
            self.flow = 0.0;
            self.voltage = 0.0;
        }
        // Java 的 Math.max：任一边是 NaN 结果就是 NaN。
        self.flow += java_max(0.0, energy);
        self.voltage = java_max(self.voltage, packet);
    }

    /// 一个 `packet` EU 的包会让闭合的线缆立即断开（电压元件）。Java: `voltageExceeded(packet)`
    #[inline]
    pub fn voltage_exceeded(&self, packet: f64) -> bool {
        let limit = self.effective_voltage();
        self.state == State::Closed && limit > 0 && packet > limit as f64
    }

    /// 立即断开闭合的线缆（电压元件，由引擎检查）。Java: `tripNow(tick, cause)`
    pub fn trip_now(&mut self, tick: i64, cause: Cause) -> Event {
        if self.state == State::Closed {
            self.trip(tick, cause)
        } else {
            Event::None
        }
    }

    /// 第 `tick` 个 tick 结束：过载、重合和冷却。Java: `evaluate(tick)`
    pub fn evaluate(&mut self, tick: i64) -> Event {
        let current = self.flow_tick == tick;
        let f = if current { self.flow } else { 0.0 };
        self.last_flow = f;
        self.last_voltage = if current { self.voltage } else { 0.0 };
        match self.state {
            State::Closed => {
                if self.rated_flow <= 0 {
                    // 0.1.11.34：没有额定流量，就没有过载元件
                    self.heat = 0.0;
                    self.settle(tick);
                    return Event::None;
                }
                let ratio = f / self.rated_flow as f64;
                if ratio >= INSTANT_RATIO {
                    return self.trip(tick, Cause::ShortCircuit);
                }
                if ratio > 1.0 {
                    self.heat += (ratio * ratio - 1.0) / (3.0 * self.delay as f64);
                    if self.heat >= 1.0 {
                        return self.trip(tick, Cause::Overload);
                    }
                } else {
                    self.heat = java_max(0.0, self.heat - 1.0 / (4.0 * self.delay as f64));
                }
                self.settle(tick);
            }
            State::Tripped => {
                self.heat = java_max(0.0, self.heat - 1.0 / (4.0 * self.delay as f64));
                if self.auto_reclose && self.reclose_in > 0 {
                    self.reclose_in -= 1;
                    if self.reclose_in == 0 {
                        self.state = State::Closed;
                        self.closed_at = tick;
                        return Event::Reclose;
                    }
                }
            }
            State::LockedOut | State::Blown => {}
        }
        Event::None
    }

    /// Java: `if (recentTrips > 0 && tick - closedAt >= SETTLE_TICKS) recentTrips = 0;`
    #[inline]
    fn settle(&mut self, tick: i64) {
        if self.recent_trips > 0 && tick.wrapping_sub(self.closed_at) >= SETTLE_TICKS {
            self.recent_trips = 0;
        }
    }

    fn trip(&mut self, tick: i64, cause: Cause) -> Event {
        self.heat = 0.0;
        self.last_cause = cause;
        self.last_trip_at = tick;
        if self.kind == Kind::Fuse {
            self.state = State::Blown;
            return Event::Blown;
        }
        self.recent_trips += 1;
        if self.auto_reclose && self.recent_trips > MAX_RECLOSES {
            self.state = State::LockedOut;
            self.reclose_in = 0;
            return Event::Lockout;
        }
        self.state = State::Tripped;
        self.reclose_in = if self.auto_reclose { RECLOSE_TICKS } else { 0 };
        Event::Trip
    }

    /// 玩家合上断开的断路器，或者换上新的保险丝。Java: `reset(tick)`
    pub fn reset(&mut self, tick: i64) -> Event {
        if self.state == State::Closed {
            return Event::None;
        }
        self.state = State::Closed;
        self.recent_trips = 0;
        self.reclose_in = 0;
        self.heat = 0.0;
        self.closed_at = tick;
        Event::Reset
    }

    /// 存档：设置、状态、原因、热状态、计数器、格式号。Java: `save()`
    pub fn save(&self) -> [i64; SAVED_LEN] {
        [
            self.rated_flow,
            self.rated_voltage,
            self.delay as i64,
            self.auto_reclose as i64,
            self.state as i64,
            self.last_cause as i64,
            self.heat.to_bits() as i64,
            self.reclose_in as i64,
            self.recent_trips as i64,
            RELAY_FORMAT,
        ]
    }

    /// 读档。少于 9 个值时什么都不做。Java: `load(saved)`
    pub fn load(&mut self, saved: &[i64]) {
        if saved.len() < 9 {
            return;
        }
        let (mut flow, mut voltage) = (saved[0], saved[1]);
        if saved.len() < SAVED_LEN {
            // 0.1.11.34：旧格式里额定电压 0 是“关闭”；旧的默认值（不是玩家选的）变成未设置 / 自动。
            let old_default = match self.kind {
                Kind::Fuse => {
                    flow == OLD_FUSE_DEFAULT_FLOW && saved[2] == FUSE_DEFAULT_DELAY as i64
                }
                Kind::Breaker => {
                    flow == OLD_BREAKER_DEFAULT_FLOW && saved[2] == BREAKER_DEFAULT_DELAY as i64
                }
            };
            if old_default && voltage == 0 {
                flow = 0;
            } else if voltage == 0 {
                voltage = VOLTAGE_OFF;
            }
        }
        // Java: `(int) saved[2]`（截断高位）
        self.configure(flow, voltage, saved[2] as i32, saved[3] != 0);
        self.state = State::VALUES[saved[4].clamp(0, State::VALUES.len() as i64 - 1) as usize];
        if self.kind == Kind::Fuse && matches!(self.state, State::Tripped | State::LockedOut) {
            self.state = State::Blown;
        }
        if self.kind == Kind::Breaker && self.state == State::Blown {
            self.state = State::LockedOut;
        }
        self.last_cause = Cause::VALUES[saved[5].clamp(0, Cause::VALUES.len() as i64 - 1) as usize];
        let heat = f64::from_bits(saved[6] as u64);
        // Java: `Double.isFinite(h) ? Math.max(0, Math.min(1, h)) : 0`（-0.0 也读成 +0.0）
        self.heat = if heat.is_finite() && heat > 0.0 {
            heat.min(1.0)
        } else {
            0.0
        };
        self.reclose_in = saved[7].clamp(0, RECLOSE_TICKS as i64) as i32;
        self.recent_trips = saved[8].clamp(0, MAX_RECLOSES as i64 + 1) as i32;
        if self.state == State::Tripped && self.auto_reclose && self.reclose_in == 0 {
            self.reclose_in = RECLOSE_TICKS;
        }
    }
}

/// Java 的 `Math.max(double, double)`：任一边是 NaN 结果就是 NaN（`f64::max` 会丢掉 NaN）。
#[inline]
fn java_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java GameTest: Round11534GameTests.defaultsAndOldSaves（前半）
    //   两种继电器：flowUnset 且 ratedVoltage == VOLTAGE_AUTO；连续 40 tick 通过 1000000 EU 都不动作；
    //   setLineVoltage(32) 后 effectiveVoltage == 32、33 超限、32 不超限；
    //   configure(0, VOLTAGE_OFF, 5, false) 后 1000000 也不超限。
    #[test]
    fn defaults_have_no_flow_rating_and_follow_the_line_voltage() {
        for kind in [Kind::Breaker, Kind::Fuse] {
            let mut relay = ProtectionRelay::new(kind);
            assert!(relay.flow_unset() && relay.rated_voltage() == VOLTAGE_AUTO);
            for tick in 0..40 {
                relay.carry(tick, 1_000_000.0, 32.0);
                assert_eq!(relay.evaluate(tick), Event::None, "{kind:?}");
            }
            relay.set_line_voltage(32);
            assert_eq!(relay.effective_voltage(), 32);
            assert!(relay.voltage_exceeded(33.0) && !relay.voltage_exceeded(32.0));
            relay.configure(0, VOLTAGE_OFF, 5, false);
            assert!(!relay.voltage_exceeded(1_000_000.0));
        }
    }

    // Java GameTest: Round11534GameTests.defaultsAndOldSaves（后半）
    //   旧格式（9 个值）：保险丝 {128, 0, 5, 0, …} → 未设置 / 自动；
    //   断路器 {2000, 0, 20, 1, …} → 流量 2000、电压 VOLTAGE_OFF；save 再 load（新格式）保持不变。
    #[test]
    fn old_saves_load_as_unset_or_keep_chosen_settings() {
        let mut fuse = ProtectionRelay::new(Kind::Fuse);
        fuse.load(&[128, 0, 5, 0, 0, 0, 0, 0, 0]);
        assert!(fuse.flow_unset() && fuse.rated_voltage() == VOLTAGE_AUTO);
        let mut breaker = ProtectionRelay::new(Kind::Breaker);
        breaker.load(&[2000, 0, 20, 1, 0, 0, 0, 0, 0]);
        assert_eq!(
            (breaker.rated_flow(), breaker.rated_voltage()),
            (2000, VOLTAGE_OFF)
        );
        let mut again = ProtectionRelay::new(Kind::Breaker);
        again.load(&breaker.save());
        assert_eq!(
            (again.rated_flow(), again.rated_voltage()),
            (2000, VOLTAGE_OFF)
        );
        // Java: load 的 `oldDefault` 另一半：断路器的旧默认值 512 EU/t、20 tick。
        let mut old_breaker = ProtectionRelay::new(Kind::Breaker);
        old_breaker.load(&[512, 0, 20, 1, 0, 0, 0, 0, 0]);
        assert!(old_breaker.flow_unset() && old_breaker.rated_voltage() == VOLTAGE_AUTO);
        // Java: `if (saved == null || saved.length < 9) return;`
        let mut short = ProtectionRelay::new(Kind::Breaker);
        short.load(&[2000, 0, 20, 1, 0, 0, 0, 0]);
        assert_eq!(short, ProtectionRelay::new(Kind::Breaker));
    }

    // Java: ProtectionRelay 常量和构造函数（保险丝延时 5、不重合；断路器延时 20、自动重合），
    //   save() 的字段顺序和 FORMAT = 2。
    #[test]
    fn constants_defaults_and_save_layout() {
        assert_eq!((RECLOSE_TICKS, MAX_RECLOSES, SETTLE_TICKS), (60, 3, 600));
        assert_eq!((MIN_FLOW, MAX_FLOW), (0, 1 << 31));
        assert_eq!((MIN_DELAY, MAX_DELAY), (1, 1200));
        let fuse = ProtectionRelay::new(Kind::Fuse);
        assert_eq!((fuse.delay(), fuse.auto_reclose()), (5, false));
        let mut breaker = ProtectionRelay::new(Kind::Breaker);
        assert_eq!((breaker.delay(), breaker.auto_reclose()), (20, true));
        assert!(breaker.conducts());
        breaker.configure(300, 512, 40, true);
        assert_eq!(breaker.save(), [300, 512, 40, 1, 0, 0, 0, 0, 0, 2]);
        // Java: configure 夹到范围；保险丝的 autoReclose 恒为 false。
        breaker.configure(-5, -9, 0, true);
        assert_eq!(
            (
                breaker.rated_flow(),
                breaker.rated_voltage(),
                breaker.delay()
            ),
            (0, VOLTAGE_OFF, 1)
        );
        breaker.configure(i64::MAX, i64::MAX, 5000, true);
        assert_eq!(
            (
                breaker.rated_flow(),
                breaker.rated_voltage(),
                breaker.delay()
            ),
            (1 << 31, 1 << 31, 1200)
        );
        let mut fuse = fuse;
        fuse.configure(100, 0, 5, true);
        assert!(!fuse.auto_reclose());
    }

    // Java: 类注释“it opens after `delay` ticks at twice the rated flow”：
    //   每 tick 加 (2² − 1) / (3 × delay) = 1 / delay。delay 取 4（1/4 在二进制里精确），第 4 个 tick 跳闸。
    //   跳闸后 60 tick 自动重合（RECLOSE_TICKS）。
    #[test]
    fn overload_trips_after_the_delay_and_recloses() {
        let mut breaker = ProtectionRelay::new(Kind::Breaker);
        breaker.configure(100, VOLTAGE_OFF, 4, true);
        for tick in 0..3 {
            breaker.carry(tick, 200.0, 32.0);
            assert_eq!(breaker.evaluate(tick), Event::None);
        }
        assert_eq!(breaker.heat(), 0.75);
        // 一个 tick 里的多笔输送相加。
        breaker.carry(3, 150.0, 32.0);
        breaker.carry(3, 50.0, 128.0);
        assert_eq!(breaker.evaluate(3), Event::Trip);
        assert_eq!(
            (
                breaker.state(),
                breaker.last_cause(),
                breaker.last_trip_at()
            ),
            (State::Tripped, Cause::Overload, 3)
        );
        assert_eq!(
            (breaker.last_flow(), breaker.last_voltage()),
            (200.0, 128.0)
        );
        assert!(!breaker.conducts());
        assert_eq!((breaker.reclose_in(), breaker.recent_trips()), (60, 1));
        for tick in 4..63 {
            assert_eq!(breaker.evaluate(tick), Event::None);
        }
        assert_eq!(breaker.evaluate(63), Event::Reclose);
        assert!(breaker.conducts());
    }

    // Java: evaluate 的冷却 `heat = max(0, heat - 1 / (4 * delay))`，和不超过额定时不升温。
    //   delay 4：过载一 tick 后 heat 0.25，之后每 tick 减 1/16。
    #[test]
    fn heat_cools_below_the_rating() {
        let mut breaker = ProtectionRelay::new(Kind::Breaker);
        breaker.configure(100, VOLTAGE_OFF, 4, true);
        breaker.carry(0, 200.0, 32.0);
        breaker.evaluate(0);
        assert_eq!(breaker.heat(), 0.25);
        breaker.carry(1, 100.0, 32.0);
        breaker.evaluate(1);
        assert_eq!(breaker.heat(), 0.1875);
        // 没有 carry 的 tick 流量按 0 算。
        for tick in 2..10 {
            breaker.evaluate(tick);
        }
        assert_eq!(breaker.heat(), 0.0);
        assert_eq!(breaker.last_flow(), 0.0);
    }
}

// 后一半测试（短路、闭锁、稳定期、读档整理）在 `protection_relay/tests_trips.rs`，让每个文件不超过 600 行。
#[cfg(test)]
mod tests_trips;
