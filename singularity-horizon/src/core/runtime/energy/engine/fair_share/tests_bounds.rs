//! 公平分配的测试（三）：规划网格的边界、输入检查、不变量。

use super::share::{from_coarse, to_coarse};
use super::tests::{assert_conserved, bus, eu, free, generator, load};
use super::*;
use crate::core::runtime::energy::engine::consts::{COARSE_BITS, MAX_WHOLE};
use crate::core::runtime::energy::engine::domain_distributor::{Domain, SharedStorage};
use crate::core::runtime::energy::engine::energy_amount::EnergyAmount;
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::engine::route_costs::{LossRow, RouteCosts};

// Java: FairShareDistributor 类注释的“Arithmetic”：预算和容量向下取整到 2^-24 EU；
//   超过 2^38 EU 的预算或容量被截断到 2^38 EU（“One round can never move more than that”）。
#[test]
fn budgets_round_down_to_the_grid_and_clamp() {
    let step = 1i64 << (EnergyAmount::FRACTION_BITS - COARSE_BITS);
    let dust = EnergyAmount::new(0, step - 1).unwrap();
    assert_eq!(to_coarse(dust), 0);
    assert_eq!(
        to_coarse(EnergyAmount::new(1, step).unwrap()),
        (1 << 24) + 1
    );
    assert_eq!(to_coarse(eu(MAX_WHOLE)), MAX_WHOLE << 24);
    assert_eq!(to_coarse(eu(i64::MAX)), MAX_WHOLE << 24);
    assert_eq!(
        from_coarse((1 << 24) + 1).unwrap(),
        EnergyAmount::new(1, step).unwrap()
    );
    assert_eq!(from_coarse(-1), Err(FairShareError::NegativePlannedEnergy));

    let huge = Source::of_class(eu(i64::MAX), i64::MAX / 1000, 0).unwrap();
    let receivers = [Receiver::of_class(eu(i64::MAX), None, 0).unwrap()];
    let round = bus(&[huge], &receivers, &free(1, 1), &[], LineLoss::Lossless, 0);
    assert_eq!(round.credit(0), eu(MAX_WHOLE));
    // 不到一步的预算一点都送不出去。
    let dusty = Source::of_class(dust, 32, 0).unwrap();
    let round = bus(
        &[dusty],
        &receivers,
        &free(1, 1),
        &[],
        LineLoss::Lossless,
        0,
    );
    assert!(round.deliveries().is_empty());
}

// Java: Source / Receiver 的紧凑构造函数和 allocate 开头的检查，各自的异常消息。
#[test]
fn invalid_inputs_are_rejected_like_java() {
    assert_eq!(
        Source::of_class(eu(1), 0, 0),
        Err(FairShareError::InvalidSource)
    );
    assert_eq!(
        Source::of_class(eu(1), 32, 2),
        Err(FairShareError::InvalidSource)
    );
    assert_eq!(
        Source::new(eu(1), 32, 0, 4, true, -1),
        Err(FairShareError::InvalidSource)
    );
    assert_eq!(
        Receiver::of_class(eu(1), None, 2),
        Err(FairShareError::InvalidReceiver)
    );
    assert_eq!(
        Receiver::with_tier(eu(1), None, 0, EnergyAmount::ZERO, 3),
        Err(FairShareError::InvalidReceiver)
    );

    let sources = [generator(32, 32)];
    let receivers = [load(32, None)];
    let row = [0i64];
    let rows = [LossRow(&row)];
    let domains = [Domain::new(&[0], &rows).unwrap()];
    let run = |domains: &[Domain<'_, LossRow<'_>>], contacts: &[i32], shared: &[SharedStorage]| {
        allocate(
            &sources,
            domains,
            contacts,
            &receivers,
            shared,
            LineLoss::Lossless,
            0,
        )
        .err()
    };
    assert_eq!(
        run(&domains, &[], &[]),
        Some(FairShareError::ReceiverVectorLengths)
    );
    assert_eq!(
        run(&domains, &[0], &[SharedStorage::new(1, 0, 0).unwrap()]),
        Some(FairShareError::InvalidSharedStorage)
    );
    let twice = [
        SharedStorage::new(0, 0, 0).unwrap(),
        SharedStorage::new(0, 0, 0).unwrap(),
    ];
    assert_eq!(
        run(&domains, &[0], &twice),
        Some(FairShareError::InvalidSharedStorage)
    );
    let bad_source = [Domain::new(&[1], &rows).unwrap()];
    assert_eq!(
        run(&bad_source, &[0], &[]),
        Some(FairShareError::InvalidDomainSource)
    );
    assert_eq!(
        FairShareError::LostEnergy.to_string(),
        "Fair-share allocation lost energy"
    );

    struct Negative;
    impl RouteCosts for Negative {
        fn loss_milli_to(&self, _: i32) -> Option<i64> {
            Some(-5)
        }
    }
    let negative = [Negative];
    let domains = [Domain::new(&[0], &negative).unwrap()];
    assert_eq!(
        allocate(
            &sources,
            &domains,
            &[0],
            &receivers,
            &[],
            LineLoss::Lossless,
            0
        )
        .err(),
        Some(FairShareError::NegativeRouteLoss)
    );
}

