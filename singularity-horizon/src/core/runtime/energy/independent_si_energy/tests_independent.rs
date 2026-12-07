//! 引擎里变压器和特殊导线的测试：整条线路在一张假的世界表上跑，期望值来自 Java GameTest 的断言
//! （每条测试写了是哪一个）。GameTest 都在 lossless 下跑（PORTING.md “线损默认值”）。
//!
//! 一个 tick 的顺序：START（刷新特殊导线、补结算）→ 世界时间加一 → 方块实体 tick（对账、干活、
//! 报状态）→ END（轮询检测线、发布、结算、评估保护线）→ 服务器 tick。Java 的世界时间在
//! `LevelTickEvent.Pre` 之后、方块实体 tick 之前前进（原版 `ServerLevel.tick`）。
//! GameTest 的 `onEachTick` 在第 n 个 tick 的 END 之后读数；这里机器在第 n + 1 个 tick 对账时读到
//! 同一个数，所以下面按“第 n 个 tick 之后”记数的数组下标和 GameTest 的 `now` 对得上。

use std::collections::{BTreeMap, BTreeSet};

use super::consts::ENDPOINT_LOSS;
use super::*;
use crate::core::platform::energy::independent::consts::SPECIAL_CABLE_LOSS_MILLI;
use crate::core::platform::energy::independent::{
    Alarm, CableKind, IndependentSpecialCable, IndependentTransformer,
};
use crate::core::runtime::energy::engine::bench::count_allocations;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::engine::energy_mode::EnergyMode;
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::engine::protection_relay::{Cause, Kind, State};
use crate::core::runtime::energy::topology::{ChunkToken, TopologyError};

const LEVEL: u8 = 0;
/// `Direction` 的序号：下、上、北、南、西、东。
const DOWN: u8 = 0;
const NORTH: u8 = 2;
const SOUTH: u8 = 3;
const WEST: u8 = 4;
const EAST: u8 = 5;
// Java: common/energy/BuiltinEnergyProfiles.java CONDUCTORS（锡线 200、玻璃纤维线 25 毫 EU / 格）
const TIN_LOSS: i64 = 200;
const GLASS_LOSS: i64 = 25;
// Java: common/energy/BuiltinIndependentSubstitutions.java（HV/EV 变压器的低压侧 512）
const HV: i64 = 512;

#[derive(Default)]
struct World {
    nodes: BTreeMap<Position, Element>,
    cables: BTreeMap<Position, IndependentSpecialCable>,
    /// 有红石信号的位置。
    powered: BTreeSet<Position>,
    /// 特殊导线旁边普通线缆最低的包上限。
    limits: BTreeMap<Position, i64>,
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
    fn special(&mut self, _: u8, at: Position) -> Option<&mut IndependentSpecialCable> {
        self.cables.get_mut(&at)
    }
    fn neighbor_signal(&mut self, _: u8, at: Position) -> bool {
        self.powered.contains(&at)
    }
    fn line_limit(&mut self, _: u8, at: Position) -> i64 {
        self.limits.get(&at).copied().unwrap_or(i64::MAX)
    }
    fn conductor_limits(&mut self, _: u8, block: u32) -> ConductorLimits {
        // 特殊导线（`element` 给它们的编号是 2）是 IV 等级的线缆方块：导体击穿上限 8193，方块实体
        // 不是 `IEnergyConductor`（没有绝缘那一面）。别的导线在这些测试里不设上限。
        // Java: mio_icif_block_wire_breaker `super(properties, CableTier.IV, 1, …)`、tierFuseLimit
        match block {
            2 => ConductorLimits {
                fuse: Some(8193),
                insulation: None,
            },
            _ => ConductorLimits::NONE,
        }
    }
}

enum Role {
    Plain(PortSpec),
    /// 变压器和它的朝向。它的端口参数每个 tick 从状态算出来。
    Transformer(IndependentTransformer, u8),
}

struct Machine {
    at: Position,
    role: Role,
    balance: EnergyAmount,
}

struct Bench {
    engine: IndependentSiEnergy<u8>,
    world: World,
    machines: Vec<Machine>,
}

fn eu(whole: i64) -> EnergyAmount {
    EnergyAmount::of(whole).unwrap()
}

