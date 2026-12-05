//! `PlatformTopology` 的测试。期望值来自 Java GameTest 的断言，或者 PlatformTopology.java 的类注释
//! （每条测试写了是哪一个）。世界是一张假的表：哪些区块加载着、哪些位置有什么方块。

use std::collections::BTreeMap;

use super::*;

/// Java GameTest 里的维度只有一个；这里用一个数字当维度。
const LEVEL: u8 = 0;
/// 玻璃纤维线每格的损耗。
// Java GameTest: EnergyEngineRegressionGameTests.positionFloodCompactsIntoChunksAndForgetsRemovedWires
//   `new PlatformTopology(server, Map.of(cable, 25L), …)`
const GLASS_LOSS: i64 = 25;

#[derive(Clone, Copy)]
struct Placed {
    loss: Option<i64>,
    block_entity: bool,
}

#[derive(Default)]
struct World {
    loaded: BTreeMap<(u8, Chunk), u64>,
    blocks: BTreeMap<(u8, Position), Placed>,
    next_token: u64,
    /// 观察者收到的 `position` 回调。
    positions: Vec<Position>,
    removed_chunks: Vec<Chunk>,
    removed_levels: Vec<u8>,
    /// `position` 回调在这些位置上失败（附属模组的方块实体抛异常）。
    failing: Vec<Position>,
    /// 观察者只对这些区块里的邻居事件感兴趣；空表 = 都感兴趣。
    interesting: Vec<Chunk>,
}

impl World {
    fn load(&mut self, chunk: Chunk) {
        self.next_token += 1;
        self.loaded.insert((LEVEL, chunk), self.next_token);
    }

    fn unload(&mut self, chunk: Chunk) {
        self.loaded.remove(&(LEVEL, chunk));
    }

    fn cable(&mut self, at: Position) {
        self.blocks.insert(
            (LEVEL, at),
            Placed {
                loss: Some(GLASS_LOSS),
                block_entity: true,
            },
        );
    }

    /// 一台不是导线的机器（有方块实体）。
    fn machine(&mut self, at: Position) {
        self.blocks.insert(
            (LEVEL, at),
            Placed {
                loss: None,
                block_entity: true,
            },
        );
    }

    fn air(&mut self, at: Position) {
        self.blocks.remove(&(LEVEL, at));
    }
}

impl TopologyHost<u8> for World {
    fn chunk(&mut self, level: u8, chunk: Chunk) -> Option<ChunkToken> {
        self.loaded.get(&(level, chunk)).copied().map(ChunkToken)
    }

    fn block_entity_positions(&mut self, level: u8, chunk: Chunk, out: &mut Vec<Position>) {
        for ((other, at), block) in &self.blocks {
            if *other == level && at.chunk() == chunk && block.block_entity {
                out.push(*at);
            }
        }
    }

    fn sample(&mut self, level: u8, at: Position) -> Sampled {
        match self.blocks.get(&(level, at)) {
            Some(block) => Sampled {
                loss: block.loss,
                has_block_entity: block.block_entity,
            },
            None => Sampled {
                loss: None,
                has_block_entity: false,
            },
        }
    }

    fn position(&mut self, _: u8, at: Position) -> Result<(), TopologyError> {
        if self.failing.contains(&at) {
            return Err(TopologyError::new("addon failure"));
        }
        self.positions.push(at);
        Ok(())
    }

    fn chunk_removed(&mut self, _: u8, chunk: Chunk) -> Result<(), TopologyError> {
        self.removed_chunks.push(chunk);
        Ok(())
    }

    fn level_removed(&mut self, level: u8) {
        self.removed_levels.push(level);
    }

    fn interested(&mut self, _: u8, at: Position) -> bool {
        self.interesting.is_empty() || self.interesting.contains(&at.chunk())
    }
}

fn contains(topology: &mut PlatformTopology<u8>, at: Position) -> bool {
    topology.snapshot(LEVEL).unwrap().contains(at)
}

/// 一个服务器 tick：维度 tick 之后排一次，服务器 tick 之后再排一次。
/// Java: `onLevelTick(LevelTickEvent.Post)` + `onTick(ServerTickEvent.Post)`
fn tick(topology: &mut PlatformTopology<u8>, world: &mut World, now: i64) {
    topology.drain(world, now, Some(LEVEL));
    topology.drain(world, now, None);
}

