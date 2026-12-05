//! 公平分配的测试（一）：均分、阶段、优先级。测试用的小工具也在这里，另外两个测试文件共用。

use super::share::{max_min_lossless, stage_demand};
use super::*;
use crate::core::runtime::energy::engine::consts::{
    COARSE_BITS, MAX_RANK, MAX_WHOLE, NORMAL_TIER, STAGE_ORDER, TIERS,
};
use crate::core::runtime::energy::engine::domain_distributor::{Domain, SharedStorage};
use crate::core::runtime::energy::engine::energy_amount::EnergyAmount;
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::engine::route_costs::LossRow;

pub(super) fn eu(whole: i64) -> EnergyAmount {
    EnergyAmount::of(whole).unwrap()
}

pub(super) fn generator(budget: i64, packet: i64) -> Source {
    Source::of_class(eu(budget), packet, 0).unwrap()
}

pub(super) fn storage_source(budget: i64, packet: i64) -> Source {
    Source::of_class(eu(budget), packet, 1).unwrap()
}

pub(super) fn load(room: i64, rated: Option<i64>) -> Receiver {
    Receiver::of_class(eu(room), rated.map(eu), 0).unwrap()
}

pub(super) fn storage(room: i64, rated: Option<i64>) -> Receiver {
    Receiver::of_class(eu(room), rated.map(eu), 1).unwrap()
}

/// 一条母线：每个源一个条目，`losses[source][receiver]` 是路径损耗（milli-EU），-1 不可达。
pub(super) fn bus(
    sources: &[Source],
    receivers: &[Receiver],
    losses: &[Vec<i64>],
    shared: &[SharedStorage],
    loss: LineLoss,
    rotation: i64,
) -> Round {
    let ids: Vec<u32> = (0..sources.len() as u32).collect();
    let rows: Vec<LossRow<'_>> = losses.iter().map(|row| LossRow(row)).collect();
    let domains = [Domain::new(&ids, &rows).unwrap()];
    let contacts: Vec<i32> = (0..receivers.len() as i32).collect();
    allocate(
        sources, &domains, &contacts, receivers, shared, loss, rotation,
    )
    .unwrap()
}

pub(super) fn free(sources: usize, receivers: usize) -> Vec<Vec<i64>> {
    vec![vec![0; receivers]; sources]
}

/// 类注释的不变量：扣款总和 = 输送总和 + 损耗；每笔输送的明细加起来等于各端的合计。
pub(super) fn assert_conserved(round: &Round) {
    let mut debit = 0u128;
    let mut credit = 0u128;
    for i in 0..round.source_count() {
        debit += round.debit(i).units();
    }
    for r in 0..round.receiver_count() {
        credit += round.credit(r).units();
    }
    assert_eq!(debit, credit + round.dissipated().units());
    let mut trace_debit = 0u128;
    let mut trace_credit = 0u128;
    for delivery in round.deliveries() {
        trace_debit += delivery.source_debit().units();
        trace_credit += delivery.credit.units();
        assert!(!delivery.credit.is_zero());
    }
    assert_eq!(trace_debit, debit);
    assert_eq!(trace_credit, credit);
}

// Java: FairShareDistributor.java `COARSE_BITS = 24`、`MAX_RANK = 3`、`TIERS = 3, NORMAL_TIER = 1`、
//   `STAGE_ORDER = {0, 2, 1, 3}`、`MAX_WHOLE = 1L << 38`。
#[test]
fn constants_match_java() {
    assert_eq!(COARSE_BITS, 24);
    assert_eq!(MAX_RANK, 3);
    assert_eq!(TIERS, 3);
    assert_eq!(NORMAL_TIER, 1);
    assert_eq!(STAGE_ORDER, [0, 2, 1, 3]);
    assert_eq!(MAX_WHOLE, 274_877_906_944);
}

// Java GameTest: Round1112GameTests.maxMinShareMeetsSmallDemandsFirst
//   maxMinLossless({Long.MAX_VALUE / 4, 32, 32, 512}, 1000) == {468, 32, 32, 468}
//   maxMinLossless({100, 100, 100}, 100)：总和 100，最大最小差 <= 1
//   maxMinLossless({10, 0, 20}, 100) == {10, 0, 20}
#[test]
fn max_min_share_meets_small_demands_first() {
    let (mut sorted, mut planned) = (Vec::new(), Vec::new());
    max_min_lossless(
        &[i64::MAX / 4, 32, 32, 512],
        1000,
        &mut sorted,
        &mut planned,
    );
    assert_eq!(planned, [468, 32, 32, 468]);
    max_min_lossless(&[100, 100, 100], 100, &mut sorted, &mut planned);
    assert_eq!(planned.iter().sum::<i64>(), 100);
    assert!(planned.iter().max().unwrap() - planned.iter().min().unwrap() <= 1);
    // Java: maxMinLossless 的注释：“The rest ... goes to the first receivers above the level”。
    assert_eq!(planned, [34, 33, 33]);
    max_min_lossless(&[10, 0, 20], 100, &mut sorted, &mut planned);
    assert_eq!(planned, [10, 0, 20]);
}