fn spec(inputs: u8, outputs: u8, packet: i64, max_receive: i64, storage: bool) -> PortSpec {
    PortSpec {
        capacity: 100_000_000,
        max_receive,
        inputs,
        outputs,
        // Java: packetPolicy：每个源都可以发不满一包；包数默认 1。
        policy: EnergyPacketPolicy::new(packet, 1, true).unwrap(),
        storage,
        dispatchable: false,
        tier: 1,
        routing: 0,
        packet_limit: 0,
        overload_free: false,
    }
}

/// 发电机（GameTest 的 `InheritedSource`）：六面输出、不收电，一个 tick 一个 32 EU 的包。
fn generator() -> PortSpec {
    spec(0, ALL_FACES, 32, 0, false)
}

/// 用电机器（GameTest 的 `InheritedSink`）：六面输入，额定输入 32 EU/t。
fn load() -> PortSpec {
    spec(ALL_FACES, 0, 32, 32, false)
}

/// 储能方块：朝向那一面输出、其余五面输入，一个 tick 一个 `packet` 的包。
/// Java: `ports()` 对储能方块逐面问 `canProvidePowerFromSide` / `canConsumePowerFromSide`；包大小
/// 来自 BuiltinEnergyProfiles.STORAGE_PACKETS（MFE 512、MFSU 2048）。**储能方块的额定输入没读
/// `AbstractEnergyStorageBlockEntity`**：下面的 GameTest 断言 MFE 每 tick 收 2048、EESU 每 tick 收
/// 2048，所以它至少不低于这些数；这里不设额定限制（`max_receive = 0`）。
fn storage(facing: u8, packet: i64) -> PortSpec {
    spec(ALL_FACES ^ (1 << facing), 1 << facing, packet, 0, true)
}

impl Bench {
    fn new() -> Self {
        let mode = EnergyMode {
            line_loss: LineLoss::Lossless,
            ..EnergyMode::DEFAULT
        };
        Self {
            engine: IndependentSiEnergy::new(mode).unwrap(),
            world: World::default(),
            machines: Vec::new(),
        }
    }

    fn set(&mut self, at: Position, node: Element) {
        self.world.nodes.insert(at, node);
        self.engine.block_changed(&mut self.world, LEVEL, at);
        self.engine.neighbours(&mut self.world, LEVEL, at, None);
    }

    fn element(&mut self, conductor_loss: i64, special: bool) -> Element {
        self.world.next_tile += 1;
        Element {
            block: u32::from(conductor_loss >= 0) + u32::from(special),
            conductor_loss,
            tile: self.world.next_tile,
            faces: ALL_FACES,
            conductive_endpoint: false,
            routing: 0,
            special,
        }
    }

    fn machine(&mut self, at: Position, role: Role, balance: i64) -> usize {
        let element = self.element(ENDPOINT_LOSS, false);
        self.set(at, element);
        let balance = eu(balance);
        self.machines.push(Machine { at, role, balance });
        self.machines.len() - 1
    }

    fn plain(&mut self, at: Position, spec: PortSpec, balance: i64) -> usize {
        self.machine(at, Role::Plain(spec), balance)
    }

    /// HV/EV 变压器。Java GameTest 里是 `facing("wiring/transformer_hv_ev", side)` + `setSavedMode(mode)`。
    fn transformer(&mut self, at: Position, facing: u8, mode: i32) -> usize {
        let transformer = IndependentTransformer::new(HV, mode).unwrap();
        self.machine(at, Role::Transformer(transformer, facing), 0)
    }

    fn cable(&mut self, at: Position, loss: i64) {
        let element = self.element(loss, false);
        self.set(at, element);
    }

    fn special(&mut self, at: Position, kind: CableKind) {
        let mut cable = IndependentSpecialCable::new(kind);
        cable.set_level(self.world.time);
        self.world.cables.insert(at, cable);
        let element = self.element(SPECIAL_CABLE_LOSS_MILLI, true);
        self.set(at, element);
    }

