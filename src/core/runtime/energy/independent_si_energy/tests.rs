//! 引擎本体的测试：一张假的世界表（哪些位置是什么节点），机器是测试里的几个余额。
//! 期望值来自 Java GameTest 的断言或 IndependentSiEnergy.java 的类注释，每条测试写了是哪一个。
//!
//! 一个 tick 的顺序和 `frame.rs` 开头写的一样：START 补结算 → 机器对账并干活 → END 发布和结算 →
//! 服务器 tick。Java GameTest 的 `onEachTick` 回调在维度 tick 之后跑，它读到的余额是这个 tick 的 END
//! 结算之后的；这里机器在下一个 tick 对账时读到同一个数（中间只隔着 START 补结算）。

use std::collections::BTreeMap;

use super::consts::ENDPOINT_LOSS;
use super::*;
use crate::core::runtime::energy::engine::bench::count_allocations;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::engine::energy_mode::EnergyMode;
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::topology::{ChunkToken, TopologyError};

const LEVEL: u8 = 0;
/// 东面的面掩码（`Direction.EAST.ordinal() == 5`）。
const EAST: u8 = 1 << 5;
/// 锡线每格的损耗（毫 EU）。
// Java GameTest: Round11532GameTests.errorRebuildsBackOff `Map.of(tin_cable, 200L)`
const TIN_LOSS: i64 = 200;
/// 玻璃纤维线每格的损耗（毫 EU）。
// Java GameTest: EnergyRecoveryGameTests.queueRecovery `Map.of(glass_cable, 25L)`
const GLASS_LOSS: i64 = 25;

#[derive(Default)]
struct World {
    nodes: BTreeMap<Position, Element>,
    /// 不 tick 方块的区块。
    idle_chunks: Vec<Chunk>,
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

    fn ticks_blocks(&mut self, _: u8, chunk: Chunk) -> bool {
        !self.idle_chunks.contains(&chunk)
    }

    fn game_time(&mut self, _: u8) -> i64 {
        self.time
    }
}

/// 一台机器自己的储能（Java 的方块实体）。
struct Machine {
    at: Position,
    spec: PortSpec,
    balance: EnergyAmount,
}

impl Machine {
    /// Java: `generate(amount)`
    fn generate(&mut self, whole: i64) {
        self.balance = self.balance.try_add(eu(whole)).unwrap();
    }
}

struct Bench {
    engine: IndependentSiEnergy<u8>,
    world: World,
    machines: Vec<Machine>,
}

fn eu(whole: i64) -> EnergyAmount {
    EnergyAmount::of(whole).unwrap()
}

fn policy(packet: i64) -> EnergyPacketPolicy {
    // Java: packetPolicy：每个源都可以发不满一包；包数默认 1。
    EnergyPacketPolicy::new(packet, 1, true).unwrap()
}

/// 发电机：六面输出、不收电。Java: `ports()` 的 `if (generator) { inputs = 0; outputs = 63; }`
fn generator(packet: i64) -> PortSpec {
    PortSpec {
        capacity: 100_000,
        max_receive: 0,
        inputs: 0,
        outputs: ALL_FACES,
        policy: policy(packet),
        storage: false,
        dispatchable: false,
        tier: 1,
        routing: 0,
        packet_limit: 0,
        overload_free: false,
    }
}

/// 用电机器：六面输入。Java: `ports()` 的默认角色 `inputs = 63, outputs = 0`
fn load(capacity: i64, max_receive: i64) -> PortSpec {
    PortSpec {
        capacity,
        max_receive,
        inputs: ALL_FACES,
        outputs: 0,
        policy: policy(32),
        storage: false,
        dispatchable: false,
        tier: 1,
        routing: 0,
        packet_limit: 0,
        overload_free: false,
    }
}

/// 朝东的储能方块：正面输出、其余五面输入。
/// Java: `ports()` 对储能方块逐面问 `canProvidePowerFromSide` / `canConsumePowerFromSide`。
/// 具体哪些面没有读 `AbstractEnergyStorageBlockEntity` 确认：正面输出、背面输入是下面那个 GameTest 的
/// 摆法决定的，另外四个面是假设（这里的测试用不到它们）。
fn storage_facing_east(capacity: i64, packet: i64) -> PortSpec {
    PortSpec {
        capacity,
        max_receive: packet,
        inputs: ALL_FACES ^ EAST,
        outputs: EAST,
        policy: policy(packet),
        storage: true,
        dispatchable: false,
        tier: 1,
        routing: 0,
        packet_limit: 0,
        overload_free: false,
    }
}

