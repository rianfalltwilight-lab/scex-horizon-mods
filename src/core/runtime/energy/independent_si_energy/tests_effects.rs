//! 过压效果在引擎里的测试。期望值来自 Java GameTest 的断言（每条写了是哪一个）；GameTest 都在
//! lossless 下跑（PORTING.md “线损默认值”）。世界是一张假的表：哪些位置是什么节点、每种导线的
//! 上限、哪里站着活物；引擎排出来的 [`Effect`] 由测试像适配层那样做到这张表上。
//!
//! 一个 tick 的顺序和 `tests.rs` 一样：START 补结算 → 机器对账并干活 → END 发布和结算 → 服务器 tick；
//! 每次引擎调用之后“放开锁”，把效果做到世界上（拿掉方块，然后是 `block_changed` 和邻居更新）。

use std::collections::BTreeMap;

use super::consts::ENDPOINT_LOSS;
use super::*;
use crate::core::runtime::energy::engine::bench::count_allocations;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::engine::energy_mode::{EnergyMode, OverloadSwitches};
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::topology::{ChunkToken, TopologyError};

const LEVEL: u8 = 0;
const EAST: u8 = 1 << 5;
/// 方块种类的编号（测试自己定的）。
const MACHINE: u32 = 0;
const TIN_INSULATED: u32 = 1;
const TIN_BARE: u32 = 2;
// Java: common/energy/BuiltinEnergyProfiles.java CONDUCTORS（锡线 200 毫 EU / 格）
const TIN_LOSS: i64 = 200;

/// 锡线的上限。
// Java: BuiltinEnergyProfiles.FUSE_LIMITS（block_tin_cable、block_tin_cable_1 都是 33，和
//       CableTier.LV 的导体击穿上限相同）；CableTier 的绝缘击穿上限 LV 是 9001（PORTING.md
//       “CableTier 的几个容易看错的地方”）；绝缘吸收值：
// Java GameTest: CableAlignmentGameTests.materialLayersSurviveReloadAndStripOneAtATime
//       `block_tin_cable` 8、`block_tin_cable_1` 32
fn tin(absorption: f64) -> ConductorLimits {
    ConductorLimits {
        fuse: Some(33),
        insulation: Some(Insulation {
            breakdown: 9001.0,
            absorption,
            shows_power: absorption < 32.0,
        }),
    }
}

#[derive(Default)]
struct World {
    nodes: BTreeMap<Position, Element>,
    /// 活物：句柄和位置。
    mobs: Vec<(u64, [f64; 3])>,
    entity_queries: u32,
    time: i64,
    next_tile: u64,
}

impl GridWorld<u8> for World {
    fn chunk(&mut self, _: u8, _: Chunk) -> Option<ChunkToken> {
        Some(ChunkToken(1))
    }
    fn block_entity_positions(&mut self, _: u8, chunk: Chunk, out: &mut Vec<Position>) {
        out.extend(self.nodes.keys().filter(|at| at.chunk() == chunk));
    }
    fn node(&mut self, _: u8, at: Position) -> Result<Option<Element>, TopologyError> {
        Ok(self.nodes.get(&at).copied())
    }
    fn ticks_blocks(&mut self, _: u8, _: Chunk) -> bool {
        true
    }
    fn game_time(&mut self, _: u8) -> i64 {
        self.time
    }
    fn conductor_limits(&mut self, _: u8, block: u32) -> ConductorLimits {
        match block {
            TIN_INSULATED => tin(32.0),
            TIN_BARE => tin(8.0),
            _ => ConductorLimits::NONE,
        }
    }
    fn living_in(&mut self, _: u8, min: [f64; 3], max: [f64; 3], out: &mut Vec<u64>) {
        self.entity_queries += 1;
        let inside = |at: &[f64; 3]| (0..3).all(|axis| (min[axis]..=max[axis]).contains(&at[axis]));
        out.extend(
            self.mobs
                .iter()
                .filter(|mob| inside(&mob.1))
                .map(|mob| mob.0),
        );
    }
}

struct Machine {
    at: Position,
    spec: PortSpec,
    balance: EnergyAmount,
    /// 方块实体还在。
    alive: bool,
}

struct Bench {
    engine: IndependentSiEnergy<u8>,
    world: World,
    machines: Vec<Machine>,
    /// 引擎排出来的每一个效果，按顺序。
    effects: Vec<Effect>,
}

fn eu(whole: i64) -> EnergyAmount {
    EnergyAmount::of(whole).unwrap()
}