    /// 一个 tick。`work` 是机器在自己的 tick 里干的活：对完账之后、报状态之前。
    fn tick(&mut self, work: impl FnOnce(&mut [Machine])) {
        self.engine.before_level(&mut self.world, LEVEL);
        self.world.time += 1;
        for machine in &mut self.machines {
            let delta = self.engine.take_delta(LEVEL, machine.at);
            let credited = machine.balance.try_add(delta.credit).unwrap();
            machine.balance = credited.try_sub(delta.debit).unwrap();
        }
        work(&mut self.machines);
        for machine in &mut self.machines {
            let at = machine.at;
            let spec = match &mut machine.role {
                Role::Plain(spec) => *spec,
                Role::Transformer(transformer, facing) => {
                    // 变压器的方块实体 tick：看红石输入、报端口参数；路由签名和已发布的不一样时
                    // 让拓扑重新观察（世界里的条目带着现在的签名）。
                    let signal = self.world.powered.contains(&at);
                    let changed = transformer.refresh_mode(signal);
                    let spec = transformer.port_spec(*facing, signal).unwrap();
                    let published = self
                        .engine
                        .grid(LEVEL)
                        .and_then(|g| g.published_routing(at));
                    if changed || published != Some(spec.routing) {
                        self.world.nodes.get_mut(&at).unwrap().routing = spec.routing;
                        self.engine.changed(&mut self.world, LEVEL, at);
                    }
                    spec
                }
            };
            self.engine.publish(LEVEL, at, spec, machine.balance);
        }
        self.engine.after_level(&mut self.world, LEVEL);
        self.engine.server_tick(&mut self.world);
    }

    /// 跑 `ticks` 个 tick，每个 tick 记下 `watch` 这台机器对账后的余额。返回的数组第 n 项是
    /// “第 n 个 tick 之后”的余额（第 0 项是开始前的）。
    fn run(&mut self, ticks: usize, watch: usize) -> Vec<i64> {
        let mut seen = Vec::with_capacity(ticks);
        for _ in 0..=ticks {
            self.tick(|machines| seen.push(machines[watch].balance.whole()));
        }
        seen
    }

    fn total(&self) -> EnergyAmount {
        let sum = |total: EnergyAmount, machine: &Machine| total.try_add(machine.balance).unwrap();
        self.machines.iter().fold(EnergyAmount::ZERO, sum)
    }
}

// Java GameTest: FairGridGameTests.stepDownPassesFourLowPacketsPerTick
//   (2,3,3) 朝东的 MFSU（存 1000000）→ (3,3,3) 朝西的 HV/EV 变压器、`setSavedMode(1)` → (4,3,3) 朝东的 MFE；
//   第 21–60 tick 每个 tick `current - previous == 2048`（"Fair step-down did not pass 2048 EU per tick"）。
// 同一个数也是 EnergyEngineRegressionGameTests.bothStepDownTiersFeedFourPacketsIntoOneStorage 的第一组。
#[test]
fn a_step_down_passes_four_low_packets_per_tick() {
    let mut bench = Bench::new();
    bench.plain(Position::new(2, 3, 3), storage(EAST, 2048), 1_000_000);
    bench.transformer(Position::new(3, 3, 3), WEST, 1);
    let sink = bench.plain(Position::new(4, 3, 3), storage(EAST, 512), 0);
    let seen = bench.run(60, sink);
    for now in 21..=60 {
        assert_eq!(seen[now] - seen[now - 1], 2048, "tick {now}");
    }
    assert_eq!(bench.total(), eu(1_000_000));
}

// Java GameTest: FairGridGameTests.stepUpRelaysWithoutPacketBursts
//   (2,3,9) 朝东的 MFE（存 1000000）→ (3,3,9) 朝东的 HV/EV 变压器、`setSavedMode(0)` → (4,3,9) 朝东的 EESU；
//   第 26–60 tick 每个 tick `current - previous == 512`（"Fair step-up was not a steady relay"：
//   不攒成 2048 的突发）。
#[test]
fn a_step_up_relays_without_packet_bursts() {
    let mut bench = Bench::new();
    bench.plain(Position::new(2, 3, 9), storage(EAST, 512), 1_000_000);
    bench.transformer(Position::new(3, 3, 9), EAST, 0);
    let sink = bench.plain(Position::new(4, 3, 9), storage(EAST, 8192), 0);
    let seen = bench.run(60, sink);
    for now in 26..=60 {
        assert_eq!(seen[now] - seen[now - 1], 512, "tick {now}");
    }
}

