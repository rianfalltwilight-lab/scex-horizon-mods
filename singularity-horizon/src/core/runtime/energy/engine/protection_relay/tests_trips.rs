//! `ProtectionRelay` 的测试（二）：短路、闭锁、稳定期、读档整理。前一半在 `protection_relay.rs` 里。

use super::*;

// Java: INSTANT_RATIO = 10：“ten times the rated flow opens the cable in the same tick”；
//   保险丝“blows once; a new fuse item restores it”（reset）。
#[test]
fn a_short_circuit_blows_a_fuse_at_once() {
    let mut fuse = ProtectionRelay::new(Kind::Fuse);
    fuse.configure(100, VOLTAGE_OFF, 5, false);
    // 恰好等于额定流量：不升温。
    fuse.carry(7, 100.0, 32.0);
    assert_eq!(fuse.evaluate(7), Event::None);
    fuse.carry(8, 1000.0, 32.0);
    assert_eq!(fuse.evaluate(8), Event::Blown);
    assert_eq!(
        (fuse.state(), fuse.last_cause()),
        (State::Blown, Cause::ShortCircuit)
    );
    for tick in 9..200 {
        assert_eq!(fuse.evaluate(tick), Event::None);
    }
    assert_eq!(fuse.reset(200), Event::Reset);
    assert_eq!(fuse.reset(201), Event::None);
    assert!(fuse.conducts());
}

// Java: trip()：`recentTrips > MAX_RECLOSES` 时闭锁（“The fourth trip without a quiet period of
//   SETTLE_TICKS locks it out until a player resets it”）；不自动重合的断路器跳闸后 recloseIn = 0，
//   一直断开到复位。tripNow 只对闭合的线缆起作用。
#[test]
fn the_fourth_trip_locks_a_breaker_out() {
    let mut breaker = ProtectionRelay::new(Kind::Breaker);
    let mut tick = 0;
    for trip in 1..=3 {
        assert_eq!(breaker.trip_now(tick, Cause::Overvoltage), Event::Trip);
        assert_eq!(breaker.trip_now(tick, Cause::Overvoltage), Event::None);
        assert_eq!(breaker.recent_trips(), trip);
        for _ in 0..59 {
            tick += 1;
            assert_eq!(breaker.evaluate(tick), Event::None);
        }
        tick += 1;
        assert_eq!(breaker.evaluate(tick), Event::Reclose);
    }
    assert_eq!(breaker.trip_now(tick, Cause::Overvoltage), Event::Lockout);
    assert_eq!(
        (breaker.state(), breaker.reclose_in()),
        (State::LockedOut, 0)
    );
    assert_eq!(breaker.evaluate(tick + 1000), Event::None);
    assert_eq!(breaker.reset(tick + 1001), Event::Reset);
    assert_eq!(breaker.recent_trips(), 0);

    let mut manual = ProtectionRelay::new(Kind::Breaker);
    manual.configure(0, VOLTAGE_OFF, 20, false);
    assert_eq!(manual.trip_now(0, Cause::Overvoltage), Event::Trip);
    for tick in 1..500 {
        assert_eq!(manual.evaluate(tick), Event::None);
    }
    assert_eq!(manual.state(), State::Tripped);
}

// Java: evaluate 的 `recentTrips > 0 && tick - closedAt >= SETTLE_TICKS` → 计数清零：
//   重合后安静 600 tick，再跳闸不算连续。
#[test]
fn a_quiet_period_clears_the_trip_count() {
    let mut breaker = ProtectionRelay::new(Kind::Breaker);
    breaker.trip_now(0, Cause::Overvoltage);
    for tick in 1..=60 {
        breaker.evaluate(tick);
    }
    assert!(breaker.conducts());
    assert_eq!(breaker.recent_trips(), 1);
    breaker.evaluate(60 + 599);
    assert_eq!(breaker.recent_trips(), 1);
    breaker.evaluate(60 + 600);
    assert_eq!(breaker.recent_trips(), 0);
}

// Java: load 的其余规则：状态和原因夹到合法序号；保险丝的 TRIPPED / LOCKED_OUT 读成 BLOWN，
//   断路器的 BLOWN 读成 LOCKED_OUT；热状态夹到 [0, 1]，非有限值是 0；recloseIn 夹到 [0, 60]，
//   recentTrips 夹到 [0, 4]；自动重合的 TRIPPED 断路器 recloseIn 为 0 时补成 60。
#[test]
fn loading_sanitises_the_saved_state() {
    let half = 0.5f64.to_bits() as i64;
    let not_a_number = f64::NAN.to_bits() as i64;
    let mut breaker = ProtectionRelay::new(Kind::Breaker);
    breaker.load(&[300, 512, 40, 1, 1, 3, half, 0, 9, 2]);
    assert_eq!(
        (breaker.state(), breaker.last_cause(), breaker.heat()),
        (State::Tripped, Cause::Overvoltage, 0.5)
    );
    assert_eq!((breaker.reclose_in(), breaker.recent_trips()), (60, 4));
    breaker.load(&[300, 512, 40, 1, 3, 99, not_a_number, 500, -3, 2]);
    assert_eq!(
        (breaker.state(), breaker.last_cause(), breaker.heat()),
        (State::LockedOut, Cause::Overvoltage, 0.0)
    );
    assert_eq!((breaker.reclose_in(), breaker.recent_trips()), (60, 0));
    let mut fuse = ProtectionRelay::new(Kind::Fuse);
    fuse.load(&[300, 0, 5, 1, 2, -4, 7.5f64.to_bits() as i64, 0, 0, 2]);
    assert_eq!(
        (fuse.state(), fuse.last_cause(), fuse.heat()),
        (State::Blown, Cause::None, 1.0)
    );
    // 新格式里电压 0 就是自动，不改成关闭。
    assert_eq!(fuse.rated_voltage(), VOLTAGE_AUTO);
    assert!(!fuse.auto_reclose());
}
