//! 胶水里变压器和特殊导线的测试：方块实体的 tick（`transformer_tick` / `cable_tick`）、从存档数据
//! 建状态对象、右键换模式、线路电压从旁边的线缆算。世界还是上一层的替身 [`TestWorld`]；Part 本身
//! （`independent/parts.rs`，真正调 Horizon 的那几行）测不到。
//!
//! 一个 tick 的顺序和游戏里一样：`level_tick_pre` → 世界时间加一 → 方块实体 tick → `level_tick_post`
//! → `server_tick`。期望值的来源写在每条测试上；GameTest 都在 lossless 下跑。

use super::*;
use crate::core::api::energy::storage::CableTier;
use crate::core::platform::energy::independent::{Alarm, CableKind, TransformerInput};
use crate::core::platform::nbt;
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::protection_relay::Kind;
use crate::core::runtime::energy::independent_si_energy::Delta;

// Java: common/energy/BuiltinIndependentSubstitutions.java、BuiltinEnergyProfiles.java 里的方块 ID。
const TRANSFORMER: &str = "mio_icif:wiring/transformer_hv_ev";
const BREAKER: &str = "mio_icif:wiring/block_eu_breaker_cable";
const GLASS: &str = "mio_icif:wiring/cable/block_glass_cable";
const TIN: &str = "mio_icif:wiring/cable/block_tin_cable_1";
/// HV/EV 变压器低压侧的包。
const HV: i64 = 512;
/// `Direction.WEST.ordinal()`
const WEST: u8 = 4;
const BREAKER_KIND: CableKind = CableKind::Protective(Kind::Breaker);

/// 世界里的变压器（位置、朝向）和特殊导线（位置、种类）：每个 tick 跑它们的方块实体 tick。
#[derive(Default)]
struct Wired {
    transformers: Vec<([i32; 3], u8)>,
    cables: Vec<([i32; 3], CableKind)>,
}

fn rig() -> Rig {
    let mode = EnergyMode {
        line_loss: LineLoss::Lossless,
        ..EnergyMode::DEFAULT
    };
    let mut glue = EnergyGlue::new(mode);
    let nodes = glue.nodes_mut();
    nodes.register(MACHINE, NodeProfile::ENDPOINT).unwrap();
    nodes
        .register(TRANSFORMER, NodeProfile::transformer(HV))
        .unwrap();
    nodes
        .register(BREAKER, NodeProfile::special_cable(BREAKER_KIND))
        .unwrap();
    // 玻璃纤维线 25、锡线 200 毫 EU / 格（BuiltinEnergyProfiles.CONDUCTORS）。锡线是 LV；玻璃纤维线的
    // 等级这次没查，用 IV（只要不低于 LV，线路电压的结果相同）。
    let glass = NodeProfile::conductor(25).rated(CableTier::Iv.power_rating());
    nodes.register(GLASS, glass).unwrap();
    let tin = NodeProfile::conductor(TIN_LOSS).rated(CableTier::Lv.power_rating());
    nodes.register(TIN, tin).unwrap();
    glue.attach();
    Rig {
        glue,
        world: TestWorld::default(),
        machines: Vec::new(),
    }
}

/// HV/EV 变压器的方块实体 tick 从世界读到的东西。
fn input(facing: u8, signal: bool) -> TransformerInput {
    TransformerInput {
        low_packet: HV,
        facing: Some(facing),
        signal,
    }
}

/// 朝东的储能方块，不设额定输入（见引擎测试里同名助手的说明：储能方块的额定输入没读 Java）。
fn storage(packet: i64) -> PortSpec {
    PortSpec {
        max_receive: 0,
        ..spec(ALL_FACES ^ EAST, EAST, 100_000_000, packet, true)
    }
}