/// 端口参数。`limit` 是受电端一个包的上限（它的等级的额定电压）。
fn spec(inputs: u8, outputs: u8, capacity: i64, packet: i64, limit: i64) -> PortSpec {
    PortSpec {
        capacity,
        max_receive: if inputs == 0 { 0 } else { packet },
        inputs,
        outputs,
        // Java: packetPolicy：每个源都可以发不满一包；包数默认 1。
        policy: EnergyPacketPolicy::new(packet, 1, true).unwrap(),
        storage: inputs != 0 && outputs != 0,
        dispatchable: false,
        tier: 1,
        routing: 0,
        packet_limit: limit,
        overload_free: false,
    }
}

/// 朝东的储能方块（正面输出、其余五面输入，和 `tests.rs` 的同名助手一样）。
/// 容量、包、等级：
// Java: common/blockentity/batbox/mio_icif_batbox_entity.java `40000L, LV_IO_RATE, LV_IO_RATE, CableTier.LV`、
//       mio_icif_mfe_entity.java `4000000L, HV_IO_RATE, HV_IO_RATE, CableTier.HV`、
//       mio_icif_mfsu_entity.java `40000000L, EV_IO_RATE, EV_IO_RATE, CableTier.EV`；
//       BuiltinEnergyProfiles.STORAGE_PACKETS（BatBox 32、MFE 512、MFSU 2048）；
//       包上限 `receiverLimit` = `tierReceiverLimit` = 等级的额定电压（LV 32、HV 512、EV 2048）
fn storage_facing_east(capacity: i64, packet: i64) -> PortSpec {
    spec(ALL_FACES ^ EAST, EAST, capacity, packet, packet)
}

impl Bench {
    fn new(switches: OverloadSwitches) -> Self {
        let mode = EnergyMode {
            line_loss: LineLoss::Lossless,
            switches,
            ..EnergyMode::DEFAULT
        };
        Self {
            engine: IndependentSiEnergy::new(mode).unwrap(),
            world: World::default(),
            machines: Vec::new(),
            effects: Vec::new(),
        }
    }

    fn set(&mut self, at: Position, block: Option<(u32, i64)>) {
        match block {
            Some((block, conductor_loss)) => {
                self.world.next_tile += 1;
                let element = Element {
                    block,
                    conductor_loss,
                    tile: self.world.next_tile,
                    faces: ALL_FACES,
                    conductive_endpoint: false,
                    routing: 0,
                    special: false,
                };
                self.world.nodes.insert(at, element);
            }
            None => {
                self.world.nodes.remove(&at);
            }
        }
        self.engine.block_changed(&mut self.world, LEVEL, at);
        self.engine.neighbours(&mut self.world, LEVEL, at, None);
    }

    fn machine(&mut self, at: Position, spec: PortSpec, balance: i64) -> usize {
        self.set(at, Some((MACHINE, ENDPOINT_LOSS)));
        self.machines.push(Machine {
            at,
            spec,
            balance: eu(balance),
            alive: true,
        });
        self.machines.len() - 1
    }

    fn cable(&mut self, at: Position, block: u32) {
        self.set(at, Some((block, TIN_LOSS)));
    }

    /// 适配层放开锁之后做的事：把效果做到世界上。
    fn flush(&mut self) {
        let mut effects = Vec::new();
        if let Some(grid) = self.engine.grid_mut(LEVEL) {
            grid.drain_effects(|effect| effects.push(effect));
        }
        for &effect in &effects {
            match effect {
                Effect::Melt { at, block } => {
                    assert_eq!(self.world.nodes[&at].block, block);
                    self.set(at, None);
                }
                Effect::Explode {
                    at, block, tile, ..
                } => {
                    let node = self.world.nodes[&at];
                    assert_eq!((node.block, node.tile), (block, tile));
                    self.set(at, None);
                    for machine in &mut self.machines {
                        machine.alive &= machine.at != at;
                    }
                }
                Effect::Strip { .. } | Effect::Shock { .. } => {}
            }
        }
        self.effects.extend(effects);
    }

    fn tick(&mut self, work: impl FnOnce(&mut [Machine])) {
        self.engine.before_level(&mut self.world, LEVEL);
        self.flush();
        for machine in self.machines.iter_mut().filter(|machine| machine.alive) {
            let delta = self.engine.take_delta(LEVEL, machine.at);
            let credited = machine.balance.try_add(delta.credit).unwrap();
            machine.balance = credited.try_sub(delta.debit).unwrap();
        }
        work(&mut self.machines);
        for machine in self.machines.iter().filter(|machine| machine.alive) {
            self.engine
                .publish(LEVEL, machine.at, machine.spec, machine.balance);
        }
        self.engine.after_level(&mut self.world, LEVEL);
        self.flush();
        self.engine.server_tick(&mut self.world);
        self.world.time += 1;
    }

    fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.tick(|_| {});
        }
    }

    fn counters(&self) -> EffectCounters {
        self.engine.grid(LEVEL).unwrap().effect_counters()
    }
}

// Java GameTest: EnergyEngineRegressionGameTests.cableEffectsUseActualPacketAndPreserveRealFuseProtection
//   (0,1,1) 朝东的 MFE → (1,1,1) `block_tin_cable_1` → (2,1,1) 朝东的 BatBox。
//   前半：MFE 存 1 EU，16 tick 后线还在、BatBox 还在（"One-EU actual packet melted a tin cable or
//   exploded a BatBox"），源 0、汇 1。
//   后半：MFE 设成 100000，BatBox 设成容量 − 1；再过 12 tick：线没了（"A 512-EU packet into a nearly
//   full BatBox no longer melts a tin cable"）、BatBox 还在（"Cable fuse failed to suppress receiver
//   explosion"）、源 == 100000 − 1、汇 == 容量（"The melting delivery was duplicated or lost"）。
#[test]
fn the_actual_packet_decides_and_a_melting_cable_spares_the_receiver() {
    let mut bench = Bench::new(OverloadSwitches::DEFAULT);
    let wire = Position::new(1, 1, 1);
    let source = bench.machine(
        Position::new(0, 1, 1),
        storage_facing_east(4_000_000, 512),
        1,
    );
    bench.cable(wire, TIN_INSULATED);
    let sink = bench.machine(Position::new(2, 1, 1), storage_facing_east(40_000, 32), 0);
    bench.run(16);
    assert!(bench.effects.is_empty(), "{:?}", bench.effects);
    assert!(bench.world.nodes.contains_key(&wire) && bench.machines[sink].alive);
    assert_eq!(bench.machines[source].balance, eu(0));
    assert_eq!(bench.machines[sink].balance, eu(1));

    bench.machines[source].balance = eu(100_000);
    bench.machines[sink].balance = eu(40_000 - 1);
    bench.run(12);
    assert_eq!(
        bench.effects,
        [Effect::Melt {
            at: wire,
            block: TIN_INSULATED
        }]
    );
    assert!(!bench.world.nodes.contains_key(&wire));
    assert!(bench.machines[sink].alive);
    assert_eq!(bench.machines[source].balance, eu(100_000 - 1));
    assert_eq!(bench.machines[sink].balance, eu(40_000));
    let counters = bench.counters();
    assert_eq!((counters.fused_wires, counters.destroyed_receivers), (1, 0));
    assert_eq!(bench.engine.grid(LEVEL).unwrap().conductors(), 0);
}

// Java GameTest: FairGridGameTests.overvoltageStillDestroysLowTier
//   (1,1,2) 朝东的 MFSU（存 100000）紧贴着 (2,1,2) 朝东的 MFE；20 tick 后 MFE 的方块实体不在了
//   （"A 2048 EU packet no longer destroys an MFE"）。
// 爆炸的那一笔输送是提交了的（Java 类注释：“Overvoltage effects run only after a successful commit”），
//   所以源付出的和汇在炸掉之前收到的一样多（直连没有线损）；GameTest 没有断言具体的数，这里只断言
//   账是平的、而且只发生了这一次输送。包的电压按源发的包算（2048），不是按汇实际收下的量。
#[test]
fn a_full_packet_destroys_a_receiver_of_a_lower_tier() {
    let mut bench = Bench::new(OverloadSwitches::DEFAULT);
    let at = Position::new(2, 1, 2);
    let source = bench.machine(
        Position::new(1, 1, 2),
        storage_facing_east(40_000_000, 2048),
        100_000,
    );
    let sink = bench.machine(at, storage_facing_east(4_000_000, 512), 0);
    bench.run(20);
    let metrics = bench.engine.metrics();
    assert_eq!((metrics.commits, metrics.debited), (1, metrics.credited));
    let paid = eu(100_000).try_sub(bench.machines[source].balance).unwrap();
    assert_eq!(paid, metrics.debited);
    assert!(!bench.machines[sink].alive);
    assert!(!bench.world.nodes.contains_key(&at));
    assert!(matches!(
        bench.effects[..],
        [Effect::Explode { at: exploded, block: MACHINE, voltage, .. }] if exploded == at && voltage == 2048.0
    ));
    assert_eq!(bench.counters().destroyed_receivers, 1);
    // 炸掉的端点从电网里拿掉了，它的端口状态也丢了。
    assert_eq!(bench.engine.metrics().endpoints, 1);
    assert!(bench.engine.take_delta(LEVEL, at).is_zero());
}