impl Bench {
    fn new(line_loss: LineLoss) -> Self {
        let mode = EnergyMode {
            line_loss,
            ..EnergyMode::DEFAULT
        };
        Self {
            engine: IndependentSiEnergy::new(mode).unwrap(),
            world: World::default(),
            machines: Vec::new(),
        }
    }

    /// 放一个方块：世界里先有它，然后是 `block_changed` 和邻居更新（和游戏里放方块一样）。
    fn set(&mut self, at: Position, node: Option<Element>) {
        match node {
            Some(node) => self.world.nodes.insert(at, node),
            None => self.world.nodes.remove(&at),
        };
        self.engine.block_changed(&mut self.world, LEVEL, at);
        self.engine.neighbours(&mut self.world, LEVEL, at, None);
    }

    fn element(&mut self, conductor_loss: i64) -> Element {
        self.world.next_tile += 1;
        Element {
            block: u32::from(conductor_loss >= 0),
            conductor_loss,
            tile: self.world.next_tile,
            faces: ALL_FACES,
            conductive_endpoint: false,
            routing: 0,
            special: false,
        }
    }

    fn place_machine(&mut self, at: Position, spec: PortSpec, balance: i64) -> usize {
        let element = self.element(ENDPOINT_LOSS);
        self.set(at, Some(element));
        let balance = eu(balance);
        self.machines.push(Machine { at, spec, balance });
        self.machines.len() - 1
    }

    fn place_cable(&mut self, at: Position, loss: i64) {
        let element = self.element(loss);
        self.set(at, Some(element));
    }

    /// 一个 tick。`work` 是机器在自己的 tick 里干的活：对完账之后、报状态之前。
    fn tick(&mut self, work: impl FnOnce(&mut [Machine])) {
        self.engine.before_level(&mut self.world, LEVEL);
        for machine in &mut self.machines {
            let delta = self.engine.take_delta(LEVEL, machine.at);
            let credited = machine.balance.try_add(delta.credit).unwrap();
            machine.balance = credited.try_sub(delta.debit).unwrap();
        }
        work(&mut self.machines);
        for machine in &self.machines {
            self.engine
                .publish(LEVEL, machine.at, machine.spec, machine.balance);
        }
        self.engine.after_level(&mut self.world, LEVEL);
        self.engine.server_tick(&mut self.world);
        self.world.time += 1;
    }
}

// Java GameTest: EnergyRecoveryGameTests.independentCircuitKeepsRunningDuringRepeatedEdits
//   源和汇贴在一起，每 tick `sink.setStored(0); source.generate(32)`；第 30–99 tick 每 3 tick 在远处
//   (9,2,9) 放 / 拆一根玻璃纤维线；断言第 26–110 tick 每个 tick `sink.stored() == 32`
//   （"Unrelated edit paused or duplicated healthy output"）。
#[test]
fn an_independent_circuit_keeps_running_during_repeated_edits() {
    let mut bench = Bench::new(LineLoss::Lossless);
    let source = bench.place_machine(Position::new(1, 2, 1), generator(32), 0);
    let sink = bench.place_machine(Position::new(2, 2, 1), load(10_000, 32), 0);
    let edit = Position::new(9, 2, 9);
    for now in 1..=110 {
        bench.tick(|machines| {
            if now > 25 {
                assert_eq!(machines[sink].balance, eu(32), "tick {now}");
            }
            machines[sink].balance = eu(0);
            machines[source].generate(32);
        });
        if (30..100).contains(&now) && now % 3 == 0 {
            if now % 2 == 0 {
                bench.place_cable(edit, GLASS_LOSS);
            } else {
                bench.set(edit, None);
            }
        }
    }
    let metrics = bench.engine.metrics();
    assert_eq!(metrics.endpoints, 2);
    assert_eq!(metrics.rejected, 0);
    assert_eq!(metrics.debited, metrics.credited);
}

// Java: 类注释 “Frame: topology edits observed during tick `ticks` are published in frame `ticks + 1`”、
//   `afterLevel`（有改动的那次 END 暂停改动附近的端点，记进 catchUpEndpoints）、`beforeLevel`
//   （0.1.11.0 C-1：下一次 START 把它们错过的那次输送补上）。按这三条手算：第 0 个 tick 之前放下的
//   源和汇，第 0 个 tick 的 END 被观察到，第 1 个 tick 的 END 发布（两个都暂停），第 2 个 tick 的 START
//   补结算，所以汇在第 2 个 tick 对账时第一次看到 32 EU，之后每个 tick 的 END 正常结算。
//   提交次数：第 2 个 tick 的 START 一次，第 2、3、4 个 tick 的 END 各一次（最后一次还没对账），共 4 次。
#[test]
fn new_endpoints_publish_one_frame_later_and_catch_up_at_the_next_start() {
    let mut bench = Bench::new(LineLoss::Lossless);
    let source = bench.place_machine(Position::new(1, 2, 1), generator(32), 0);
    let sink = bench.place_machine(Position::new(2, 2, 1), load(10_000, 32), 0);
    let mut seen = Vec::new();
    for _ in 0..5 {
        bench.tick(|machines| {
            seen.push(machines[sink].balance.whole());
            machines[sink].balance = eu(0);
            machines[source].generate(32);
        });
    }
    assert_eq!(seen, [0, 0, 32, 32, 32]);
    assert_eq!(bench.engine.metrics().commits, 4);
}