/// 一个 tick。返回每台变压器这个 tick 报的“方块状态的 `active` 要改成什么”。
fn tick(rig: &mut Rig, wired: &Wired, work: impl FnOnce(&mut [Machine])) -> Vec<Option<bool>> {
    let level = rig.level();
    rig.glue.level_tick_pre(&mut rig.world, level);
    rig.world.time += 1;
    for machine in &mut rig.machines {
        let delta = rig.glue.take_delta(level, machine.pos);
        let credited = machine.balance.try_add(delta.credit).unwrap();
        machine.balance = credited.try_sub(delta.debit).unwrap();
    }
    work(&mut rig.machines);
    for machine in &rig.machines {
        let (pos, spec, balance) = (machine.pos, machine.spec, machine.balance);
        rig.glue.publish(&mut rig.world, level, pos, spec, balance);
        // 机器在自己的 tick 里把余额写进存档数据（和上一层的 `tick_with` 一样）。
        let mut tag = Compound::new();
        tag.insert("energy".into(), Tag::Long(balance.whole()));
        rig.world.saved.insert(pos, tag);
    }
    let mut actives = Vec::new();
    for &(pos, facing) in &wired.transformers {
        let saved = rig.world.saved.entry(pos).or_default().clone();
        let signal = rig.world.powered.contains(&pos);
        let glue = &mut rig.glue;
        let done = glue.transformer_tick(&mut rig.world, level, pos, input(facing, signal), &saved);
        let done = done.unwrap();
        if done.write {
            assert!(done.state.write(rig.world.saved.get_mut(&pos).unwrap()));
        }
        actives.push(done.active);
    }
    for &(pos, kind) in &wired.cables {
        let saved = rig.world.saved.entry(pos).or_default().clone();
        let now = rig.world.time;
        let done = rig
            .glue
            .cable_tick(&mut rig.world, level, pos, kind, now, &saved);
        let done = done.unwrap();
        if let Some(mut state) = done.state {
            state.write(rig.world.saved.get_mut(&pos).unwrap(), done.poll_age);
        }
    }
    rig.glue.level_tick_post(&mut rig.world, level);
    rig.glue.server_tick_end(&mut rig.world);
    actives
}

/// MFSU → 朝西的 HV/EV 变压器 → MFE，和 `FairGridGameTests.stepDownPassesFourLowPacketsPerTick` 的
/// 摆法一样。返回（rig，线路，汇，变压器的位置）。
fn step_down() -> (Rig, Wired, usize, [i32; 3]) {
    let mut rig = rig();
    let at = [3, 3, 3];
    rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
    rig.place([2, 3, 3], MACHINE);
    rig.place(at, TRANSFORMER);
    rig.place([4, 3, 3], MACHINE);
    rig.machine([2, 3, 3], storage(2048), 1_000_000);
    let sink = rig.machine([4, 3, 3], storage(512), 0);
    let wired = Wired {
        transformers: vec![(at, WEST)],
        ..Wired::default()
    };
    (rig, wired, sink, at)
}

/// 跑 `ticks` 个 tick，返回汇在每个 tick 对账后的余额。
fn watch(rig: &mut Rig, wired: &Wired, sink: usize, ticks: usize) -> Vec<i64> {
    let mut seen = Vec::new();
    for _ in 0..ticks {
        tick(rig, wired, |machines| {
            seen.push(machines[sink].balance.whole())
        });
    }
    seen
}

// Java GameTest: FairGridGameTests.stepDownPassesFourLowPacketsPerTick：第 21–60 tick 每个 tick
//   `current - previous == 2048`。这里变压器是一个真的“方块实体”：它的状态只在存档数据里
//   （新放下的是空的，模式是工厂给的 1：IndependentTransformerFactory.create），每个 tick 由
//   `transformer_tick` 对账。存档的键和类型：Java saveAdditional 的 `buffer`（double）、
//   `scex_energy_fraction`（long）、`mode`（int）、`active`（boolean）。稳定以后缓冲里是一个 tick 的量
//   （2048 EU：每个 tick 收一个高压包、发四个低压包），这个数是按上面的流量手算的。
#[test]
fn a_transformer_block_entity_steps_down_from_its_saved_data() {
    let (mut rig, wired, sink, at) = step_down();
    let seen = watch(&mut rig, &wired, sink, 61);
    for now in 21..=60 {
        assert_eq!(seen[now] - seen[now - 1], 2048, "tick {now}");
    }
    let saved = &rig.world.saved[&at];
    assert_eq!(
        saved.get(&"buffer".into()),
        Some(&Tag::Double(2048f64.to_bits()))
    );
    assert_eq!(
        saved.get(&"scex_energy_fraction".into()),
        Some(&Tag::Long(0))
    );
    assert_eq!(saved.get(&"mode".into()), Some(&Tag::Int(1)));
    assert_eq!(saved.get(&"active".into()), Some(&Tag::Byte(0)));
    assert_eq!(saved.len(), 4);
    assert_eq!(rig.glue.tiles().counts(), (1, 0));
    assert_eq!(rig.glue.losses(), Losses::default());

    // 稳定以后存档数据不再变：这个 tick 不用写（Part 回答 Unchanged，区块不变脏）。
    let before = saved.clone();
    let level = rig.level();
    let glue = &mut rig.glue;
    let done = glue.transformer_tick(&mut rig.world, level, at, input(WEST, false), &before);
    assert!(!done.unwrap().write);
}