// Java GameTest: CableAlignmentGameTests.adjacentBareWiresShockOnceAndIdleWiresStop（`shock(h, false)`）
//   (1,3,2) 源 → (2,3,2)、(3,3,2) 两格裸锡线 → (4,3,2) 汇；一头牛站在第一格线上，另一头在 (8,3,2)。
//   第 40 tick `source.generate(32)` 一次；第 45 tick 牛正好少 1 点血（"Two bare segments should cause
//   one point"），远处的牛不受伤；之后线上没有电流，第 70 tick 牛没有再受伤（"Idle powered animation
//   replayed shock"）。
//   32 EU 的包超过裸锡线吸收值（8）24 EU；同一条路径上两格线取最大值 24，ceil(24 / 64) = 1 点
//   （Java: ShockAccumulator）。
#[test]
fn two_bare_segments_shock_once_and_idle_wires_stop() {
    let mut bench = Bench::new(OverloadSwitches::DEFAULT);
    let source = bench.machine(
        Position::new(1, 3, 2),
        spec(0, ALL_FACES, 100_000, 32, 0),
        0,
    );
    bench.cable(Position::new(2, 3, 2), TIN_BARE);
    bench.cable(Position::new(3, 3, 2), TIN_BARE);
    let sink = bench.machine(
        Position::new(4, 3, 2),
        spec(ALL_FACES, 0, 10_000, 32, 32),
        0,
    );
    let (cow, distant) = (7u64, 9u64);
    bench.world.mobs.push((cow, [2.5, 3.0, 2.5]));
    bench.world.mobs.push((distant, [8.5, 3.0, 2.5]));
    for now in 1..=70 {
        bench.tick(|machines| {
            if now == 40 {
                machines[source].balance = eu(32);
            }
        });
        if now == 39 {
            assert!(bench.effects.is_empty());
        }
    }
    assert_eq!(
        bench.effects,
        [Effect::Shock {
            entity: cow,
            damage: 1
        }]
    );
    assert_eq!(bench.machines[sink].balance, eu(32));
    // 线没有熔（32 不超过 33），也没有剥皮。
    assert_eq!(bench.engine.grid(LEVEL).unwrap().conductors(), 2);
}

// Java GameTest: Round1111GameTests.creativeGeneratorFeedsWithoutOverload
//   创造发电机 100000 EU/t → 一格 `block_tin_cable`（保险 33 EU）→ LV 的电炉；60 tick 后线还在
//   （"the tin cable melted"）、机器还在（"the machine exploded"）、机器里有电（"no energy arrived"）。
// Java: IndependentSiEnergy.settlePlan：`IOverloadFreeEnergySource.ignoresOverload()` 的源，包按 0 伏算。
//   发电机的包大小和电炉的容量是这里自己选的；对照：同样的包从普通的源发出来，线会熔。
#[test]
fn an_overload_free_source_melts_and_explodes_nothing() {
    let run = |overload_free: bool| {
        let mut bench = Bench::new(OverloadSwitches::DEFAULT);
        let generator = PortSpec {
            overload_free,
            ..spec(0, ALL_FACES, 1_000_000, 100_000, 0)
        };
        let source = bench.machine(Position::new(1, 1, 2), generator, 0);
        bench.cable(Position::new(2, 1, 2), TIN_BARE);
        let sink = bench.machine(Position::new(3, 1, 2), spec(ALL_FACES, 0, 416, 32, 32), 0);
        bench.world.mobs.push((7, [2.5, 1.0, 2.5]));
        for _ in 0..60 {
            bench.tick(|machines| machines[source].balance = eu(100_000));
        }
        (bench.effects.clone(), bench.machines[sink].balance)
    };
    let (effects, stored) = run(true);
    assert!(effects.is_empty(), "{effects:?}");
    assert!(stored > eu(0));
    let (effects, _) = run(false);
    assert!(effects.contains(&Effect::Melt {
        at: Position::new(2, 1, 2),
        block: TIN_BARE
    }));
}