// Java GameTest: EnergyEngineAuditGameTests.characterizeBoostThroughputAndPacketAllocation（四个源的那一组）
//   西、北、南、下四面各一台朝着变压器的 MFE，朝东的 HV/EV 变压器 `setSavedMode(0)`，东边是 EESU；
//   第 21–60 tick 每个 tick `sourceTotal() + buffer() + current == initialTotal`（"Direct boost circuit
//   violated conservation"），40 个增量全是 `low * 4`（"Sufficient four-source boost still skips ticks"）。
#[test]
fn four_sources_boost_through_one_transformer_every_tick() {
    let mut bench = Bench::new();
    let center = Position::new(9, 3, 3);
    for side in [WEST, NORTH, SOUTH, DOWN] {
        // 源在变压器的 `side` 那一面，朝着相反的方向（朝着变压器）。
        let at = center.adjacent(side).unwrap();
        bench.plain(at, storage(side ^ 1, 512), 1_000_000);
    }
    bench.transformer(center, EAST, 0);
    let sink = bench.plain(Position::new(10, 3, 3), storage(EAST, 8192), 0);
    let mut seen = Vec::new();
    for _ in 0..=60 {
        bench.tick(|machines| seen.push(machines[sink].balance.whole()));
        assert_eq!(bench.total(), eu(4_000_000));
    }
    for now in 21..=60 {
        assert_eq!(seen[now] - seen[now - 1], HV * 4, "tick {now}");
    }
}

// Java: IndependentSiEnergy.ports “Visible mode changes revoke old quotes immediately. The new sides join
//   only after the same delayed publication as electrical edits”；interact（潜行空手右键轮换模式）。
//   没有直接测“换模式之后”的 GameTest；这里只断言两件按那句注释成立的事：换成升压以后原来的降压
//   方向不再送电，并且换模式的那一刻没有凭空多出或者少掉电。
#[test]
fn a_mode_change_stops_the_old_direction() {
    let mut bench = Bench::new();
    bench.plain(Position::new(2, 3, 3), storage(EAST, 2048), 1_000_000);
    let middle = bench.transformer(Position::new(3, 3, 3), WEST, 1);
    let sink = bench.plain(Position::new(4, 3, 3), storage(EAST, 512), 0);
    bench.run(30, sink);
    if let Role::Transformer(transformer, _) = &mut bench.machines[middle].role {
        assert_eq!(transformer.cycle_mode(), 2);
        assert_eq!(transformer.cycle_mode(), 0);
    }
    // 升压时高压侧（西）是输出、低压侧是输入：MFSU 朝东的输出面对着变压器的输出面，送不进去；
    // 变压器缓冲里剩下的也到不了东边的 MFE（东面现在是输入）。
    let seen = bench.run(20, sink);
    assert_eq!(seen[20], seen[4], "{seen:?}");
    assert_eq!(bench.total(), eu(1_000_000));
}

/// 源 → 一根特殊导线 → 汇，和 GameTest 的摆法一样：(1,2,2)、(2,2,2)、(3,2,2)。
fn special_line(kind: CableKind) -> (Bench, usize, usize, Position) {
    let mut bench = Bench::new();
    let wire = Position::new(2, 2, 2);
    let source = bench.plain(Position::new(1, 2, 2), generator(), 0);
    bench.special(wire, kind);
    let sink = bench.plain(Position::new(3, 2, 2), load(), 0);
    (bench, source, sink, wire)
}

// Java GameTest: EnergyBoundaryGameTests.poweredSplitterStopsFlowAndResumesWhenSignalRemoved
//   每个 tick（到第 110 个）`source.generate(32); sink.setStored(0)`；第 35 tick 在分流线上面放红石块，
//   第 70 tick 拿掉；断言第 26–35、91–110 tick `sink.stored() == 32`（"Unpowered splitter failed to
//   conduct continuously"），第 56–70 tick `== 0`（"Redstone-powered splitter still conducted"）。
#[test]
fn a_powered_splitter_stops_the_flow_and_resumes() {
    let (mut bench, source, sink, wire) = special_line(CableKind::Splitter);
    // after[n]：第 n 个 tick 之后汇里的电（GameTest 在第 n 个 tick 读到的 `sink.stored()`）。
    let mut after = Vec::new();
    for now in 1..=111 {
        bench.tick(|machines| {
            after.push(machines[sink].balance.whole());
            machines[sink].balance = eu(0);
            machines[source].balance = machines[source].balance.try_add(eu(32)).unwrap();
        });
        if now == 35 {
            bench.world.powered.insert(wire);
        }
        if now == 70 {
            bench.world.powered.remove(&wire);
        }
    }
    for now in (26..=35).chain(91..=110) {
        assert_eq!(after[now], 32, "tick {now}");
    }
    assert!(after[56..=70].iter().all(|&got| got == 0), "{after:?}");
    let grid = bench.engine.grid(LEVEL).unwrap();
    assert_eq!((grid.special_cables(), grid.conductors()), (1, 1));
    assert!(bench.world.cables[&wire].conducts());
}

