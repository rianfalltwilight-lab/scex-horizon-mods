//! 胶水的测试。世界是一个替身 [`TestWorld`]：维度句柄和“这个位置有没有方块实体”来自
//! `testing::FakeHost`，别的读数（方块 id、区块里的方块实体列表、世界时间、区块 tick 不 tick、存档
//! 数据）FakeHost 不支持（调用会 panic），由替身自己的表回答。所以这里测到的是 `glue.rs`、
//! `levels.rs`、`world.rs` 里引擎看到的世界和写回的算术；`world.rs` 的 `HostReads` / `HostWrites` 和
//! `hooks.rs`（真正调 Horizon 的那几行）测不到，在 PORTING.md 的“进游戏待验证清单”里。
//!
//! 期望值的来源写在每条测试上。一个 tick 的顺序和 `glue.rs` 开头写的一样。

use mod_api::prelude::EntitiesHost;
use mod_api::testing::{FakeHost, FakeLevel};
use mod_api::{Compound, LevelDimension, LevelKey, LevelRef, Tag};

use super::consts::{INTERACT_LISTENER_PRIORITY, SETTLE_LISTENER_PRIORITY};
use super::*;
use crate::core::api::energy::EnergyPacketPolicy;
use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::bench::count_allocations;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::engine::energy_mode::EnergyMode;
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::independent_si_energy::PortSpec;

const OVERWORLD: &str = "minecraft:overworld";
const AIR: &str = "minecraft:air";
const CABLE: &str = "mio_icif:test_tin_cable";
const MACHINE: &str = "mio_icif:test_machine";
/// 锡线每格的损耗（毫 EU）。
// Java GameTest: Round11532GameTests.errorRebuildsBackOff `Map.of(tin_cable, 200L)`
const TIN_LOSS: i64 = 200;
/// 东面的面掩码（`Direction.EAST.ordinal() == 5`）。
const EAST: u8 = 1 << 5;

// 世界的替身在 `tests/world.rs`（从这个文件拆出去的，每个文件不超过 600 行）。
mod world;
// 普通线缆的面掩码（挡住的方向、颜色）。
mod wire_faces;

use world::TestWorld;

/// 一个端点自己的储能（游戏里是方块实体的存档数据）。
struct Machine {
    pos: [i32; 3],
    spec: PortSpec,
    balance: EnergyAmount,
}

struct Rig {
    glue: EnergyGlue,
    world: TestWorld,
    machines: Vec<Machine>,
}

fn eu(whole: i64) -> EnergyAmount {
    EnergyAmount::of(whole).unwrap()
}