// Java GameTest: EnergyEngineRegressionGameTests.cableEffectsUseActualPacketAndPreserveRealFuseProtection
//   的前半：朝东的 MFE（存着 1 EU）→ 一格锡线 → 朝东的 BatBox；16 tick 后断言
//   `source.getAmount() == 0 && sink.getAmount() == 1`（"One-EU packet/loss mismatch"）。
//   GameTest 在 lossless 下跑（PORTING.md “线损默认值”）。MFE 的包是 512 EU（同一个测试的后半：
//   "A 512-EU packet … melts a tin cable"）；两个方块的容量不影响断言。
#[test]
fn a_one_eu_packet_crosses_a_tin_cable_whole() {
    let mut bench = Bench::new(LineLoss::Lossless);
    let source = bench.place_machine(
        Position::new(0, 1, 1),
        storage_facing_east(4_000_000, 512),
        1,
    );
    bench.place_cable(Position::new(1, 1, 1), TIN_LOSS);
    let sink = bench.place_machine(Position::new(2, 1, 1), storage_facing_east(40_000, 32), 0);
    for _ in 0..16 {
        bench.tick(|_| {});
    }
    assert_eq!(bench.machines[source].balance, eu(0));
    assert_eq!(bench.machines[sink].balance, eu(1));
    assert_eq!(bench.engine.grid(LEVEL).unwrap().conductors(), 1);
}

// Java GameTest: EnergyRecoveryGameTests.stress：每个 tick 断言
//   `debit == credit + engine.metrics().dissipated() - beforeLoss`（"Large network lost energy"）。
//   这里用比例线损（发行版默认）：源 → 10 格锡线 → 汇，账要平，而且路上确实有损耗。
#[test]
fn a_lossy_line_conserves_energy() {
    let mut bench = Bench::new(LineLoss::Proportional);
    let source = bench.place_machine(Position::new(0, 5, 0), generator(32), 0);
    for x in 1..=10 {
        bench.place_cable(Position::new(x, 5, 0), TIN_LOSS);
    }
    bench.place_machine(Position::new(11, 5, 0), load(1_000_000, 32), 0);
    // 源每个 tick 补满到 32 EU；`produced` 是它补进去的总量，也就是它对过账的支出。
    let mut produced = EnergyAmount::ZERO;
    for _ in 0..40 {
        bench.tick(|machines| {
            let refill = eu(32).try_sub(machines[source].balance).unwrap();
            produced = produced.try_add(refill).unwrap();
            machines[source].balance = eu(32);
        });
    }
    let metrics = bench.engine.metrics();
    assert!(metrics.commits > 30, "{metrics:?}");
    assert_eq!(
        metrics.debited,
        metrics.credited.try_add(metrics.dissipated).unwrap()
    );
    assert!(!metrics.dissipated.is_zero());
    assert!(metrics.credited < metrics.debited);
    // 机器看到的（对过账的）和引擎记的是同一笔账：源补进去的总量 = 它对过账的支出 + 手里还有的 32 EU；
    // 引擎记的支出 = 对过账的支出 + 最后一次 END 还没对账的那一笔。
    let pending = bench.engine.take_delta(LEVEL, bench.machines[source].at);
    assert_eq!(
        produced.try_add(pending.debit).unwrap(),
        metrics.debited.try_add(eu(32)).unwrap()
    );
}