// Java GameTest: Round1112GameTests.maxMinShareMeetsSmallDemandsFirst
//   stageDemand(0, 0, 120_000_000, -1, 0) == 120_000_000（“load stage 0”）
//   stageDemand(0, 1, 40_000, 32, 32) == 32（“relay stage 0”）
//   stageDemand(0, 1, 40_000, 32, 0) == 0（“storage without relay stage 0”）
//   stageDemand(2, 1, 40_000, 32, 0) == 32（“storage stage 2”）
#[test]
fn stage_demand_matches_the_gametest() {
    assert_eq!(stage_demand(0, 0, 120_000_000, -1, 0), 120_000_000);
    assert_eq!(stage_demand(0, 1, 40_000, 32, 32), 32);
    assert_eq!(stage_demand(0, 1, 40_000, 32, 0), 0);
    assert_eq!(stage_demand(2, 1, 40_000, 32, 0), 32);
    // Java: stageDemand 的其余分支：阶段 1 / 3 是剩余容量，各只给自己的类别。
    assert_eq!(stage_demand(1, 0, 300, 32, 0), 300);
    assert_eq!(stage_demand(1, 1, 300, 32, 0), 0);
    assert_eq!(stage_demand(3, 1, 300, 32, 0), 300);
    assert_eq!(stage_demand(3, 0, 300, 32, 0), 0);
    assert_eq!(stage_demand(2, 0, 300, 32, 0), 0);
}

// Java GameTest: FairGridGameTests.seriesFurnacesGetEqualShares
//   一个 BatBox（32 EU/t）给三台电炉供电，10 tick：最大最小差 <= 2 EU，合计 |total - 320| <= 3。
//   电炉容量 300 EU（测试注释：“A furnace holds 300 EU ... about 107 EU each”）。
#[test]
fn series_furnaces_get_equal_shares() {
    let mut gained = [0u128; 3];
    for tick in 0..10 {
        let sources = [storage_source(32, 32)];
        let receivers: Vec<Receiver> = gained
            .iter()
            .map(|&got| {
                Receiver::of_class(
                    EnergyAmount::from_units(got)
                        .unwrap()
                        .room_below(300)
                        .unwrap(),
                    None,
                    0,
                )
                .unwrap()
            })
            .collect();
        let round = bus(
            &sources,
            &receivers,
            &free(1, 3),
            &[],
            LineLoss::Lossless,
            tick,
        );
        assert_conserved(&round);
        // 每 tick 恰好送出 32 EU。
        assert_eq!(round.debit(0), eu(32));
        for (r, got) in gained.iter_mut().enumerate() {
            *got += round.credit(r).units();
        }
    }
    let unit = EnergyAmount::UNITS as u128;
    let (min, max) = (*gained.iter().min().unwrap(), *gained.iter().max().unwrap());
    assert!(min > 0);
    assert!(max - min <= 2 * unit);
    let total: u128 = gained.iter().sum();
    assert!(total.abs_diff(320 * unit) <= 3 * unit);
}