// Java GameTest: EnergyEngineRegressionGameTests.positionFloodCompactsIntoChunksAndForgetsRemovedWires
//   `new PlatformTopology(server, Map.of(cable, 25L), 10_000, 32, 32, 128)`；两根导线发布之后拆掉一根，
//   同一个区块里 400 个位置的 `changed`：断言 `metrics().queued() <= 32`、`queueCompactions() > 0`，
//   之后 `ready`，快照里有留下的那根、没有拆掉的那根。
#[test]
fn a_position_flood_compacts_into_chunks_and_forgets_removed_wires() {
    let mut world = World::default();
    world.load((0, 0));
    let (removed, kept) = (Position::new(1, 1, 1), Position::new(2, 1, 1));
    world.cable(removed);
    world.cable(kept);
    let mut topology = PlatformTopology::new(10_000, 32, 32, 128, false).unwrap();
    topology.changed(&mut world, LEVEL, removed);
    topology.changed(&mut world, LEVEL, kept);
    for now in 0..8 {
        tick(&mut topology, &mut world, now);
    }
    assert!(topology.ready(LEVEL));
    assert!(contains(&mut topology, removed));

    world.air(removed);
    for i in 0..400 {
        let at = Position::new(i % 16, 1 + i / 256, i / 16 % 16);
        topology.changed(&mut world, LEVEL, at);
    }
    assert!(topology.metrics().queued <= 32);
    assert!(topology.queue_compactions() > 0);
    assert!(!topology.ready(LEVEL));

    for now in 8..35 {
        tick(&mut topology, &mut world, now);
    }
    assert!(topology.ready(LEVEL));
    assert!(contains(&mut topology, kept));
    assert!(!contains(&mut topology, removed));
}

/// Java GameTest: EnergyRecoveryGameTests.queueRecovery
///   `new PlatformTopology(server, Map.of(glass, 25L), 10000, 16, 3, 16)`；9 根导线各在一个区块里，
///   逐个 `changed`：断言 `recoveryMetrics().rebuilds() > 0`；之后每个 tick `metrics().queued() <= 3`；
///   最后 `ready`，快照里每根都在（`unload_during_recovery` 时第一根不在）。
fn queue_recovery(unload_during_recovery: bool) {
    let mut world = World::default();
    let positions: Vec<Position> = (0..9).map(|i| Position::new(512 + i * 16, 2, 0)).collect();
    for &at in &positions {
        world.load(at.chunk());
        world.cable(at);
    }
    let mut topology = PlatformTopology::new(10_000, 16, 3, 16, false).unwrap();
    for &at in &positions {
        topology.changed(&mut world, LEVEL, at);
    }
    assert!(topology.recovery_metrics().rebuilds > 0);
    assert!(!topology.operational(LEVEL));
    if unload_during_recovery {
        // Java 测试只把卸载事件喂给这个拓扑，区块其实还在。
        topology.on_chunk_unload(&mut world, LEVEL, positions[0].chunk());
    }
    for now in 0..95 {
        tick(&mut topology, &mut world, now);
        assert!(topology.metrics().queued <= 3, "tick {now}");
    }
    assert!(topology.ready(LEVEL), "{:?}", topology.recovery_metrics());
    for (index, &at) in positions.iter().enumerate() {
        let expected = !(unload_during_recovery && index == 0);
        assert_eq!(contains(&mut topology, at), expected, "wire {index}");
    }
}

// Java GameTest: EnergyRecoveryGameTests.distinctChunkOverflowRebuildsWithABoundedQueue
#[test]
fn a_distinct_chunk_overflow_rebuilds_with_a_bounded_queue() {
    queue_recovery(false);
}

// Java GameTest: EnergyRecoveryGameTests.rebuildDoesNotResurrectAChunkUnloadedDuringRecovery
#[test]
fn a_rebuild_does_not_resurrect_a_chunk_unloaded_during_recovery() {
    queue_recovery(true);
}