// Java: `ports()` 的注释 “An endpoint is skipped when its chunk is not loaded, does not tick blocks or
//   is not ready”。源和汇所在的区块不 tick 方块时不结算；恢复之后接着送。
#[test]
fn endpoints_in_a_chunk_that_does_not_tick_are_skipped() {
    let mut bench = Bench::new(LineLoss::Lossless);
    let source = bench.place_machine(Position::new(1, 2, 1), generator(32), 0);
    let sink = bench.place_machine(Position::new(2, 2, 1), load(10_000, 32), 0);
    let run = |bench: &mut Bench, ticks: usize| {
        for _ in 0..ticks {
            bench.tick(|machines| machines[source].balance = eu(32));
        }
    };
    run(&mut bench, 6);
    assert!(bench.machines[sink].balance > eu(0));
    bench.world.idle_chunks.push((0, 0));
    run(&mut bench, 1);
    // 这个 tick 对账时还有上一次 END 的进账；之后 5 个 tick 什么都不动。
    let paused = bench.machines[sink].balance;
    run(&mut bench, 5);
    assert_eq!(bench.machines[sink].balance, paused);
    bench.world.idle_chunks.clear();
    // 恢复后的 3 个 tick 里有 3 次 END，对过账的是前 2 次。
    run(&mut bench, 3);
    let resumed = paused.try_add(eu(2 * 32)).unwrap();
    assert_eq!(bench.machines[sink].balance, resumed);
}

// AGENTS.md 的目标“每 tick 不分配内存”。Java 没有对应的断言，期望值 0 是本移植自己的要求，不是 Java
//   给的数。场景：比例线损（发行版默认）；两个源经一条带支线的锡线给三个汇送电（导线域，两个源各付
//   各的路由），另有一对直接贴着的源和汇（直连域）。热身之后连续 20 个 tick 的分配次数是 0，而且这 20
//   个 tick 每个都有提交（确实在送电）；拓扑变了之后允许分配，稳定下来又回到 0。
#[test]
fn a_steady_tick_does_not_allocate() {
    let mut bench = Bench::new(LineLoss::Proportional);
    let first = bench.place_machine(Position::new(0, 5, 0), generator(32), 0);
    for x in 1..=12 {
        bench.place_cable(Position::new(x, 5, 0), TIN_LOSS);
    }
    for z in 1..=4 {
        bench.place_cable(Position::new(6, 5, z), TIN_LOSS);
    }
    let second = bench.place_machine(Position::new(6, 5, 5), generator(32), 0);
    let sinks = [
        bench.place_machine(Position::new(13, 5, 0), load(10_000, 32), 0),
        bench.place_machine(Position::new(3, 6, 0), load(10_000, 32), 0),
        bench.place_machine(Position::new(9, 4, 0), load(10_000, 32), 0),
        // 直连的那一对里的汇。
        bench.place_machine(Position::new(41, 5, 40), load(10_000, 32), 0),
    ];
    let direct = bench.place_machine(Position::new(40, 5, 40), generator(32), 0);
    let step = |bench: &mut Bench| {
        bench.tick(|machines| {
            for sink in sinks {
                machines[sink].balance = eu(0);
            }
            for source in [first, second, direct] {
                machines[source].balance = eu(32);
            }
        });
    };
    for _ in 0..10 {
        step(&mut bench);
    }
    let before = bench.engine.metrics().commits;
    let allocations = count_allocations(|| {
        for _ in 0..20 {
            step(&mut bench);
        }
    });
    let commits = bench.engine.metrics().commits - before;
    assert!(commits >= 20, "only {commits} commits in 20 ticks");
    assert_eq!(allocations, 0);

    bench.place_cable(Position::new(13, 5, 1), TIN_LOSS);
    for _ in 0..4 {
        step(&mut bench);
    }
    let settled = count_allocations(|| {
        for _ in 0..10 {
            step(&mut bench);
        }
    });
    assert_eq!(settled, 0);
}

// 本移植自己的规则（Java 没有对应物：Java 的引擎直接改方块实体的储能）：结算只改引擎的账，机器在
//   自己的 tick 里对账；`drain_deltas` 把没对账的进出交出来一次；`forget_port` 交出最后的进出并退掉 cell。
#[test]
fn deltas_are_handed_over_once() {
    let mut grid = WorldGrid::new().unwrap();
    let at = Position::new(4, 4, 4);
    assert!(grid.take_delta(at).is_zero());
    grid.publish(at, load(100, 32), eu(10));
    assert!(grid.take_delta(at).is_zero());
    // 电网给它记了 5 EU（这里直接改 cell，等于一次结算的结果）。
    let cell = grid.ports[&at].cell;
    grid.cells.replace(cell, eu(15)).unwrap();
    assert_eq!(grid.take_delta(at).credit, eu(5));
    let mut drained = Vec::new();
    grid.drain_deltas(Some((0, 0)), |at, delta| drained.push((at, delta)));
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].1.credit, eu(5));
    assert!(grid.take_delta(at).is_zero());
    grid.drain_deltas(None, |_, _| panic!("already handed over"));

    grid.cells.replace(cell, eu(12)).unwrap();
    assert_eq!(grid.forget_port(at).debit, eu(3));
    assert!(grid.forget_port(at).is_zero());
    assert_eq!(grid.cells.len(), 0);
}
