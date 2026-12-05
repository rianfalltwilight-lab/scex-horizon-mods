//! 特殊导线状态的测试。期望值的来源写在每条测试上。引擎里整条线路的行为（检测线真的被电流
//! 点亮、分流线真的断电）在 `runtime/energy/independent_si_energy/tests_independent.rs`。

use mod_api::{Compound, Tag};

use super::*;
use crate::core::api::energy::storage::CableTier;
use crate::core::platform::nbt;
use crate::core::runtime::energy::engine::protection_relay::State;

fn breaker() -> IndependentSpecialCable {
    IndependentSpecialCable::new(CableKind::Protective(Kind::Breaker))
}

fn fuse() -> IndependentSpecialCable {
    IndependentSpecialCable::new(CableKind::Protective(Kind::Fuse))
}

// Java GameTest: EnergyBoundaryGameTests.detectorPollsLatestTickInsteadOfLatchingOldPulses
//   源只在第 40 tick 发一次电、第 70–109 tick 连续发电；断言第 70 tick `detector.signal() == 0`
//   （"An old isolated pulse was latched at the next 32-tick poll"）、第 110 tick `== 15`、
//   第 150 tick `== 0`（"Idle detector failed to switch off"）。
// Java: sampleDetector：`(now - samplingOrigin) % 32 == 0` 时 `setActive(lastTransfer >= now - 1)`。
//   这里轮询起点取 0，所以轮询在第 32、64、96、128 tick。
#[test]
fn a_detector_polls_the_latest_tick_and_does_not_latch_old_pulses() {
    let mut detector = IndependentSpecialCable::new(CableKind::Detector);
    detector.set_level(0);
    assert!(detector.conducts() && detector.conducts_now(true) && !detector.active());
    let mut signals = vec![0; 151];
    for now in 1..=150 {
        // 引擎在一个 tick 结束时先轮询检测线，再结算（结算里才有这个 tick 的输送）。
        detector.sample_detector(now);
        signals[now as usize] = detector.signal();
        if now == 40 || (70..110).contains(&now) {
            detector.delivered(now);
        }
    }
    assert_eq!((signals[70], signals[110], signals[150]), (0, 15, 0));
    // 检测线不看红石输入；同一个 tick 不轮询两次。
    assert!(!detector.refresh_input(true));
    detector.set_level(0);
    detector.delivered(31);
    assert!(detector.sample_detector(32) && !detector.sample_detector(32));
    assert!(detector.dirty() && detector.take_state_stale() && !detector.take_state_stale());
}

// Java GameTest: EnergyBoundaryGameTests.poweredSplitterStopsFlowAndResumesWhenSignalRemoved
//   分流线上面放红石块后汇收到 0（"Redstone-powered splitter still conducted"），拿掉后恢复 32。
// Java: closedBy：分流线 `!world.hasNeighborSignal(worldPosition)`；refreshInput 只在状态变了时为真。
#[test]
fn a_powered_splitter_stops_conducting() {
    let mut splitter = IndependentSpecialCable::new(CableKind::Splitter);
    assert!(splitter.conducts() && splitter.active() && splitter.signal() == 0);
    assert!(!splitter.refresh_input(false));
    assert!(splitter.refresh_input(true));
    assert!(!splitter.conducts() && !splitter.conducts_now(true));
    assert!(!splitter.refresh_input(true));
    assert!(splitter.refresh_input(false));
    assert!(splitter.conducts());
    assert!(!splitter.protective() && splitter.relay().is_none());
}