// Java GameTest: Round11532GameTests.errorRebuildsBackOff
//   第 2 tick 连着 `rebuild` 两次：`rebuilds() == 1`、`!operational(level)`；第 40 tick `rebuilds() == 2`。
#[test]
fn error_rebuilds_back_off() {
    let mut world = World::default();
    let mut topology = PlatformTopology::new(10_000, 16, 32, 128, false).unwrap();
    tick(&mut topology, &mut world, 1);
    topology.rebuild(&mut world, LEVEL, "first", 2);
    topology.rebuild(&mut world, LEVEL, "second", 2);
    assert_eq!(topology.recovery_metrics().rebuilds, 1);
    assert!(!topology.operational(LEVEL));
    // Java: rebuild `backoff[2] = now + Math.min(1200L, 20L << Math.min(6, backoff[0] - 1))`：第一次之后等 20 tick。
    for now in 2..22 {
        tick(&mut topology, &mut world, now);
        assert_eq!(topology.recovery_metrics().rebuilds, 1, "tick {now}");
        assert!(!topology.operational(LEVEL), "tick {now}");
    }
    tick(&mut topology, &mut world, 22);
    assert_eq!(topology.recovery_metrics().rebuilds, 2);
    assert_eq!(topology.recovery_metrics().last_reason, "second");
    assert!(topology.ready(LEVEL));
    // 第二次之后翻倍：等 40 tick。
    topology.rebuild(&mut world, LEVEL, "third", 23);
    assert_eq!(topology.recovery_metrics().rebuilds, 2);
    tick(&mut topology, &mut world, 61);
    assert_eq!(topology.recovery_metrics().rebuilds, 2);
    tick(&mut topology, &mut world, 62);
    assert_eq!(topology.recovery_metrics().rebuilds, 3);
}

// Java: PlatformTopology.java 类注释 “Scan algorithm and limits”：取出一条改动占一个单位；区块扫描里
//   每多采样一个位置占一个单位；`LoadChunk` 自己那个单位花在取位置表上，`ScanChunk` 的那个单位算在
//   它的第一个位置上。所以每 tick 4 个单位、10 个方块实体：第一个 tick 采样 3 个，之后每 tick 4 个。
//   扫描没完时区块和维度都不就绪。
#[test]
fn a_chunk_scan_continues_across_ticks_within_the_work_budget() {
    let mut world = World::default();
    world.load((0, 0));
    for x in 0..10 {
        world.cable(Position::new(x, 5, 0));
    }
    let mut topology = PlatformTopology::new(10_000, 32, 64, 4, false).unwrap();
    topology.on_chunk_load(&mut world, LEVEL, (0, 0));
    assert!(!topology.chunk_ready(LEVEL, (0, 0)));
    tick(&mut topology, &mut world, 1);
    assert_eq!(topology.metrics().sampled_positions, 3);
    assert!(!topology.chunk_ready(LEVEL, (0, 0)) && !topology.ready(LEVEL));
    // 别的区块不受影响。
    assert!(topology.chunk_ready(LEVEL, (5, 5)));
    tick(&mut topology, &mut world, 2);
    assert_eq!(topology.metrics().sampled_positions, 7);
    tick(&mut topology, &mut world, 3);
    assert_eq!(topology.metrics().sampled_positions, 10);
    assert!(topology.chunk_ready(LEVEL, (0, 0)) && topology.ready(LEVEL));
    assert_eq!(topology.snapshot(LEVEL).unwrap().size(), 10);
    assert_eq!(world.positions.len(), 10);
}

// Java: 类注释 “Chunk-loading rules”：区块不在时，区块改动变成 `DEFERRED_LOAD` 之后再试，它不挡
//   `ready` / `chunkReady`；等之前先移除这个区块旧的索引项。位置改动遇到不在的区块就丢掉。
#[test]
fn a_missing_chunk_defers_its_load_without_blocking_the_level() {
    let mut world = World::default();
    let at = Position::new(40, 3, 40);
    world.cable(at);
    let mut topology = PlatformTopology::new(10_000, 32, 64, 16, false).unwrap();
    topology.on_chunk_load(&mut world, LEVEL, at.chunk());
    assert!(!topology.ready(LEVEL));
    // 这里一次只排一遍（`drain` 一次），好数清楚每一遍做了什么；`tick` 助手一个 tick 排两遍。
    topology.drain(&mut world, 1, None);
    assert_eq!(topology.metrics().deferred_loads, 1);
    assert_eq!(world.removed_chunks, [at.chunk()]);
    assert!(topology.ready(LEVEL) && topology.chunk_ready(LEVEL, at.chunk()));
    assert_eq!(topology.metrics().queued, 1);
    // 一直不在：每排一遍再试一次（`apply` 里 `deferredLoads++` 后重新入队），不重复通知观察者。
    topology.drain(&mut world, 2, None);
    assert_eq!(topology.metrics().deferred_loads, 2);
    assert_eq!(world.removed_chunks.len(), 1);

    world.load(at.chunk());
    tick(&mut topology, &mut world, 3);
    assert!(topology.ready(LEVEL));
    assert!(contains(&mut topology, at));

    // 位置改动遇到不在的区块：丢掉，并移除这个区块的索引项。
    world.unload(at.chunk());
    topology.changed(&mut world, LEVEL, at);
    tick(&mut topology, &mut world, 4);
    assert_eq!(topology.metrics().queued, 0);
    assert!(!contains(&mut topology, at));
}