// Java GameTest: EnergyBoundaryGameTests.detectorPollsLatestTickInsteadOfLatchingOldPulses
//   源只在第 40 tick、以及第 70–109 tick `generate(32)`，汇每个 tick 清零；断言第 70 tick
//   `detector.signal() == 0`、第 110 tick `== 15`、第 150 tick `== 0`。
#[test]
fn a_detector_lights_for_continuous_flow_only() {
    let (mut bench, source, sink, wire) = special_line(CableKind::Detector);
    let mut signal = vec![0];
    for now in 1..=150 {
        bench.tick(|machines| {
            machines[sink].balance = eu(0);
            if now == 40 || (70..110).contains(&now) {
                machines[source].balance = machines[source].balance.try_add(eu(32)).unwrap();
            }
        });
        signal.push(bench.world.cables[&wire].signal());
    }
    assert_eq!((signal[70], signal[110], signal[150]), (0, 15, 0));
    // 源发的电都到了汇（检测线一直导通）：41 次、每次 32 EU。
    assert_eq!(bench.engine.metrics().credited, eu(41 * 32));
}

// AGENTS.md 的目标“每 tick 不分配内存”（本移植自己的要求，不是 Java 给的数）：路径上有特殊导线时
//   每笔输送要沿路径走一遍；拓扑不变时这也不分配。
#[test]
fn a_steady_tick_through_a_special_cable_does_not_allocate() {
    let (mut bench, source, sink, _) = special_line(CableKind::Detector);
    let step = |bench: &mut Bench| {
        bench.tick(|machines| {
            machines[sink].balance = eu(0);
            machines[source].balance = eu(32);
        });
    };
    for _ in 0..40 {
        step(&mut bench);
    }
    let before = bench.engine.metrics().commits;
    let allocations = count_allocations(|| {
        for _ in 0..40 {
            step(&mut bench);
        }
    });
    assert_eq!(bench.engine.metrics().commits - before, 40);
    assert_eq!(allocations, 0);
}

// Java GameTest: Round1122GameTests.breakerTripsReclosesAndLocksOut
//   源 → 断路器线（`configure(8, 0, 2, true)`）→ 汇，每个 tick `source.generate(32)`、汇清零；
//   第 40 tick 之前跳过闸；第 320 tick 状态 LOCKED_OUT、`recentTrips == 4`、断开期间没电的 tick 超过 150、
//   有 BREAKER_LOCKOUT 告警；`configure(1024, 0, 20, true)` + `resetProtection()`，第 360 tick CLOSED 并且
//   汇又收到电。
#[test]
fn a_breaker_trips_recloses_and_locks_out_on_a_live_line() {
    let (mut bench, source, sink, wire) = special_line(CableKind::Protective(Kind::Breaker));
    bench
        .world
        .cables
        .get_mut(&wire)
        .unwrap()
        .configure(8, 0, 2, true);
    let (mut quiet, mut tripped_at, mut got) = (0, None, 0);
    let mut alarms = Vec::new();
    for now in 1..=361 {
        bench.tick(|machines| {
            got = machines[sink].balance.whole();
            machines[sink].balance = eu(0);
            machines[source].balance = machines[source].balance.try_add(eu(32)).unwrap();
        });
        let state = bench.world.cables[&wire].relay().unwrap().state();
        if state == State::Tripped && tripped_at.is_none() {
            tripped_at = Some(now);
        }
        // `got` 是上一个 tick 之后汇里的电；断开的状态也按上一个 tick 的算，差一个 tick 不影响计数。
        if matches!(state, State::Tripped | State::LockedOut) && got == 0 {
            quiet += 1;
        }
        let grid = bench.engine.grid_mut(LEVEL).unwrap();
        grid.drain_reports(|at, report| alarms.push((at, report.alarm)));
        if now == 320 {
            let relay = bench.world.cables[&wire].relay().unwrap();
            assert_eq!((relay.state(), relay.recent_trips()), (State::LockedOut, 4));
            assert!(quiet > 150, "{quiet} quiet ticks");
            assert!(alarms.contains(&(wire, Alarm::BreakerLockout)));
            let cable = bench.world.cables.get_mut(&wire).unwrap();
            cable.configure(1024, 0, 20, true);
            assert!(cable.reset_protection(bench.world.time).is_some());
        }
    }
    assert!(tripped_at.is_some_and(|at| at < 40), "{tripped_at:?}");
    assert_eq!(
        bench.world.cables[&wire].relay().unwrap().state(),
        State::Closed
    );
    assert!(got > 0, "the reset breaker does not conduct");
    let trips = alarms
        .iter()
        .filter(|(_, alarm)| *alarm == Alarm::BreakerTrip);
    assert_eq!(trips.count(), 3);
}

