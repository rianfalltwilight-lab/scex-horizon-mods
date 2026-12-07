//! 从 `fe_ledger.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use super::*;
use crate::core::api::energy::storage::CableTier;

fn whole(eu: i64) -> EnergyAmount {
    EnergyAmount::of(eu).unwrap()
}

// Java GameTest: Round1139GameTests.feRatioIsOneLosslessConstant
//   `ratio == 4`，以及 fe 从 0 到 10000：`FeLedger.fe(FeLedger.eu(fe)) == fe`。
#[test]
fn fe_survives_the_trip_to_eu_and_back() {
    assert_eq!(FE_PER_EU, 4);
    for amount in 0..=10_000 {
        assert_eq!(fe(eu(amount).unwrap()), amount);
    }
}

// Java: FeLedger.eu = `new EnergyAmount(fe / 4, (fe % 4) * (UNITS / 4))`，负数抛 "Negative FE"。
#[test]
fn eu_of_fe_matches_the_java_expression() {
    let units = EnergyAmount::UNITS;
    assert_eq!(eu(0), Some(EnergyAmount::ZERO));
    assert_eq!(eu(1), Some(EnergyAmount::new(0, units / 4).unwrap()));
    assert_eq!(eu(4), Some(whole(1)));
    assert_eq!(eu(7), Some(EnergyAmount::new(1, 3 * (units / 4)).unwrap()));
    assert_eq!(
        eu(i32::MAX),
        Some(EnergyAmount::new(536_870_911, 3 * (units / 4)).unwrap())
    );
    assert_eq!(eu(-1), None);
}

// Java: FeLedger.fe：`whole >= Integer.MAX_VALUE / 4 + 1` 时是 Integer.MAX_VALUE；
//   否则 `whole * 4 + fraction / (UNITS / 4)`（向下取整）。
#[test]
fn fe_of_eu_floors_and_saturates() {
    let units = EnergyAmount::UNITS;
    assert_eq!(fe(EnergyAmount::ZERO), 0);
    // 不到 1/4 EU 的小数部分不够 1 FE。
    assert_eq!(fe(EnergyAmount::new(0, units / 4 - 1).unwrap()), 0);
    assert_eq!(fe(EnergyAmount::new(2, units / 2).unwrap()), 10);
    assert_eq!(
        fe(EnergyAmount::new(536_870_911, units - 1).unwrap()),
        i32::MAX
    );
    assert_eq!(fe(whole(536_870_912)), i32::MAX);
    assert_eq!(fe(whole(i64::MAX)), i32::MAX);
}

// Java GameTest: Round1144GameTests.ledgerSharesOneInputBudget（逐句照搬）。
#[test]
fn the_ledger_shares_one_input_budget() {
    let mut clock = 100;
    let mut storage = CustomEuEnergyStorage::new(10_000, 100, 100, CableTier::Lv);
    let mut ledger = FeLedger::new();
    // "the FE room of 100 EU/t is not 400 FE"
    assert_eq!(
        ledger.at(&mut storage, clock, true).receive(i32::MAX, true),
        400
    );
    ledger
        .at(&mut storage, clock, true)
        .count_native_input(whole(60));
    // "60 native EU did not leave 160 FE"
    assert_eq!(
        ledger.at(&mut storage, clock, true).receive(i32::MAX, true),
        160
    );
    ledger
        .at(&mut storage, clock, true)
        .count_native_input(EnergyAmount::new(0, EnergyAmount::UNITS / 8).unwrap());
    // "a native fraction was not rounded up to a whole FE"
    assert_eq!(
        ledger.at(&mut storage, clock, true).receive(i32::MAX, true),
        159
    );
    // "the ledger refused FE within the room"
    assert_eq!(
        ledger.at(&mut storage, clock, true).receive(100, false),
        100
    );
    // "100 FE did not count as 25 EU"
    assert_eq!(ledger.input_this_tick(clock), whole(25));
    // "whole-EU input does not share the room"
    assert_eq!(
        ledger
            .at(&mut storage, clock, true)
            .receive_whole_eu(1_000, true),
        14
    );
    clock += 1;
    // "the budget did not renew on the next tick"
    assert_eq!(
        ledger.at(&mut storage, clock, true).receive(i32::MAX, true),
        400
    );
    assert!(ledger.input_this_tick(clock).is_zero());
    assert_eq!(storage.amount(), 25);
}

/// Java: `example.sicore.ComposedStorage` 的储能：
/// `new EnergyComponent(this, 1024, 32, 32, CableTier.LV, …)`，归电网管。
fn composed_storage() -> CustomEuEnergyStorage {
    let mut storage = CustomEuEnergyStorage::new(1024, 32, 32, CableTier::Lv);
    storage.set_network_controlled(true).unwrap();
    storage
}