// 缺口 13 的补救对变压器也要成立。期望值：Java 的引擎在 END 直接改变压器的 cell，`saveAdditional` 读
//   cell，所以任何时候存盘，`buffer` 都是结算之后的数。这里变压器的输出什么都没接，只进不出：朝东的
//   MFSU 每 tick 送一个 2048 EU 的高压包（STORAGE_PACKETS；变压器每 tick 的输入上限也是 2048，
//   Java: ratedInput），缓冲到 8 个低压包（4096，Java: bufferCapacity）为止。在有一笔进账还没对账的
//   那一刻停服：写回之后存档里的 `buffer` 多出这 2048，写的是变压器自己的键，不是机器的 `energy`。
#[test]
fn a_stopping_server_writes_the_transformer_buffer_back() {
    let mut rig = rig();
    let at = [3, 3, 3];
    rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
    rig.place([2, 3, 3], MACHINE);
    rig.place(at, TRANSFORMER);
    rig.machine([2, 3, 3], storage(2048), 1_000_000);
    let wired = Wired {
        transformers: vec![(at, WEST)],
        ..Wired::default()
    };
    let level = rig.level();
    let buffer = |rig: &Rig| match rig.world.saved[&at].get(&"buffer".into()) {
        Some(Tag::Double(bits)) => f64::from_bits(*bits),
        other => panic!("buffer is {other:?}"),
    };
    let mut pending = Delta::default();
    for _ in 0..20 {
        tick(&mut rig, &wired, |_| {});
        pending = rig.glue.take_delta(level, at);
        if !pending.is_zero() {
            break;
        }
    }
    assert_eq!((pending.credit, pending.debit), (eu(2048), eu(0)));
    let before = buffer(&rig);

    rig.glue.server_stopping();
    assert_eq!(rig.flush(), Losses::default());
    assert_eq!(buffer(&rig), before + 2048.0);
    let saved = &rig.world.saved[&at];
    assert!(!saved.contains_key(&"energy".into()));
    assert_eq!(saved.len(), 4);
    // 源的那一半照旧写进它的 `energy`（它是普通机器）：两边合起来账是平的。
    let source = rig.machines[0].balance.whole();
    assert_eq!(rig.world.saved_energy([2, 3, 3]), source - 2048);
    // 写回的那一笔不会再对一次账；之后缓冲停在容量上。
    assert!(rig.glue.take_delta(level, at).is_zero());
    for _ in 0..6 {
        tick(&mut rig, &wired, |_| {});
    }
    assert_eq!(buffer(&rig), 4096.0);
    assert_eq!(rig.glue.losses(), Losses::default());
}

// Java: IndependentSiEnergy.interact：潜行空手右键 → `floorMod(savedMode + 1, 3)`、`topology.changed`；
//   模式 2 是红石控制：没信号降压、有信号升压（`stepUpNow`）；`refreshMode` 在方向变的那一刻要改方块
//   状态的 `active`（`applyActiveProperty`）；`ports()`：换了模式以后要等新的签名发布才重新参加结算。
//   没有直接测这一串的 GameTest，期望值按这几条手算：模式 1 → 2 之后方向没变，过几个 tick 又是每
//   tick 2048；给红石信号之后升压，`active` 报一次 true，朝东的输出停了。
#[test]
fn a_right_click_cycles_the_mode_and_redstone_flips_the_direction() {
    let (mut rig, wired, sink, at) = step_down();
    watch(&mut rig, &wired, sink, 30);
    let level = rig.level();
    assert_eq!(
        rig.glue.cycle_transformer(&mut rig.world, level, at),
        Some(2)
    );
    // hook 放开锁之后把新模式写进存档数据（`merge_data`）。
    let saved = rig.world.saved.get_mut(&at).unwrap();
    saved.insert("mode".into(), Tag::Int(2));
    let seen = watch(&mut rig, &wired, sink, 20);
    for now in 10..20 {
        assert_eq!(seen[now] - seen[now - 1], 2048, "tick {now}");
    }
    assert_eq!(rig.world.saved[&at].get(&"mode".into()), Some(&Tag::Int(2)));

    rig.world.powered.push(at);
    let mut reported = Vec::new();
    let mut seen = Vec::new();
    for _ in 0..20 {
        let actives = tick(&mut rig, &wired, |machines| {
            seen.push(machines[sink].balance.whole());
        });
        reported.extend(actives.into_iter().flatten());
    }
    assert_eq!(reported, [true]);
    assert_eq!(seen[19], seen[4], "{seen:?}");
    let saved = &rig.world.saved[&at];
    assert_eq!(saved.get(&"active".into()), Some(&Tag::Byte(1)));
    // 没有这个位置的变压器时右键什么都不做。
    assert_eq!(
        rig.glue.cycle_transformer(&mut rig.world, level, [9, 9, 9]),
        None
    );
}