// Java: `quarantine` 的注释：回调失败的区块被隔离（它不 `chunkReady`，维度不 `ready`，别的区块照常）；
//   20 tick 后重试，还失败就再等 20 tick；成功的区块改动解除隔离。
// Java GameTest: EnergyRecoveryGameTests.badAddonIsQuarantinedThenRecoversWithoutStoppingOtherChunks
//   断言 `isolatedFailures()` 增加、别的区块不受影响、修好之后重新接入（那个测试跑的是整个引擎）。
#[test]
fn a_failing_chunk_is_quarantined_and_retried_every_20_ticks() {
    let mut world = World::default();
    let (good, bad) = (Position::new(1, 2, 1), Position::new(49, 2, 1));
    world.load(good.chunk());
    world.load(bad.chunk());
    world.cable(good);
    world.machine(bad);
    world.failing.push(bad);
    let mut topology = PlatformTopology::new(10_000, 32, 64, 64, false).unwrap();
    topology.on_chunk_load(&mut world, LEVEL, good.chunk());
    topology.on_chunk_load(&mut world, LEVEL, bad.chunk());
    tick(&mut topology, &mut world, 10);
    assert_eq!(topology.recovery_metrics().isolated_failures, 1);
    assert_eq!(topology.recovery_metrics().last_reason, "addon failure");
    assert!(!topology.chunk_ready(LEVEL, bad.chunk()) && !topology.ready(LEVEL));
    assert!(topology.chunk_ready(LEVEL, good.chunk()) && topology.operational(LEVEL));
    assert!(topology.worlds[&LEVEL].contains_registered(good));

    // 第 30 tick 重试，还是失败：只记第一次。
    for now in 11..=30 {
        tick(&mut topology, &mut world, now);
    }
    assert_eq!(topology.recovery_metrics().isolated_failures, 1);
    assert_eq!(topology.recovery_metrics().quarantined_chunks, 1);
    world.failing.clear();
    for now in 31..50 {
        tick(&mut topology, &mut world, now);
        assert!(!topology.ready(LEVEL), "tick {now}");
    }
    tick(&mut topology, &mut world, 50);
    assert!(topology.ready(LEVEL));
    assert_eq!(topology.recovery_metrics().quarantined_chunks, 0);
    assert_eq!(world.positions.last(), Some(&bad));
}

// Java: `onNeighbours`：变了的位置和每个被通知的邻居各一次采样（六面都通知时 7 次）；
//   0.1.11.23：观察者不感兴趣的事件不排采样，记进 `filteredSignals`。
//   `sample`：登记过的导线方块没有方块实体时抛 "Registered conductor requires a block entity"。
#[test]
fn neighbour_events_sample_seven_positions_unless_filtered() {
    let mut world = World::default();
    world.load((0, 0));
    world.load((10, 10));
    world.interesting.push((0, 0));
    let at = Position::new(5, 5, 5);
    world.cable(at);
    let mut topology = PlatformTopology::new(10_000, 32, 64, 64, false).unwrap();
    topology.on_neighbours(&mut world, LEVEL, Position::new(165, 5, 165), None);
    assert_eq!(
        (topology.metrics().queued, topology.filtered_signals()),
        (0, 1)
    );
    topology.on_neighbours(&mut world, LEVEL, at, None);
    assert_eq!(topology.metrics().queued, 7);
    // 同一个位置再来一次：换掉原来那条，不多占队列。跳过一面时少一个邻居。
    topology.on_neighbours(&mut world, LEVEL, at, Some(1));
    assert_eq!(topology.metrics().queued, 7);
    assert_eq!(topology.metrics().block_signals, 3);
    tick(&mut topology, &mut world, 1);
    assert_eq!(topology.metrics().sampled_positions, 7);
    assert!(contains(&mut topology, at));

    world.blocks.get_mut(&(LEVEL, at)).unwrap().block_entity = false;
    topology.changed(&mut world, LEVEL, at);
    tick(&mut topology, &mut world, 2);
    assert_eq!(
        topology.recovery_metrics().last_reason,
        "Registered conductor requires a block entity"
    );
    assert!(!topology.chunk_ready(LEVEL, (0, 0)));
}