fn spec(inputs: u8, outputs: u8, capacity: i64, packet: i64, storage: bool) -> PortSpec {
    PortSpec {
        capacity,
        max_receive: if inputs == 0 { 0 } else { packet },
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

/// 发电机：六面输出、不收电。Java: `ports()` 的 `if (generator) { inputs = 0; outputs = 63; }`
fn generator() -> PortSpec {
    spec(0, ALL_FACES, 100_000, 32, false)
}

/// 用电机器：六面输入。Java: `ports()` 的默认角色 `inputs = 63, outputs = 0`
fn load() -> PortSpec {
    spec(ALL_FACES, 0, 10_000, 32, false)
}

/// 朝东的储能方块：正面输出、其余五面输入（和引擎测试里的同名助手一样，四个侧面是假设）。
fn storage_facing_east(capacity: i64, packet: i64) -> PortSpec {
    spec(ALL_FACES ^ EAST, EAST, capacity, packet, true)
}

impl Rig {
    fn new(line_loss: LineLoss) -> Self {
        Self::with_nodes(line_loss, &[])
    }

    /// 另外登记几种方块（`extra`）。
    fn with_nodes(line_loss: LineLoss, extra: &[(&str, NodeProfile)]) -> Self {
        let mode = EnergyMode {
            line_loss,
            ..EnergyMode::DEFAULT
        };
        let mut glue = EnergyGlue::new(mode);
        let nodes = glue.nodes_mut();
        nodes
            .register(CABLE, NodeProfile::conductor(TIN_LOSS))
            .unwrap();
        nodes.register(MACHINE, NodeProfile::ENDPOINT).unwrap();
        for (block, profile) in extra {
            nodes.register(block, *profile).unwrap();
        }
        glue.attach();
        Self {
            glue,
            world: TestWorld::default(),
            machines: Vec::new(),
        }
    }

    fn level(&self) -> LevelRef {
        self.world.host.level.level()
    }

    fn machine(&mut self, pos: [i32; 3], spec: PortSpec, balance: i64) -> usize {
        let balance = eu(balance);
        self.machines.push(Machine { pos, spec, balance });
        self.machines.len() - 1
    }

    /// 玩家放一个方块：世界里先有它，然后是 `block_changed` 和 `neighbor_notify`。
    fn place(&mut self, pos: [i32; 3], block: &'static str) {
        self.world.put(pos, block);
        self.notify(pos, block);
    }

    /// 玩家拆一个方块。
    fn destroy(&mut self, pos: [i32; 3]) {
        self.world.clear(pos);
        self.notify(pos, AIR);
    }

    fn notify(&mut self, pos: [i32; 3], block: &'static str) {
        let dimension = LevelDimension::Overworld;
        self.glue.block_changed(dimension, pos, Some(block));
        self.glue.neighbor_notify(dimension, pos, Some(block), None);
    }

    /// 一个服务器 tick。`work` 是机器在自己的 tick 里干的活：对完账之后、报状态之前。
    /// `save`：机器把余额写进自己的存档数据（游戏里每个 tick 都写；量分配的测试里关掉，
    /// 因为替身的存档表会分配）。
    fn tick_with(&mut self, save: bool, work: impl FnOnce(&mut [Machine])) {
        let level = self.level();
        self.glue.level_tick_pre(&mut self.world, level);
        for machine in &mut self.machines {
            let delta = self.glue.take_delta(level, machine.pos);
            let credited = machine.balance.try_add(delta.credit).unwrap();
            machine.balance = credited.try_sub(delta.debit).unwrap();
        }
        work(&mut self.machines);
        for machine in &self.machines {
            self.glue.publish(
                &mut self.world,
                level,
                machine.pos,
                machine.spec,
                machine.balance,
            );
            if save {
                let mut tag = Compound::new();
                tag.insert("energy".into(), Tag::Long(machine.balance.whole()));
                self.world.saved.insert(machine.pos, tag);
            }
        }
        self.glue.level_tick_post(&mut self.world, level);
        self.glue.server_tick_end(&mut self.world);
        self.world.time += 1;
    }

    fn tick(&mut self, work: impl FnOnce(&mut [Machine])) {
        self.tick_with(true, work);
        assert_eq!(self.flush(), Losses::default());
    }

    /// 放开锁之后的那一步：把排着的进出写进存档数据。返回这一次没写成的。
    fn flush(&mut self) -> Losses {
        let jobs = self.glue.take_jobs();
        let lost = write_back(&mut self.world, &jobs);
        self.glue.finish_jobs(jobs, lost);
        lost
    }

    /// 一个贴在一起的源和汇，已经在世界里（像是从存档读出来的），区块刚加载。每个 tick 源发 32 EU、
    /// 汇清零，跑到稳定。返回（源，汇）。
    fn steady_pair() -> (Self, usize, usize) {
        let mut rig = Self::new(LineLoss::Lossless);
        rig.world.put([1, 2, 1], MACHINE);
        rig.world.put([2, 2, 1], MACHINE);
        let source = rig.machine([1, 2, 1], generator(), 0);
        let sink = rig.machine([2, 2, 1], load(), 0);
        rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
        for _ in 0..5 {
            rig.tick(|machines| {
                machines[sink].balance = eu(0);
                machines[source].balance = eu(32);
            });
        }
        (rig, source, sink)
    }
}

// 三种 hook 给维度的写法落在同一个键上。Java 没有对应物（三处都是同一个 `ServerLevel` 对象）。
//   句柄来自 FakeHost：`host.level(name)` 和 `FakeLevel::new(name).level()`。
#[test]
fn the_three_dimension_spellings_meet_in_one_key() {
    let host = FakeHost::new();
    let mut levels = Levels::new();
    let overworld = host.level(OVERWORLD).unwrap();
    let never = || -> Option<String> { panic!("a vanilla dimension is known without asking") };
    assert_eq!(levels.of_ref(overworld, never), Some(LevelId::OVERWORLD));
    assert_eq!(
        levels.of_dimension(LevelDimension::Overworld),
        Some(LevelId::OVERWORLD)
    );
    assert_eq!(levels.of_name(OVERWORLD), Some(LevelId::OVERWORLD));
    assert_eq!(levels.handle(LevelId::OVERWORLD), Some(overworld));

    let nether = FakeLevel::new("minecraft:the_nether").level();
    assert_eq!(levels.of_ref(nether, never), Some(LevelId::NETHER));
    assert_eq!(
        levels.of_name("minecraft:the_nether"),
        Some(LevelId::NETHER)
    );
    assert_eq!(
        levels.of_dimension(LevelDimension::Nether),
        Some(LevelId::NETHER)
    );
    assert_eq!(levels.of_dimension(LevelDimension::End), Some(LevelId::END));

    // 自定义维度：先从方块事件见到，再从区块事件、tick 事件见到，都是同一个键；名字只问一次。
    let key = LevelKey::parse("example:moon").unwrap();
    let moon = levels.of_dimension(LevelDimension::Custom(key)).unwrap();
    assert!(moon > LevelId::END);
    assert_eq!(levels.of_name("example:moon"), Some(moon));
    let handle = FakeLevel::new("example:moon").level();
    assert_eq!(levels.find(handle), None);
    let mut asked = 0;
    let mut name = || {
        asked += 1;
        Some("example:moon".to_owned())
    };
    assert_eq!(levels.of_ref(handle, &mut name), Some(moon));
    assert_eq!(levels.of_ref(handle, &mut name), Some(moon));
    assert_eq!(asked, 1);
    assert_eq!(levels.find(handle), Some(moon));
    assert_eq!(levels.key(moon), key);
    assert_eq!(levels.of_name("Not A Name"), None);

    levels.close_all();
    assert_eq!(levels.handle(moon), None);
    assert_eq!(levels.find(handle), Some(moon));
}

// 区块加载后端点登记。
// Java: PlatformTopology.onChunkLoad（排一次整区块扫描）→ IndependentSiEnergy.position（观察每个方块实体）
//   → 类注释 “edits observed during tick `ticks` are published in frame `ticks + 1`” → afterLevel（发布的
//   那次 END 暂停改动附近的端点）→ beforeLevel（下一次 START 补上）。时间线和引擎测试
//   `new_endpoints_publish_one_frame_later_and_catch_up_at_the_next_start` 手算的一样：区块在第 0 个
//   tick 之前加载，汇在第 2 个 tick 对账时第一次看到 32 EU。
// Java GameTest: EnergyRecoveryGameTests.independentCircuitKeepsRunningDuringRepeatedEdits：每个 tick
//   `sink.setStored(0); source.generate(32)`，断言 `sink.stored() == 32`。稳定之后源对账时手里是 0：
//   它在方块实体 tick 里发的电，同一个 tick 的 END 就送走了（结算排在方块实体 tick 之后）。
#[test]
fn a_loaded_chunk_registers_its_endpoints() {
    let mut rig = Rig::new(LineLoss::Lossless);
    rig.world.put([1, 2, 1], MACHINE);
    rig.world.put([2, 2, 1], MACHINE);
    // 区块里别的方块实体（箱子）不是节点。
    rig.world.put([5, 2, 5], "minecraft:chest");
    let source = rig.machine([1, 2, 1], generator(), 0);
    let sink = rig.machine([2, 2, 1], load(), 0);
    rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
    assert_eq!(rig.glue.engine().unwrap().metrics().endpoints, 0);

    let (mut seen, mut held) = (Vec::new(), Vec::new());
    for _ in 0..5 {
        rig.tick(|machines| {
            seen.push(machines[sink].balance.whole());
            held.push(machines[source].balance.whole());
            machines[sink].balance = eu(0);
            machines[source].balance = eu(32);
        });
    }
    assert_eq!(seen, [0, 0, 32, 32, 32]);
    assert_eq!(held[3..], [0, 0]);
    let engine = rig.glue.engine().unwrap();
    assert_eq!(engine.metrics().endpoints, 2);
    assert_eq!(engine.topology().metrics().chunk_loads, 1);
    // 一次区块加载扫一次；三个方块实体各采样一次。
    assert_eq!(rig.world.scans, 1);
    assert_eq!(engine.topology().metrics().sampled_positions, 3);
}

// 放置 / 破坏后拓扑增量更新。
// Java GameTest: EnergyEngineRegressionGameTests.cableEffectsUseActualPacketAndPreserveRealFuseProtection
//   的前半（lossless）：朝东的 MFE（存着 1 EU，包 512）→ 一格锡线 → 朝东的 BatBox；16 tick 后
//   `source.getAmount() == 0 && sink.getAmount() == 1`。这里线是后放上去的，再拆掉。
// Java: PlatformTopology.onNeighbours：一次邻居更新排 7 次采样（那个位置和六个被通知的邻居）；
//   放一格线不重新扫描区块（`onChunkLoad` 才排整区块扫描）。
#[test]
fn placing_and_breaking_a_cable_updates_the_topology_incrementally() {
    let mut rig = Rig::new(LineLoss::Lossless);
    rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
    rig.tick(|_| {});
    rig.place([0, 1, 1], MACHINE);
    rig.place([2, 1, 1], MACHINE);
    let source = rig.machine([0, 1, 1], storage_facing_east(4_000_000, 512), 1);
    let sink = rig.machine([2, 1, 1], storage_facing_east(40_000, 32), 0);
    let run = |rig: &mut Rig| {
        for _ in 0..16 {
            rig.tick(|_| {});
        }
    };
    let sampled = |rig: &Rig| {
        rig.glue
            .engine()
            .unwrap()
            .topology()
            .metrics()
            .sampled_positions
    };
    let conductors = |rig: &Rig| {
        let grid = rig.glue.engine().unwrap().grid(LevelId::OVERWORLD);
        grid.map_or(0, |grid| grid.conductors())
    };

    // 中间空着一格：不通。
    run(&mut rig);
    assert_eq!(rig.machines[sink].balance, eu(0));
    assert_eq!(rig.glue.engine().unwrap().metrics().endpoints, 2);

    let before = sampled(&rig);
    rig.place([1, 1, 1], CABLE);
    run(&mut rig);
    assert_eq!(rig.machines[source].balance, eu(0));
    assert_eq!(rig.machines[sink].balance, eu(1));
    assert_eq!(conductors(&rig), 1);
    assert_eq!(sampled(&rig) - before, 7);

    let before = sampled(&rig);
    rig.destroy([1, 1, 1]);
    // 拆掉的线也是晚一帧才从路由里拿掉（Java: `WorldGrid.apply` 只在发布时改路由）；等它发布了再给源
    // 充电。发布之前的那一帧旧路由还在不在送电，Java 那边没有核对过，这里不断言。
    for _ in 0..4 {
        rig.tick(|_| {});
    }
    assert_eq!(conductors(&rig), 0);
    rig.machines[source].balance = eu(1);
    run(&mut rig);
    assert_eq!(rig.machines[source].balance, eu(1));
    assert_eq!(rig.machines[sink].balance, eu(1));
    assert_eq!(conductors(&rig), 0);
    assert_eq!(sampled(&rig) - before, 7);
    // 从头到尾只有区块加载的那一次整区块扫描。
    assert_eq!(rig.world.scans, 1);
    assert_eq!(rig.glue.engine().unwrap().metrics().endpoints, 2);
}

// 结算顺序里“排在别的模组之后”的那一半：本模组的 `level_tick_post` 声明了负的监听优先级；变压器的
//   潜行右键（`right_click_block`）声明了正的优先级，排在别的模组之前；别的 hook 都是默认的 0。
// Java: IndependentSiEnergy.afterLevel `@SubscribeEvent(priority = EventPriority.LOW)`、
//   interact `@SubscribeEvent(priority = EventPriority.HIGHEST)`；别的监听没有写优先级。
#[test]
fn the_settlement_listens_after_default_priority_mods() {
    let hooks = crate::hooks();
    let ordered = hooks.listeners().iter();
    let ordered = ordered.filter(|listener| listener.priority != 0 || listener.receive_cancelled);
    // `HookId` 不能比较，用模式匹配认它。
    let mut found: Vec<(&str, i32)> = ordered
        .map(|listener| match listener.hook {
            Some(mod_api::HookId::LevelTickPost) => ("level_tick_post", listener.priority),
            Some(mod_api::HookId::RightClickBlock) => ("right_click_block", listener.priority),
            _ => ("other", listener.priority),
        })
        .collect();
    found.sort_unstable();
    let expected = [
        ("level_tick_post", SETTLE_LISTENER_PRIORITY),
        ("right_click_block", INTERACT_LISTENER_PRIORITY),
    ];
    assert_eq!(found, expected);
    // 负数排在默认优先级（0）之后，正数排在它之前。
    const { assert!(SETTLE_LISTENER_PRIORITY < 0 && INTERACT_LISTENER_PRIORITY > 0) };
}

// 缺口 13 的补救。期望值：Java 版在 END 结算时直接改方块实体的储能，所以任何时候存盘，汇是 32、源是 0
//   （Java GameTest: EnergyRecoveryGameTests.independentCircuitKeepsRunningDuringRepeatedEdits 的
//   `sink.stored() == 32`）。这里方块实体自己最后写进存档的是结算之前的数（汇 0、源 32），胶水写回之后
//   要和 Java 一样。三种时机：区块不再 tick 方块、维度这一帧没有 tick、服务器开始停止。
#[test]
fn the_last_settlement_is_written_back_when_block_entities_stop_ticking() {
    let pending = |rig: &Rig, at: usize| rig.glue.take_delta(rig.level(), rig.machines[at].pos);
    let check = |rig: &mut Rig, source: usize, sink: usize| {
        assert_eq!(rig.world.saved_energy(rig.machines[sink].pos), 0);
        assert_eq!(rig.world.saved_energy(rig.machines[source].pos), 32);
        assert_eq!(rig.flush(), Losses::default());
        assert_eq!(rig.world.saved_energy(rig.machines[sink].pos), 32);
        assert_eq!(rig.world.saved_energy(rig.machines[source].pos), 0);
        // 交出去的不会再交一次。
        assert!(pending(rig, sink).is_zero() && pending(rig, source).is_zero());
        assert!(!rig.glue.has_jobs());
    };

    // 票据等级从 31（实体 tick）降到 33（加载着但不 tick）。
    let (mut rig, source, sink) = Rig::steady_pair();
    assert_eq!(pending(&rig, sink).credit, eu(32));
    let level = rig.level();
    rig.glue
        .ticket_level(&mut rig.world, level, [0, 0], Some(31), Some(33));
    check(&mut rig, source, sink);
    // 别的区块、或者还在 tick 的等级变化不触发。
    rig.glue
        .ticket_level(&mut rig.world, level, [9, 9], Some(31), None);
    rig.glue
        .ticket_level(&mut rig.world, level, [0, 0], Some(33), Some(31));
    assert!(!rig.glue.has_jobs());

    // 维度不 tick 了（没有玩家）：只有服务器 tick 还在走。
    let (mut rig, source, sink) = Rig::steady_pair();
    rig.glue.server_tick_end(&mut rig.world);
    check(&mut rig, source, sink);
    rig.glue.server_tick_end(&mut rig.world);
    assert!(!rig.glue.has_jobs());

    // 服务器开始停止；停止之后引擎没了。
    let (mut rig, source, sink) = Rig::steady_pair();
    rig.glue.server_stopping();
    check(&mut rig, source, sink);
    rig.glue.server_stopped(&mut rig.world);
    assert!(rig.glue.engine().is_none() && rig.glue.is_idle());
    assert_eq!(rig.glue.losses(), Losses::default());
}

// 缺口 13 补救不了的两种情况要记下来，不悄悄丢：区块卸载事件里还没对账的（Horizon 文档：这时对方块实体
//   的改动不进存档），和写回时方块实体已经不在的。数字是上一条测试里那一次结算的 32 EU。
#[test]
fn what_cannot_be_written_back_is_counted() {
    let (mut rig, _, _) = Rig::steady_pair();
    rig.glue.chunk_unload(&mut rig.world, OVERWORLD, [0, 0]);
    assert!(!rig.glue.has_jobs());
    let lost = rig.glue.losses();
    assert_eq!((lost.entries, lost.credit, lost.debit), (2, eu(32), eu(32)));

    let (mut rig, _, sink) = Rig::steady_pair();
    let level = rig.level();
    rig.glue
        .ticket_level(&mut rig.world, level, [0, 0], Some(32), None);
    let gone = rig.machines[sink].pos;
    rig.world.clear(gone);
    let lost = rig.flush();
    assert_eq!((lost.entries, lost.credit, lost.debit), (1, eu(32), eu(0)));
    assert_eq!(rig.glue.losses(), lost);
}

// 一种方块也没登记时（现在游戏里就是这样）胶水什么都不做：不扫描区块、不排队。
#[test]
fn nothing_registered_means_nothing_runs() {
    let mut glue = EnergyGlue::new(EnergyMode::DEFAULT);
    glue.attach();
    assert!(glue.is_idle());
    let mut world = TestWorld::default();
    world.put([1, 2, 1], MACHINE);
    let level = world.host.level.level();
    glue.chunk_load(&mut world, OVERWORLD, [0, 0]);
    glue.neighbor_notify(LevelDimension::Overworld, [1, 2, 1], Some(MACHINE), None);
    glue.level_tick_post(&mut world, level);
    glue.server_tick_end(&mut world);
    assert_eq!(world.scans, 0);
    let metrics = glue.engine().unwrap().topology().metrics();
    assert_eq!((metrics.queued, metrics.chunk_loads), (0, 0));
}

// AGENTS.md 的目标“每 tick 不分配内存”，量的是胶水 + 引擎（世界是替身，不含 Horizon 自己的开销）。
//   期望值 0 是本移植自己的要求。稳定送电时连续 20 个 tick 不分配，其间每个 tick 都有提交。
#[test]
fn a_steady_tick_through_the_glue_does_not_allocate() {
    let (mut rig, source, sink) = Rig::steady_pair();
    let step = |rig: &mut Rig| {
        rig.tick_with(false, |machines| {
            machines[sink].balance = eu(0);
            machines[source].balance = eu(32);
        });
    };
    step(&mut rig);
    let before = rig.glue.engine().unwrap().metrics().commits;
    let allocations = count_allocations(|| {
        for _ in 0..20 {
            step(&mut rig);
        }
    });
    assert_eq!(rig.glue.engine().unwrap().metrics().commits - before, 20);
    assert_eq!(allocations, 0);
    assert!(!rig.glue.has_jobs());
}
// 变压器和特殊导线经过胶水的测试在 `tests/independent.rs`，过压效果的在 `tests/effects.rs`，
// 让每个文件不超过 600 行。
mod effects;
mod independent;