// Java GameTest: Round1122GameTests.breakerTripsReclosesAndLocksOut
//   `configure(wire, 8, 0, 2, true)`，每 tick 32 EU 流过：跳闸，3 秒后重合，共重合 3 次，第 4 次跳闸闭锁；
//   第 320 tick 断言状态 LOCKED_OUT、`recentTrips == 4`、有 BREAKER_LOCKOUT 告警；
//   `configure(wire, 1024, 0, 20, true)` + `resetProtection()` 返回 true，之后 CLOSED 并导通。
#[test]
fn a_breaker_trips_recloses_three_times_and_locks_out() {
    let mut cable = breaker();
    cable.configure(8, 0, 2, true);
    let mut alarms = Vec::new();
    for now in 0..320 {
        cable.refresh_input(false);
        if cable.conducts() {
            cable.carry(now, 32.0, 32.0);
        }
        if let Some(report) = cable.evaluate_protection(now) {
            alarms.push((report.alarm, report.opened));
        }
    }
    use Alarm::{BreakerLockout, BreakerReclose, BreakerTrip};
    let expected = [
        (BreakerTrip, true),
        (BreakerReclose, false),
        (BreakerTrip, true),
        (BreakerReclose, false),
        (BreakerTrip, true),
        (BreakerReclose, false),
        (BreakerLockout, true),
    ];
    assert_eq!(alarms, expected);
    let relay = cable.relay().unwrap();
    assert_eq!((relay.state(), relay.recent_trips()), (State::LockedOut, 4));
    assert!(!cable.conducts_now(false));

    cable.configure(1024, 0, 20, true);
    let reset = cable.reset_protection(320).unwrap();
    assert_eq!(
        (reset.alarm, reset.value, reset.opened),
        (Alarm::BreakerReset, 0.0, false)
    );
    assert!(cable.reset_protection(320).is_none());
    assert!(cable.refresh_input(false) && cable.conducts());
    // 断路器合着时，红石信号也能把它断开。Java: closedBy
    assert!(!cable.conducts_now(true));
}

// Java GameTest: Round1122GameTests.fuseBlowsOnceAndIsRestored
//   `configure(wire, 8, 0, 1, false)`，每 tick 32 EU：状态 BLOWN（"the fuse did not blow"），方块状态的
//   `active` 是 false（"the blown fuse still shows active"）；`configure(wire, 1024, 0, 20, false)` +
//   `resetProtection()` 之后 CLOSED 并导通。类注释："stays open (redstone does not matter)"。
#[test]
fn a_fuse_blows_once_and_is_restored() {
    let mut cable = fuse();
    cable.configure(8, 0, 1, false);
    // 没熔断的保险丝不看红石。Java: closedBy `relay.kind() == FUSE || !hasNeighborSignal`
    assert!(cable.conducts_now(true) && !cable.refresh_input(true));
    cable.carry(5, 32.0, 32.0);
    let report = cable.evaluate_protection(5).unwrap();
    assert_eq!(
        (report.alarm, report.cause),
        (Alarm::FuseBlown, Cause::Overload)
    );
    assert_eq!(
        (report.value, report.opened, report.blown),
        (32.0, true, true)
    );
    assert_eq!(cable.relay().unwrap().state(), State::Blown);
    assert!(cable.refresh_input(false) && !cable.active() && cable.take_state_stale());
    for now in 6..70 {
        assert!(cable.evaluate_protection(now).is_none());
        assert!(!cable.conducts_now(false));
    }
    cable.configure(1024, 0, 20, false);
    assert_eq!(
        cable.reset_protection(70).unwrap().alarm,
        Alarm::BreakerReset
    );
    assert!(cable.refresh_input(false) && cable.conducts());
}