// Java: IndependentEnergyMode.switches：`enableEnetCableMeltdown`、`enableEnetExplosions`、
//   `enableEnetShockDamage` 各管一种效果，总开关 `enableVoltageOverload` 关掉时三个都关。
//   settlePlan 的注释：“A delivery above it does not explode the sink. This test does not depend on
//   enetCableMeltdown()”——熔线关掉时，线不熔，但线后面的受电端仍然不炸。
#[test]
fn each_switch_gates_its_own_effect() {
    let line = |switches: OverloadSwitches| {
        let mut bench = Bench::new(switches);
        bench.machine(
            Position::new(0, 1, 1),
            storage_facing_east(4_000_000, 512),
            100_000,
        );
        bench.cable(Position::new(1, 1, 1), TIN_BARE);
        bench.machine(Position::new(2, 1, 1), storage_facing_east(40_000, 32), 0);
        bench.world.mobs.push((7, [1.5, 1.0, 1.5]));
        bench.run(8);
        bench.effects
    };
    let on = OverloadSwitches::DEFAULT;
    // 熔线关掉：线不熔、受电端不炸（线仍然“挡住”），站在旁边的牛照样被电：512 − 8 = 504 EU，
    // ceil(504 / 64) = 8 点，每个 tick 一次。
    let effects = line(OverloadSwitches {
        meltdown: false,
        ..on
    });
    assert!(!effects.is_empty());
    let shock = Effect::Shock {
        entity: 7,
        damage: 8,
    };
    assert!(effects.iter().all(|effect| *effect == shock), "{effects:?}");
    // 电击关掉：只剩熔线。
    let effects = line(OverloadSwitches { shock: false, ..on });
    assert_eq!(
        effects,
        [Effect::Melt {
            at: Position::new(1, 1, 1),
            block: TIN_BARE
        }]
    );
    // 总开关关掉：什么都没有。
    let off = OverloadSwitches::resolve(Some(false), true, true, true, true);
    assert!(line(off).is_empty());

    // 爆炸关掉：直接贴着的低一级储能不炸。
    let direct = |switches: OverloadSwitches| {
        let mut bench = Bench::new(switches);
        bench.machine(
            Position::new(1, 1, 2),
            storage_facing_east(40_000_000, 2048),
            100_000,
        );
        bench.machine(
            Position::new(2, 1, 2),
            storage_facing_east(4_000_000, 512),
            0,
        );
        bench.run(8);
        bench.effects.len()
    };
    assert_eq!(
        direct(OverloadSwitches {
            explosions: false,
            ..on
        }),
        0
    );
    assert_eq!(direct(on), 1);
}

// 性能（AGENTS.md 的目标，期望值 0 是本移植自己的要求）：包不超过整个岛最低的上限时，一笔输送不沿
//   路径走、不问世界旁边有谁；拓扑不变时一个 tick 不分配。
// Java: IndependentSiEnergy.settlePlan 0.1.11.283 的注释（“a delivery at or below the lowest limits of its
//   whole island … needs no profile and no visit”）和 `livingNear` 的注释（“a bare-cable grid with nobody
//   near it costs one walk over the entities of the level per settlement”）。
#[test]
fn quiet_deliveries_visit_nothing_and_do_not_allocate() {
    let line = |block: u32| {
        let mut bench = Bench::new(OverloadSwitches::DEFAULT);
        let source = bench.machine(
            Position::new(1, 3, 2),
            spec(0, ALL_FACES, 100_000, 32, 0),
            0,
        );
        for x in 2..=9 {
            bench.cable(Position::new(x, 3, 2), block);
        }
        let sink = bench.machine(
            Position::new(10, 3, 2),
            spec(ALL_FACES, 0, 10_000, 32, 32),
            0,
        );
        let step = move |bench: &mut Bench| {
            bench.tick(|machines| {
                machines[sink].balance = eu(0);
                machines[source].balance = eu(32);
            });
        };
        for _ in 0..10 {
            step(&mut bench);
        }
        let (before, queries) = (bench.counters(), bench.world.entity_queries);
        let commits = bench.engine.metrics().commits;
        let allocations = count_allocations(|| {
            for _ in 0..20 {
                step(&mut bench);
            }
        });
        assert_eq!(bench.engine.metrics().commits - commits, 20);
        assert_eq!(allocations, 0);
        let after = bench.counters();
        assert_eq!(after.path_visits, 0);
        assert_eq!(after.quiet_deliveries - before.quiet_deliveries, 20);
        assert!(bench.effects.is_empty());
        bench.world.entity_queries - queries
    };
    // 绝缘线：32 不超过吸收值 32，不问世界。
    assert_eq!(line(TIN_INSULATED), 0);
    // 裸线、旁边没有活物：每次结算问一次整个岛的范围。
    assert_eq!(line(TIN_BARE), 20);
}