// Java GameTest: FairGridGameTests.idleFurnaceDoesNotAttenuateOthers
//   已满的电炉不占份额，另外两台差 <= 2，合计 10 × 32（误差 <= 3）；即每 tick 各 16 EU。
#[test]
fn idle_furnace_does_not_attenuate_others() {
    let sources = [storage_source(32, 32)];
    let receivers = [load(0, None), load(300, None), load(300, None)];
    let round = bus(
        &sources,
        &receivers,
        &free(1, 3),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_conserved(&round);
    assert!(round.credit(0).is_zero());
    assert_eq!(round.credit(1), eu(16));
    assert_eq!(round.credit(2), eu(16));
}

// Java GameTest: FairGridGameTests.loadsBeforeStorage
//   电炉没充满之前，同一条线上的 MFE 电量保持 0（“Storage charged before the load was full”）。
#[test]
fn loads_before_storage() {
    let sources = [storage_source(32, 32)];
    let receivers = [load(300, None), storage(4_000_000, Some(512))];
    let round = bus(
        &sources,
        &receivers,
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(round.credit(0), eu(32));
    assert!(round.credit(1).is_zero());
    // 电炉满了之后才轮到储能。
    let receivers = [load(0, None), storage(4_000_000, Some(512))];
    let round = bus(
        &sources,
        &receivers,
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(round.credit(1), eu(32));
}

// Java GameTest: Round1122GameTests.criticalLoadIsServedFirst
//   32 EU/t 供两个各要 32 EU/t 的负载：都普通时平分（40 tick 的差 <= 64）；
//   A 可延后、B 重要时 A 得 0、B > 0；对调后结果对调。
#[test]
fn critical_load_is_served_first() {
    let sources = [generator(32, 32)];
    let sink =
        |tier: u8| Receiver::with_tier(eu(32), Some(eu(32)), 0, EnergyAmount::ZERO, tier).unwrap();
    let normal = bus(
        &sources,
        &[sink(1), sink(1)],
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(normal.credit(0), eu(16));
    assert_eq!(normal.credit(1), eu(16));
    let b_first = bus(
        &sources,
        &[sink(2), sink(0)],
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert!(b_first.credit(0).is_zero());
    assert_eq!(b_first.credit(1), eu(32));
    let a_first = bus(
        &sources,
        &[sink(0), sink(2)],
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(a_first.credit(0), eu(32));
    assert!(a_first.credit(1).is_zero());
}

// Java GameTest: Round111276GameTests.storageGetsItsShareBeforeALoadsBuffer
//   两个 32 EU/t 的源、一个负载（额定 32、空间 1024）、一个 BatBox（额定 32），都普通：
//   负载每 tick 32、BatBox 每 tick 32（60 tick 内 BatBox >= 32 × 50）。
#[test]
fn storage_gets_its_share_before_a_loads_buffer() {
    let sources = [generator(32, 32), generator(32, 32)];
    let receivers = [load(1024, Some(32)), storage(40_000, Some(32))];
    let round = bus(
        &sources,
        &receivers,
        &free(2, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_conserved(&round);
    assert_eq!(round.credit(0), eu(32));
    assert_eq!(round.credit(1), eu(32));
}

// Java GameTest: Round111276GameTests.aCriticalBatteryChargesBeforeADeferrableLoad
//   都普通时负载先（40 tick 里储电箱增加 <= 32）；储电箱重要、负载可延后时
//   储电箱 40 tick 增加 > 32 × 30，负载得 0。
#[test]
fn a_critical_battery_charges_before_a_deferrable_load() {
    let sources = [generator(32, 32)];
    let both_normal = bus(
        &sources,
        &[load(32, Some(32)), storage(40_000, Some(32))],
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(both_normal.credit(0), eu(32));
    assert!(both_normal.credit(1).is_zero());
    let receivers = [
        Receiver::with_tier(eu(32), Some(eu(32)), 0, EnergyAmount::ZERO, 2).unwrap(),
        Receiver::with_tier(eu(40_000), Some(eu(32)), 1, EnergyAmount::ZERO, 0).unwrap(),
    ];
    let round = bus(
        &sources,
        &receivers,
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert!(round.credit(0).is_zero());
    assert_eq!(round.credit(1), eu(32));
}

// Java GameTest: Round1112GameTests.storageFeedingMachinesIsNotStarvedByAHugeLoad
//   发电机同时喂分子重组仪（没有输入上限、1.2 亿空间）和一个给电炉供电的 BatBox：
//   BatBox 拿到它的输出速率（中继需求 32），重组仪也有电。
// 数字按类注释的阶段 0 规则和 maxMinShareMeetsSmallDemandsFirst 的水位手算：
//   预算 512，需求 {120000000, 32} → {480, 32}。
#[test]
fn storage_feeding_machines_is_not_starved_by_a_huge_load() {
    let sources = [generator(512, 512)];
    let relaying = Receiver::with_tier(eu(40_000), Some(eu(32)), 1, eu(32), NORMAL_TIER).unwrap();
    let receivers = [load(120_000_000, None), relaying];
    let round = bus(
        &sources,
        &receivers,
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_conserved(&round);
    assert_eq!(round.credit(1), eu(32));
    assert_eq!(round.credit(0), eu(480));
    // 不转供的储能（中继需求 0）在重组仪吃满预算时什么都拿不到。
    let plain = [load(120_000_000, None), storage(40_000, Some(32))];
    let round = bus(&sources, &plain, &free(1, 2), &[], LineLoss::Lossless, 0);
    assert!(round.credit(1).is_zero());
    assert_eq!(round.credit(0), eu(512));
}

// Java GameTest: Round1151GameTests.feBatteryGetsItsFairShareWithSiStorage
//   外部电池和 MFSU 并列，各分到 64 EU/t 发电机盈余的一半（max-min）。
#[test]
fn storage_receivers_share_the_surplus_equally() {
    let sources = [generator(64, 64)];
    let foreign_battery = Receiver::of_class(eu(1_000_000), None, 1).unwrap();
    let receivers = [storage(40_000_000, Some(2048)), foreign_battery];
    let round = bus(
        &sources,
        &receivers,
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(round.credit(0), eu(32));
    assert_eq!(round.credit(1), eu(32));
}