// Java: `onTicketLevel`：只有“可访问”变了才排工作（`ChunkLevel.fullStatus(level) != INACCESSIBLE`，
//   即等级 <= 33）；`onChunkUnload` 取消这个区块排着的加载和采样；`onLevelUnload` 关掉维度的索引。
#[test]
fn ticket_levels_unloads_and_level_unload_follow_the_chunk_lifecycle() {
    let mut world = World::default();
    let at = Position::new(3, 3, 3);
    world.load((0, 0));
    world.cable(at);
    let mut topology = PlatformTopology::new(10_000, 32, 64, 64, true).unwrap();
    // 33 → 31：一直可访问，不排工作。
    topology.on_ticket_level(&mut world, LEVEL, (0, 0), Some(33), Some(31));
    assert_eq!(
        (
            topology.metrics().queued,
            topology.metrics().accessibility_changes
        ),
        (0, 0)
    );
    topology.on_ticket_level(&mut world, LEVEL, (0, 0), None, Some(33));
    assert_eq!(
        (
            topology.metrics().queued,
            topology.metrics().accessibility_changes
        ),
        (1, 1)
    );
    tick(&mut topology, &mut world, 1);
    // 观察者自己维护索引：拓扑只数导线位置（一个维度），不给快照。
    assert_eq!(topology.metrics().dimensions, 1);
    assert_eq!(world.positions, [at]);
    assert!(topology.ready(LEVEL) && topology.snapshot(LEVEL).is_err());

    // 34 = 不可访问：排一次移除；排着的采样被取消。
    topology.changed(&mut world, LEVEL, at);
    topology.on_ticket_level(&mut world, LEVEL, (0, 0), Some(33), Some(34));
    assert_eq!(topology.metrics().queued, 1);
    world.removed_chunks.clear();
    tick(&mut topology, &mut world, 2);
    assert_eq!(world.removed_chunks, [(0, 0)]);
    assert_eq!(world.positions.len(), 1);

    topology.on_chunk_load(&mut world, LEVEL, (0, 0));
    topology.on_level_unload(&mut world, LEVEL);
    assert_eq!(topology.metrics().queued, 1);
    assert!(!topology.operational(LEVEL));
    tick(&mut topology, &mut world, 3);
    assert_eq!(world.removed_levels, [LEVEL]);
    assert_eq!(topology.metrics().dimensions, 0);
    assert!(topology.operational(LEVEL));

    topology.close(&mut world);
    assert!(!topology.operational(LEVEL) && topology.metrics().closed);
    topology.on_chunk_load(&mut world, LEVEL, (0, 0));
    assert_eq!(topology.metrics().queued, 0);
}

// Java: 构造函数 `maximumNodes <= 0 || maximumNodes > (Integer.MAX_VALUE - 1) / 6 || maximumSources <= 0
//   || maximumQueued <= 0 || workPerTick <= 0` 抛 "Positive limits and nonnegative conductor losses required"。
#[test]
fn limits_must_be_positive() {
    let limit = (i32::MAX as usize - 1) / 6;
    assert!(PlatformTopology::<u8>::new(limit, 1, 1, 1, false).is_ok());
    for (nodes, sources, queued, work) in [
        (0, 1, 1, 1),
        (limit + 1, 1, 1, 1),
        (1, 0, 1, 1),
        (1, 1, 0, 1),
        (1, 1, 1, 0),
    ] {
        let error = PlatformTopology::<u8>::new(nodes, sources, queued, work, false).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Positive limits and nonnegative conductor losses required"
        );
    }
}