// Java: FairShareDistributor 类注释的“Invariants”：守恒；源不超预算；接收方不超过本轮开始时的容量
//   （加上它作为共享储能放出的量）；相同输入得到相同结果。
// 用一个固定的伪随机序列生成输入（线性同余，种子固定），两种线损模型都跑。
#[test]
fn invariants_hold_on_generated_windows() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |bound: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % bound
    };
    let mut planner = FairShareDistributor::new();
    let mut round = Round::new();
    let mut again = Round::new();
    for case in 0..200 {
        let source_count = 1 + next(6) as usize;
        let receiver_count = 1 + next(10) as usize;
        let sources: Vec<Source> = (0..source_count)
            .map(|_| {
                let class = next(2) as u8;
                let packet = 32i64 << (2 * next(4));
                let budget = EnergyAmount::from_double(next(4096) as f64 / 8.0).unwrap();
                Source::new(
                    budget,
                    packet,
                    class,
                    next(3) as u8,
                    next(4) != 0,
                    next(3) as i32 - 1,
                )
                .unwrap()
            })
            .collect();
        let receivers: Vec<Receiver> = (0..receiver_count)
            .map(|_| {
                let class = next(2) as u8;
                let room = EnergyAmount::from_double(next(8192) as f64 / 16.0).unwrap();
                let rated = (next(3) != 0).then(|| eu(next(256) as i64));
                Receiver::new(
                    room,
                    rated,
                    class,
                    eu(next(64) as i64),
                    next(3) as u8,
                    next(5) != 0,
                    next(3) as i32 - 1,
                )
                .unwrap()
            })
            .collect();
        let losses: Vec<Vec<i64>> = (0..source_count)
            .map(|_| {
                (0..receiver_count)
                    .map(|_| {
                        if next(5) == 0 {
                            -1
                        } else {
                            next(40) as i64 * 200
                        }
                    })
                    .collect()
            })
            .collect();
        let ids: Vec<u32> = (0..source_count as u32).collect();
        let rows: Vec<LossRow<'_>> = losses.iter().map(|row| LossRow(row)).collect();
        let domains = [Domain::new(&ids, &rows).unwrap()];
        let contacts: Vec<i32> = (0..receiver_count as i32).collect();
        let shared: Vec<SharedStorage> =
            if sources[0].source_class() == 1 && receivers[0].receiver_class() == 1 {
                vec![SharedStorage::new(0, 0, 40_000).unwrap()]
            } else {
                Vec::new()
            };
        for loss in [LineLoss::Lossless, LineLoss::Proportional] {
            let rotation = case as i64;
            planner
                .allocate(
                    &sources, &domains, &contacts, &receivers, &shared, loss, rotation, &mut round,
                )
                .unwrap();
            assert_conserved(&round);
            for (i, source) in sources.iter().enumerate() {
                assert!(round.debit(i) <= source.budget(), "case {case}");
            }
            for (r, receiver) in receivers.iter().enumerate() {
                let mut limit = receiver.room().units();
                if let Some(binding) = shared.first()
                    && binding.receiver() as usize == r
                {
                    limit += round.debit(binding.source() as usize).units();
                }
                assert!(round.credit(r).units() <= limit, "case {case}");
            }
            for delivery in round.deliveries() {
                let from = &sources[delivery.source as usize];
                let to = &receivers[delivery.receiver as usize];
                assert!(losses[delivery.source as usize][delivery.receiver as usize] >= 0);
                assert!(from.source_class() == 0 || to.from_storage());
                assert!(from.group() < 0 || from.group() != to.group());
                assert!(delivery.voltage <= from.packet() as f64);
                if loss == LineLoss::Lossless {
                    assert!(delivery.path_loss.is_zero());
                }
            }
            // 确定性：工作区用过之后再跑一遍，结果相同。
            planner
                .allocate(
                    &sources, &domains, &contacts, &receivers, &shared, loss, rotation, &mut again,
                )
                .unwrap();
            assert_eq!(round, again, "case {case}");
        }
    }
}
