//! 公平分配的测试（二）：线损、电压、共享储能、调度次序、轮转、选路。

use super::share::{rotation_key, source_order};
use super::tests::{assert_conserved, bus, eu, free, generator, load, storage, storage_source};
use super::*;
use crate::core::runtime::energy::engine::domain_distributor::{Domain, SharedStorage};
use crate::core::runtime::energy::engine::energy_amount::EnergyAmount;
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::engine::route_costs::LossRow;

// Java GameTest: Round111279GameTests.proportionalLossIsPaidByTheSource
//   12 格锡线：12 × 0.2 / 32 = 7.5% 损耗，负载得到 32 / 1.075 = 29.8 EU/t（断言 28.5 < x < 31.0），
//   损耗由源承担（源每 tick 发 32）。
#[test]
fn proportional_loss_is_paid_by_the_source() {
    let sources = [generator(32, 32)];
    let receivers = [load(10_000, None)];
    let round = bus(
        &sources,
        &receivers,
        &[vec![12 * 200]],
        &[],
        LineLoss::Proportional,
        0,
    );
    assert_conserved(&round);
    let got = round.credit(0).to_double();
    assert!(got > 28.5 && got < 31.0, "{got}");
    assert!((got - 32.0 / 1.075).abs() < 1e-6, "{got}");
    // 源付的不超过它的 32 EU，且（除了规划网格的一步）全部用掉。
    assert!(round.debit(0) <= eu(32));
    assert!(32.0 - round.debit(0).to_double() < 1e-6);
    assert!((round.dissipated().to_double() - (32.0 - 32.0 / 1.075)).abs() < 1e-6);
    // 同一条线在无损模式下一点不少（build.gradle 给 GameTest 设的模式）。
    let lossless = bus(
        &sources,
        &receivers,
        &[vec![12 * 200]],
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(lossless.credit(0), eu(32));
    assert!(lossless.dissipated().is_zero());
}

// Java GameTest: Round111281GameTests.pooledSourcesEachPayTheirOwnLoss
//   两个 32 EU/t 的源，分别隔 2 格和 10 格锡线：负载得到
//   32 / (1 + 2 × 0.00625) + 32 / (1 + 10 × 0.00625) = 61.7 EU/t（断言 59.5 < x < 63.5），
//   两个源都把产出用完（各自存量 <= 64）。
#[test]
fn pooled_sources_each_pay_their_own_loss() {
    let sources = [generator(32, 32), generator(32, 32)];
    let receivers = [load(10_000, None)];
    let round = bus(
        &sources,
        &receivers,
        &[vec![10 * 200], vec![2 * 200]],
        &[],
        LineLoss::Proportional,
        0,
    );
    assert_conserved(&round);
    let got = round.credit(0).to_double();
    assert!(got > 59.5 && got < 63.5, "{got}");
    // 池按最大比例规划、成员各付各的损耗、剩余预算最多再分两轮（共 3 轮），
    // 所以比理想值少一点点（第三轮之后剩下的零头留在源里）。
    let expected = 32.0 / (1.0 + 2.0 * 0.00625) + 32.0 / (1.0 + 10.0 * 0.00625);
    assert!(
        got <= expected && expected - got < 0.01,
        "{got} vs {expected}"
    );
    for source in 0..2 {
        assert!(round.debit(source) <= eu(32));
        assert!(32.0 - round.debit(source).to_double() < 0.01);
    }
    // 两个源各有一笔输送，各自带自己的损耗。
    assert_eq!(round.deliveries().len(), 2);
    let far = round.deliveries()[0];
    let near = round.deliveries()[1];
    assert!(far.path_loss > near.path_loss);
}

// Java: FairShareDistributor.allocate：`loss == PROPORTIONAL && milli >= den` 的路由被丢弃并记 lossCut
//   （0.1.11.277，“a route to receiver was dropped because its loss takes the whole packet”）。
//   160 格锡线 = 32000 milli-EU = 32 EU 包的全部。
#[test]
fn a_route_whose_loss_takes_the_whole_packet_is_cut() {
    let sources = [generator(32, 32)];
    let receivers = [load(1000, None), load(1000, None)];
    let round = bus(
        &sources,
        &receivers,
        &[vec![160 * 200, 159 * 200]],
        &[],
        LineLoss::Proportional,
        0,
    );
    assert!(round.loss_cut(0));
    assert!(!round.loss_cut(1));
    assert!(round.credit(0).is_zero());
    assert!(!round.credit(1).is_zero());
    // 无损模式下不切。
    let round = bus(
        &sources,
        &receivers,
        &[vec![160 * 200, 159 * 200]],
        &[],
        LineLoss::Lossless,
        0,
    );
    assert!(!round.loss_cut(0));
    assert_eq!(round.credit(0), eu(16));
}

// Java GameTest: EnergyEngineAuditGameTests.characterizeHighTierSourceWithOneEuDemand、
//   Round11531GameTests.overvoltageIgnoresReceiverRoom：包大小由源决定而不是接收端余量，
//   MFE（512 EU 的包、存量充足）送进只剩 1 EU 空间的 BatBox，电压仍是 512。
// Java GameTest: EnergyEngineRegressionGameTests.cableEffectsUseActualPacketAndPreserveRealFuseProtection
//   源只有 1 EU 时是“1 EU 的实际包”，锡线不熔、BatBox 不炸。
// Java: Delivery 的注释：voltage = min(packet, max(debit, budget))。
#[test]
fn voltage_is_the_source_packet_capped_by_what_it_has() {
    let receivers = [storage(1, Some(32))];
    let round = bus(
        &[storage_source(512, 512)],
        &receivers,
        &free(1, 1),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(round.credit(0), eu(1));
    assert_eq!(round.debit(0), eu(1));
    assert_eq!(round.deliveries()[0].voltage, 512.0);

    let receivers = [storage(40_000, Some(32))];
    let round = bus(
        &[storage_source(1, 512)],
        &receivers,
        &free(1, 1),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(round.credit(0), eu(1));
    assert_eq!(round.deliveries()[0].voltage, 1.0);
}

// Java: FairShareDistributor 类注释的“Shared storage”：既是源又是接收方的端口从不给自己供电，
//   它放出的能量会增加自己的容量。
#[test]
fn shared_storage_never_feeds_itself() {
    // 源 0 = 接收方 0（同一个储电箱），另有一个负载。
    let sources = [storage_source(32, 32)];
    let receivers = [storage(1000, Some(32)), load(300, None)];
    let shared = [SharedStorage::new(0, 0, 40_000).unwrap()];
    let round = bus(
        &sources,
        &receivers,
        &free(1, 2),
        &shared,
        LineLoss::Lossless,
        0,
    );
    assert!(round.credit(0).is_zero());
    assert_eq!(round.credit(1), eu(32));
    // 只有自己可送时什么都不动。
    let round = bus(
        &sources,
        &receivers[..1],
        &free(1, 1),
        &shared,
        LineLoss::Lossless,
        0,
    );
    assert!(round.debit(0).is_zero());
    assert!(round.deliveries().is_empty());
}

// Java: FairShareDistributor 类注释的“0.1.11.1: receivers that refuse storage energy”：
//   fromStorage 为 false 的接收方和类别 1 的源之间没有连接。
// Java GameTest: Round1151GameTests.deadBandMeansNoRoundTrips 依赖这条规则（储能之间不来回倒电）。
#[test]
fn a_receiver_can_refuse_storage_energy() {
    let grid_tie =
        Receiver::new(eu(1000), Some(eu(128)), 1, EnergyAmount::ZERO, 1, false, -1).unwrap();
    let from_storage = bus(
        &[storage_source(512, 512)],
        &[grid_tie],
        &free(1, 1),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert!(from_storage.credit(0).is_zero());
    let from_generator = bus(
        &[generator(512, 512)],
        &[grid_tie],
        &free(1, 1),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(from_generator.credit(0), eu(512));
}

// Java: Receiver.group 的 javadoc（0.1.11.275）：同一个电池组（>= 0）的源和接收方不相连，
//   “the boxes of one battery bank share their energy already and must not charge each other”。
#[test]
fn boxes_of_one_bank_do_not_charge_each_other() {
    let bank_source = Source::new(eu(32), 32, 1, 2, true, 7).unwrap();
    let bank_box = Receiver::new(eu(1000), None, 1, EnergyAmount::ZERO, 1, true, 7).unwrap();
    let other_box = Receiver::new(eu(1000), None, 1, EnergyAmount::ZERO, 1, true, 8).unwrap();
    let round = bus(
        &[bank_source],
        &[bank_box, other_box],
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert!(round.credit(0).is_zero());
    assert_eq!(round.credit(1), eu(32));
}

// Java: FairShareDistributor 类注释的“0.1.10.22: merit order”：每个阶段按次序从 0 起访问源；
//   储能只补足发电机供不上的部分（“A storage block gives energy only for demand that the
//   generators cannot supply”）。
#[test]
fn storage_only_covers_what_generators_cannot() {
    let sources = [
        Source::new(eu(512), 512, 1, 2, true, -1).unwrap(),
        Source::new(eu(20), 32, 0, 0, true, -1).unwrap(),
    ];
    let receivers = [load(32, Some(32))];
    let round = bus(
        &sources,
        &receivers,
        &free(2, 1),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_conserved(&round);
    assert_eq!(round.debit(1), eu(20));
    assert_eq!(round.debit(0), eu(12));
    assert_eq!(round.credit(0), eu(32));
}

// Java: Source.chargesStorage 的 javadoc（0.1.10.22）：为 false 的源在两个储能阶段什么都不给
//   （经济调度：燃料不为储能充电）；负载照常供电。
#[test]
fn a_source_that_does_not_charge_storage_skips_the_storage_stages() {
    let fuel = Source::new(eu(64), 32, 0, 2, false, -1).unwrap();
    let receivers = [load(16, Some(16)), storage(40_000, Some(32))];
    let round = bus(&[fuel], &receivers, &free(1, 2), &[], LineLoss::Lossless, 0);
    assert_eq!(round.credit(0), eu(16));
    assert!(round.credit(1).is_zero());
    // 带中继需求的储能在阶段 0 和负载一起拿电，不算“储能阶段”。
    let relaying = Receiver::with_tier(eu(40_000), Some(eu(32)), 1, eu(32), 1).unwrap();
    let round = bus(
        &[fuel],
        &[load(16, Some(16)), relaying],
        &free(1, 2),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!(round.credit(1), eu(32));
}

// Java: sourceOrder 的 javadoc：每个次序内从 `rotation mod size` 开始轮转；
//   rotationKey：“Equal keys give equal visit orders”，每个次序占 4096 进制的一位。
#[test]
fn sources_of_one_rank_take_turns() {
    let sources = [
        generator(1, 32),
        storage_source(1, 32),
        generator(1, 32),
        generator(1, 32),
    ];
    let mut order = Vec::new();
    source_order(&sources, 0, &mut order);
    assert_eq!(order, [0, 2, 3, 1]);
    source_order(&sources, 1, &mut order);
    assert_eq!(order, [2, 3, 0, 1]);
    source_order(&sources, 5, &mut order);
    assert_eq!(order, [3, 0, 2, 1]);
    // Java: `Math.floorMod(rotation, size)`：负的 rotation 也落在 [0, size)。floorMod(-1, 3) = 2。
    source_order(&sources, -1, &mut order);
    assert_eq!(order, [3, 0, 2, 1]);
    // 次序 0 有 3 个源、次序 1 有 1 个：key = ((start0 × 4096 + start1) × 4096 + 0) × 4096 + 0。
    assert_eq!(rotation_key(&sources, 0), 0);
    assert_eq!(rotation_key(&sources, 5), 2 * 4096 * 4096 * 4096);
    assert_eq!(rotation_key(&sources, 5), rotation_key(&sources, 2));
    assert_ne!(rotation_key(&sources, 5), rotation_key(&sources, 4));
}

// 轮转只影响谁先付，不影响接收方得到多少：两个发电机供一个只要 32 的负载，
// rotation 为 0 时源 0 付，为 1 时源 1 付。它们连接相同，是一个池，按访问顺序付款（西北角法则）。
#[test]
fn rotation_decides_which_pool_member_pays_first() {
    let sources = [generator(32, 32), generator(32, 32)];
    let receivers = [load(32, Some(32))];
    let even = bus(
        &sources,
        &receivers,
        &free(2, 1),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert_eq!((even.debit(0), even.debit(1)), (eu(32), EnergyAmount::ZERO));
    let odd = bus(
        &sources,
        &receivers,
        &free(2, 1),
        &[],
        LineLoss::Lossless,
        1,
    );
    assert_eq!((odd.debit(0), odd.debit(1)), (EnergyAmount::ZERO, eu(32)));
    assert_eq!(even.credit(0), odd.credit(0));
}

// Java GameTest: Round11531GameTests.tieBreakPrefersLessPhysicalLoss
//   无损模式下有效损耗都是 0，由物理损耗更小的路由承载：3 格玻璃纤维（每格 0.025）胜过锡线（每格 0.2）。
// Java: allocate 的 `effective == linkLoss && milli < linkMilli`；完全相同时保留域和条目顺序里的第一条。
#[test]
fn tie_break_prefers_less_physical_loss() {
    let sources = [generator(32, 32)];
    let receivers = [load(1000, None)];
    let (tin, glass) = ([3 * 200i64], [3 * 25i64]);
    let (tin_rows, glass_rows) = ([LossRow(&tin)], [LossRow(&glass)]);
    let domains = [
        Domain::new(&[0], &tin_rows).unwrap(),
        Domain::new(&[0], &glass_rows).unwrap(),
    ];
    let round = allocate(
        &sources,
        &domains,
        &[0],
        &receivers,
        &[],
        LineLoss::Lossless,
        0,
    )
    .unwrap();
    assert_eq!(round.deliveries().len(), 1);
    assert_eq!(round.deliveries()[0].domain, 1);
    assert_eq!(round.credit(0), eu(32));
    // 两条一样时取第一条。
    let same = [
        Domain::new(&[0], &tin_rows).unwrap(),
        Domain::new(&[0], &tin_rows).unwrap(),
    ];
    let round = allocate(
        &sources,
        &same,
        &[0],
        &receivers,
        &[],
        LineLoss::Lossless,
        0,
    )
    .unwrap();
    assert_eq!(round.deliveries()[0].domain, 0);
}