// Java GameTest: Round11534GameTests.overvoltageOpensBeforeTheCommit
//   朝东的 MFE（存 100000）→ 玻璃纤维线 → 断路器线 → 锡线 → LV 机器：每个 tick `sink.stored() == 0`；
//   断路器不是 CLOSED、`lastCause() == OVERVOLTAGE`、`lineVoltage() == 32`。
//   这里线路电压是胶水从旁边两根线的登记读出来的（锡线 LV = 32），状态经 `cable_tick` 写进存档数据：
//   `active` = false（Java: refreshInput → setActive(false)）、`protection`（Java: ProtectionRelay.save()
//   的第 5、6 个数是状态和原因的序号：TRIPPED = 1、OVERVOLTAGE = 3）。
#[test]
fn a_breaker_reads_its_line_voltage_from_the_cables_beside_it() {
    let mut rig = rig();
    let breaker = [2, 2, 1];
    rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
    rig.place([0, 2, 1], MACHINE);
    rig.place([1, 2, 1], GLASS);
    rig.place(breaker, BREAKER);
    rig.place([3, 2, 1], TIN);
    rig.place([4, 2, 1], MACHINE);
    let source = rig.machine([0, 2, 1], storage(512), 100_000);
    let sink = rig.machine([4, 2, 1], load(), 0);
    let wired = Wired {
        cables: vec![(breaker, BREAKER_KIND)],
        ..Wired::default()
    };
    let mut reports = Vec::new();
    for now in 1..=40 {
        tick(&mut rig, &wired, |machines| {
            assert_eq!(machines[sink].balance, eu(0), "tick {now}");
        });
        rig.glue.take_reports(&mut reports);
    }
    assert_eq!(rig.machines[source].balance, eu(100_000));
    let saved = &rig.world.saved[&breaker];
    assert_eq!(saved.get(&"active".into()), Some(&Tag::Byte(0)));
    let protection = nbt::get_long_array_at(saved, &nbt::key("protection"));
    assert_eq!((protection.len(), protection[4], protection[5]), (10, 1, 3));
    assert!(saved.contains_key(&"scex_poll_age".into()));
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].at, Position::new(2, 2, 1));
    assert_eq!(
        (reports[0].report.alarm, reports[0].report.opened),
        (Alarm::BreakerTrip, true)
    );
    let level = rig.level();
    let line = rig
        .glue
        .with_cable(&mut rig.world, level, breaker, |cable| {
            cable.relay().map(|relay| relay.line_voltage())
        });
    assert_eq!(line, Some(Some(32)));
}

// 旧存档：区块加载后，方块实体还没 tick 过，拓扑观察这个位置时就要知道这根断路器线通不通
//   （Java: position() 里 `chunk.getBlockEntity(at, IMMEDIATE)` + `conductsNow()`）。存档里是一根
//   闭锁的断路器（Java: ProtectionRelay.load：状态序号 2 = LOCKED_OUT，不导通），所以源 → 断路器线 → 汇
//   一直不通；拆掉方块以后它的状态对象也丢掉。
#[test]
fn a_loaded_chunk_reads_a_locked_out_breaker_from_its_saved_data() {
    let mut rig = rig();
    let breaker = [2, 2, 1];
    rig.world.put([1, 2, 1], MACHINE);
    rig.world.put(breaker, BREAKER);
    rig.world.put([3, 2, 1], MACHINE);
    let mut saved = Compound::new();
    saved.insert("active".into(), Tag::Byte(0));
    let locked = vec![1024, -1, 20, 1, 2, 1, 0, 0, 4, 2];
    saved.insert("protection".into(), Tag::LongArray(locked));
    rig.world.saved.insert(breaker, saved);
    let source = rig.machine([1, 2, 1], generator(), 0);
    let sink = rig.machine([3, 2, 1], load(), 0);
    rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
    // 这根线的方块实体不 tick（`Wired` 是空的）：状态对象只能来自存档数据。
    let idle = Wired::default();
    for now in 1..=12 {
        tick(&mut rig, &idle, |machines| {
            assert_eq!(machines[sink].balance, eu(0), "tick {now}");
            machines[source].balance = eu(32);
        });
    }
    assert_eq!(rig.glue.tiles().counts(), (0, 1));
    let engine = rig.glue.engine().unwrap();
    let grid = engine.grid(LevelId::OVERWORLD).unwrap();
    assert_eq!((grid.special_cables(), grid.conductors()), (1, 0));

    rig.destroy(breaker);
    for _ in 0..4 {
        tick(&mut rig, &idle, |_| {});
    }
    assert_eq!(rig.glue.tiles().counts(), (0, 0));
    let engine = rig.glue.engine().unwrap();
    assert_eq!(engine.grid(LevelId::OVERWORLD).unwrap().special_cables(), 0);
}