// Java GameTest: Round11534GameTests.overvoltageOpensBeforeTheCommit
//   MFE → 玻璃纤维线 → 断路器线 → 锡线 → LV 机器：断言 `relay.lineVoltage() == 32`、状态不是 CLOSED、
//   `lastCause() == OVERVOLTAGE`（512 EU 的包）。
// Java: refreshLineVoltage：旁边普通线缆里最低的 `getCableTier().getPowerRating()`；一根都没有，或者
//   `>= ProtectionRelay.MAX_FLOW` 时是 0；20 tick 内不重新算。
//   锡线是 LV（额定 32）；玻璃纤维线用的等级这次没查，这里用 IV，只要不低于 32 结果相同。
#[test]
fn a_protective_cable_follows_the_weakest_cable_beside_it() {
    let (glass, tin) = (CableTier::Iv.power_rating(), CableTier::Lv.power_rating());
    assert_eq!(tin, 32);
    let mut cable = breaker();
    assert!(cable.voltage_exceeded(512.0, 100, || lowest_cable_limit([glass, tin])));
    assert_eq!(cable.relay().unwrap().line_voltage(), 32);
    // 20 tick 内用记着的值，不再看邻居。
    assert!(!cable.voltage_exceeded(32.0, 119, || panic!("refreshed too early")));
    let report = cable.trip_for_voltage(119).unwrap();
    assert_eq!(
        (report.alarm, report.cause),
        (Alarm::BreakerTrip, Cause::Overvoltage)
    );
    assert_ne!(cable.relay().unwrap().state(), State::Closed);
    assert!(cable.trip_for_voltage(119).is_none());

    let mut alone = fuse();
    assert_eq!(alone.refresh_line_voltage(0, || lowest_cable_limit([])), 0);
    assert_eq!(alone.refresh_line_voltage(20, || 1 << 31), 0);
    assert_eq!(alone.refresh_line_voltage(40, || 128), 128);
    // 不是保护线：没有电压元件。
    let mut splitter = IndependentSpecialCable::new(CableKind::Splitter);
    assert!(!splitter.voltage_exceeded(1e9, 0, || panic!("not protective")));
    assert!(splitter.trip_for_voltage(0).is_none() && splitter.evaluate_protection(0).is_none());
}

// Java: saveAdditional / loadAdditional / getUpdateTag：`active`（boolean）、`scex_poll_age`
//   （`floorMod(gameTime - samplingOrigin, 32)`，读的时候也 floorMod）、检测线的 `RedstoneLevel`
//   （`signal()`）、保护线的 `protection`（`relay.save()`，10 个 long）。发给客户端的只有 `active`
//   和保护线的 `protection`。
#[test]
fn saved_keys_follow_the_java_block_entity() {
    let mut detector = IndependentSpecialCable::new(CableKind::Detector);
    detector.set_level(1000);
    detector.delivered(1031);
    assert!(detector.sample_detector(1032));
    assert_eq!(detector.poll_age(1045), 13);
    let mut saved = Compound::new();
    assert!(detector.differs_from(&saved));
    assert!(detector.write(&mut saved, detector.poll_age(1045)));
    assert!(!detector.dirty() && !detector.differs_from(&saved));
    assert_eq!(saved.get(&"active".into()), Some(&Tag::Byte(1)));
    assert_eq!(saved.get(&"scex_poll_age".into()), Some(&Tag::Int(13)));
    assert_eq!(saved.get(&"RedstoneLevel".into()), Some(&Tag::Int(15)));
    assert_eq!(saved.len(), 3);
    assert_eq!(detector.update_tag().len(), 1);

    // 读档：相位从存档来，下一次轮询在 2000 − 13 + 32 = 2019。
    let mut loaded = IndependentSpecialCable::new(CableKind::Detector);
    loaded.load(&saved, Some(2000));
    assert!(loaded.active() && loaded.signal() == 15);
    assert!(!loaded.sample_detector(2018));
    assert!(loaded.sample_detector(2019) && !loaded.active());
    // 负的相位也拉回 [0, 32)：floorMod(-1, 32) == 31。
    saved.insert("scex_poll_age".into(), Tag::Int(-1));
    loaded.load(&saved, None);
    loaded.set_level(64);
    assert_eq!(loaded.poll_age(64), 31);

    let mut cable = breaker();
    cable.configure(300, 512, 40, true);
    let mut saved = Compound::new();
    cable.write(&mut saved, 0);
    // Java GameTest 没有直接断言这个数组；顺序和 FORMAT = 2 来自 ProtectionRelay.save()。
    let protection = nbt::get_long_array_at(&saved, &nbt::key("protection"));
    assert_eq!(protection, [300, 512, 40, 1, 0, 0, 0, 0, 0, 2]);
    assert!(!saved.contains_key(&"RedstoneLevel".into()));
    assert_eq!(cable.update_tag().len(), 2);
    let mut again = breaker();
    again.load(&saved, Some(0));
    assert_eq!(again.relay(), cable.relay());
    assert!(!again.differs_from(&saved));
}