// Java GameTest: CoreGameTests.mixedInputSimulationPersistenceAndRemoval 里账本的部分
//   （EU 端口是 `ledger.receiveWholeEu`，FE 端口是 `ledger.receive`）。
#[test]
fn eu_and_fe_input_share_the_tick_budget() {
    let mut storage = composed_storage();
    let mut ledger = FeLedger::new();
    let tick = 5;
    // "Input simulation is incorrect" / "Simulation changed the balance"
    assert_eq!(
        ledger
            .at(&mut storage, tick, true)
            .receive_whole_eu(32, true),
        32
    );
    assert_eq!(ledger.at(&mut storage, tick, true).receive(128, true), 128);
    assert_eq!(storage.amount(), 0);
    // "EU input failed" / "FE input failed"
    assert_eq!(
        ledger
            .at(&mut storage, tick, true)
            .receive_whole_eu(16, false),
        16
    );
    assert_eq!(ledger.at(&mut storage, tick, true).receive(64, false), 64);
    // "Input budget bypass across interfaces/faces"
    assert_eq!(
        ledger
            .at(&mut storage, tick, true)
            .receive_whole_eu(1, false),
        0
    );
    assert_eq!(ledger.at(&mut storage, tick, true).receive(1, false), 0);
    // "Input conservation failed"
    assert_eq!(storage.amount(), 32);
    // "Next-tick input budget did not reset"
    assert_eq!(ledger.at(&mut storage, tick + 1, true).receive(1, false), 1);
    // "Fractional FE was lost"
    assert!(storage.saved_fraction().unwrap() > 0);
    // "Whole saved EU changed" / "Fractional saved FE changed"（FE 读数 129）
    assert_eq!(storage.amount(), 32);
    assert_eq!(ledger.at(&mut storage, tick + 1, true).energy_stored(), 129);
}

// Java GameTest: CoreGameTests.sharedOutputBudgetAndChangingFaces 里账本的部分。
#[test]
fn eu_and_fe_output_share_the_tick_budget() {
    let mut storage = composed_storage();
    let mut ledger = FeLedger::new();
    let tick = 5;
    assert_eq!(storage.generate_energy_internal(128, false), 128);
    // "Output simulation changed balance"
    assert_eq!(
        ledger
            .at(&mut storage, tick, true)
            .extract_whole_eu(32, true),
        32
    );
    assert_eq!(storage.amount(), 128);
    // "Mixed output failed"
    assert_eq!(
        ledger
            .at(&mut storage, tick, true)
            .extract_whole_eu(16, false),
        16
    );
    assert_eq!(ledger.at(&mut storage, tick, true).extract(64, false), 64);
    // "Output budget bypass"
    assert_eq!(
        ledger
            .at(&mut storage, tick, true)
            .extract_whole_eu(1, false),
        0
    );
    assert_eq!(ledger.at(&mut storage, tick, true).extract(1, false), 0);
    // "Output conservation failed"
    assert_eq!(storage.amount(), 96);
    // "Output budget did not reset"
    assert_eq!(
        ledger
            .at(&mut storage, tick + 1, true)
            .extract_whole_eu(32, true),
        32
    );
}

// Java: receive / extract / receiveWholeEu / extractWholeEu 开头的检查：
//   `!active.getAsBoolean()` 时都是 0；extract 还要求 `uncertain == 0` 和 `storage.isOutputEnabled()`。
// Java GameTest: CoreGameTests.mixedInputSimulationPersistenceAndRemoval
//   （拆掉方块后 `eu.receive(1, false) == 0 && fe.receiveEnergy(1, false) == 0`，
//   `!eu.canReceive() && !fe.canReceive()`）。
#[test]
fn nothing_moves_when_inactive_uncertain_or_switched_off() {
    let mut storage = composed_storage();
    let mut ledger = FeLedger::new();
    storage.set_energy(100).unwrap();

    let mut gone = ledger.at(&mut storage, 1, false);
    assert_eq!(gone.receive(4, false), 0);
    assert_eq!(gone.receive_whole_eu(1, false), 0);
    assert_eq!(gone.extract(4, false), 0);
    assert_eq!(gone.extract_whole_eu(1, false), 0);
    assert!(!gone.can_receive() && !gone.can_extract());

    ledger.load_uncertain_output(8);
    let mut uncertain = ledger.at(&mut storage, 1, true);
    assert_eq!(uncertain.extract(4, false), 0);
    assert_eq!(uncertain.extract_whole_eu(1, false), 0);
    assert!(uncertain.can_receive() && !uncertain.can_extract());
    // 输入不受影响。
    assert_eq!(uncertain.receive(4, true), 4);
    ledger.write_off_uncertain_output();

    storage.set_output_enabled(false);
    let mut off = ledger.at(&mut storage, 1, true);
    assert_eq!(off.extract(4, false), 0);
    assert_eq!(off.extract_whole_eu(1, false), 0);
    assert!(!off.can_extract());
    assert_eq!(storage.amount(), 100);
}