// Java GameTest: Round11534GameTests.overvoltageOpensBeforeTheCommit
//   (0,2,1) 朝东的 MFE（存 100000）→ 玻璃纤维线 → 断路器线 → 锡线 → (4,2,1) LV 机器；每个 tick 断言
//   `sink.stored() == 0`（"the machine got energy through the overvoltage"）；最后断言断路器不是 CLOSED、
//   `lastCause() == OVERVOLTAGE`、`lineVoltage() == 32`、`engine.protectionHolds() > holds`
//   （"no window was held"）。断路器是默认设置（没设额定流量，额定电压自动跟随线路）。
#[test]
fn an_overvoltage_opens_the_breaker_before_the_commit() {
    let mut bench = Bench::new();
    let breaker = Position::new(2, 2, 1);
    let source = bench.plain(Position::new(0, 2, 1), storage(EAST, 512), 100_000);
    bench.cable(Position::new(1, 2, 1), GLASS_LOSS);
    bench.special(breaker, CableKind::Protective(Kind::Breaker));
    bench.cable(Position::new(3, 2, 1), TIN_LOSS);
    let sink = bench.plain(Position::new(4, 2, 1), load(), 0);
    // 旁边两根线里低的是锡线的 32（LV）。
    bench.world.limits.insert(breaker, 32);
    for now in 1..=80 {
        bench.tick(|machines| assert_eq!(machines[sink].balance, eu(0), "tick {now}"));
    }
    let relay = bench.world.cables[&breaker].relay().unwrap();
    assert_ne!(relay.state(), State::Closed);
    assert_eq!(
        (relay.last_cause(), relay.line_voltage()),
        (Cause::Overvoltage, 32)
    );
    let grid = bench.engine.grid(LEVEL).unwrap();
    assert!(grid.protection_holds() > 0);
    assert_eq!(bench.machines[source].balance, eu(100_000));
    assert_eq!(bench.engine.metrics().commits, 0);
}

// Java GameTest: Round1122GameTests.voltageElementSparesTheStorageBehindIt
//   两条线，各是朝东的 MFE（存 100000，512 EU 的包）→ 断路器线 → 朝东的 BatBox（LV，包上限 32）。
//   一条 `configure(1_000_000, 128, 20, false)`（额定电压 128），一条 `configure(1_000_000, 0, 20, false)`
//   （没有电压元件）。30 tick 后：受保护的 BatBox 还在（"the protected BatBox exploded"），它的继电器
//   TRIPPED、原因 OVERVOLTAGE；没保护的 BatBox 不在了（"the unprotected BatBox did not explode"）。
#[test]
fn a_voltage_element_spares_the_storage_behind_it() {
    let mut bench = Bench::new();
    let batbox = |facing: u8| PortSpec {
        max_receive: 32,
        packet_limit: 32,
        ..storage(facing, 32)
    };
    let line = |bench: &mut Bench, z: i32, rated_voltage: i64| {
        let breaker = Position::new(1, 1, z);
        bench.plain(Position::new(0, 1, z), storage(EAST, 512), 100_000);
        bench.special(breaker, CableKind::Protective(Kind::Breaker));
        let cable = bench.world.cables.get_mut(&breaker).unwrap();
        cable.configure(1_000_000, rated_voltage, 20, false);
        let sink = Position::new(2, 1, z);
        bench.plain(sink, batbox(EAST), 0);
        (breaker, sink)
    };
    let (guarded, spared) = line(&mut bench, 1, 128);
    let (_, exposed) = line(&mut bench, 4, 0);
    let mut exploded = Vec::new();
    for _ in 0..30 {
        bench.tick(|_| {});
        let grid = bench.engine.grid_mut(LEVEL).unwrap();
        grid.drain_effects(|effect| {
            if let Effect::Explode { at, voltage, .. } = effect {
                exploded.push((at, voltage));
            }
        });
    }
    assert_eq!(exploded, [(exposed, 512.0)]);
    let relay = bench.world.cables[&guarded].relay().unwrap();
    assert_eq!(
        (relay.state(), relay.last_cause()),
        (State::Tripped, Cause::Overvoltage)
    );
    // 受保护的 BatBox 一点电都没收到（过电压在提交之前就断开了）。
    assert!(bench.engine.take_delta(LEVEL, spared).is_zero());
}