// Java: port(...).getEnergyStored() = fe(exact)；getMaxEnergyStored() = fe(of(capacity))；
//   canReceive 要求 maxReceive > 0，canExtract 要求 maxExtract > 0。
#[test]
fn the_port_reads_fe_amounts() {
    let mut storage = CustomEuEnergyStorage::new(1024, 32, 0, CableTier::Lv);
    let mut ledger = FeLedger::new();
    storage.set_energy(10).unwrap();
    let port = ledger.at(&mut storage, 0, true);
    assert_eq!(port.energy_stored(), 40);
    assert_eq!(port.max_energy_stored(), 4096);
    assert!(port.can_receive());
    assert!(!port.can_extract());
}

// Java: receive 的 `Math.min(amount, fe(storage.scexExactAmount().roomBelow(storage.getCapacity())))`：
//   快满的储能只收到满为止，小数部分的空间也算。手算：容量 10，余额 9.5 → 还能收 2 FE。
#[test]
fn input_stops_at_the_capacity() {
    let mut storage = CustomEuEnergyStorage::new(10, 100, 100, CableTier::Lv);
    let mut ledger = FeLedger::new();
    storage.set_energy(9).unwrap();
    storage.load_fraction(EnergyAmount::UNITS / 2).unwrap();
    assert_eq!(ledger.at(&mut storage, 0, true).receive(400, true), 2);
    // 整 EU 输入放不下半个 EU 的空间。
    assert_eq!(
        ledger.at(&mut storage, 0, true).receive_whole_eu(5, true),
        0
    );
    assert_eq!(ledger.at(&mut storage, 0, true).receive(400, false), 2);
    assert_eq!(storage.exact_amount(), whole(10));
}

// Java: loadUncertainOutput：`Math.max(0, amount)`、outputRevision++；
//   writeOffUncertainOutput：不为 0 时清零、outputRevision++；extract 每次真的送出也 ++。
#[test]
fn uncertain_output_and_revisions() {
    let mut ledger = FeLedger::new();
    assert_eq!(ledger.output_revision(), 0);
    ledger.load_uncertain_output(-5);
    assert_eq!(ledger.uncertain_output(), 0);
    assert_eq!(ledger.output_revision(), 1);
    ledger.write_off_uncertain_output();
    assert_eq!(ledger.output_revision(), 1);
    ledger.load_uncertain_output(12);
    assert_eq!(ledger.uncertain_output(), 12);
    ledger.write_off_uncertain_output();
    assert_eq!(
        (ledger.uncertain_output(), ledger.output_revision()),
        (0, 3)
    );

    let mut storage = composed_storage();
    storage.set_energy(10).unwrap();
    assert_eq!(ledger.at(&mut storage, 0, true).extract(4, true), 4);
    assert_eq!(ledger.output_revision(), 3);
    assert_eq!(ledger.at(&mut storage, 0, true).extract(4, false), 4);
    assert_eq!(ledger.output_revision(), 4);
}

// Java: EnergyComponent.save / load：`putInt("scex_fe_uncertain_output", …)`、
//   `loadUncertainOutput(tag.getInt("scex_fe_uncertain_output"))`。
#[test]
fn uncertain_output_saves_under_the_java_key() {
    let mut ledger = FeLedger::new();
    ledger.load_uncertain_output(12);
    let mut tag = Compound::new();
    ledger.save(&mut tag);
    assert_eq!(
        tag.get(&"scex_fe_uncertain_output".into()),
        Some(&Tag::Int(12))
    );
    let mut restored = FeLedger::new();
    restored.load(&tag);
    assert_eq!(restored.uncertain_output(), 12);
    restored.load(&Compound::new());
    assert_eq!(restored.uncertain_output(), 0);
}

// Java: pastFrame(now, slot) = `now < slot && 在帧里`：已经记过更晚 tick 的账本，在更早的帧里
//   输入、输出额度都是 0（inputRoom / outputRoom 开头的检查）；帧里的计数不把 tick 往回拨。
//   同一个更早的时刻不在帧里时，按“换了 tick”处理，额度是满的。
#[test]
fn a_ledger_that_counted_a_later_tick_has_no_room_in_an_earlier_frame() {
    let mut storage = composed_storage();
    let mut ledger = FeLedger::new();
    storage.set_energy(100).unwrap();
    assert_eq!(ledger.at(&mut storage, 10, true).receive(4, false), 4);

    let mut frame = ledger.at_frame(&mut storage, 9, true);
    assert_eq!(frame.receive(4, true), 0);
    assert_eq!(frame.receive_whole_eu(1, true), 0);
    assert_eq!(frame.extract(4, true), 0);
    assert_eq!(frame.extract_whole_eu(1, true), 0);

    // 帧的 tick 不早于账本记的 tick 时，用那个 tick 的额度。
    let mut same = ledger.at_frame(&mut storage, 10, true);
    assert_eq!(same.receive(i32::MAX, true), 124);
    assert_eq!(same.extract_whole_eu(100, true), 32);

    assert_eq!(
        ledger.at(&mut storage, 9, true).receive(i32::MAX, true),
        128
    );
}
