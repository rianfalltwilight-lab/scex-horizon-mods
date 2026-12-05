//! 过压效果经过胶水的测试：引擎排出来的效果怎么核对、怎么做到世界上、做完怎么告诉引擎。
//! 世界是上一层的替身 [`TestWorld`]（声音真的经过 `testing::FakeHost` 的 `LevelRef::play_sound`）；
//! `effect_host.rs`（Horizon 的实现）测不到。期望值的来源写在每条测试上；GameTest 都在 lossless 下跑。

use super::*;
use crate::core::api::energy::storage::CableTier;
use crate::core::platform::energy::effects::{
    BLAST_SOUND, BURN_SOUND, EffectJob, blast_neighbours,
};
use crate::core::platform::energy::independent::CableKind;
use crate::core::platform::energy::small_blast_field::SmallBlastField;
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::protection_relay::Kind;
use crate::core::runtime::energy::independent_si_energy::Effect;

// Java: common/energy/BuiltinEnergyProfiles.java 的方块 ID（CONDUCTORS、MEASURED_BLAST_CABLES）。
const TIN: &str = "mio_icif:wiring/cable/block_tin_cable";
const TIN_1: &str = "mio_icif:wiring/cable/block_tin_cable_1";
const GOLD_1: &str = "mio_icif:wiring/cable/block_gold_cable_1";
const GOLD_2: &str = "mio_icif:wiring/cable/block_gold_cable_2";
const STORAGE: &str = "mio_icif:test_storage";

/// 带着真实线缆登记的装置：锡线（LV，0 / 1 层）、`block_gold_cable_*`（HV，1 / 2 层）。
// Java: BuiltinEnergyProfiles.CONDUCTORS（锡 200、gold 400 毫 EU / 格）、MEASURED_BLAST_CABLES
//       （`block_tin_cable_1`、`block_gold_cable_1` 在里面，`block_tin_cable`、`block_gold_cable_2` 不在）；
//       mio_icif_block_wire.getBareCounterpart（同一等级、少一层）
fn rig() -> Rig {
    let mode = EnergyMode {
        line_loss: LineLoss::Lossless,
        ..EnergyMode::DEFAULT
    };
    let mut glue = EnergyGlue::new(mode);
    let nodes = glue.nodes_mut();
    let cable = |tier, layers, loss| NodeProfile::cable(tier, layers, loss).unwrap();
    let tin = nodes.register(TIN, cable(CableTier::Lv, 0, 200)).unwrap();
    let tin_1 = cable(CableTier::Lv, 1, 200).measured_blast();
    let tin_1 = nodes.register(TIN_1, tin_1).unwrap();
    let gold_1 = cable(CableTier::Hv, 1, 400).measured_blast();
    let gold_1 = nodes.register(GOLD_1, gold_1).unwrap();
    let gold_2 = nodes
        .register(GOLD_2, cable(CableTier::Hv, 2, 400))
        .unwrap();
    nodes.set_bare_counterpart(tin_1, tin).unwrap();
    nodes.set_bare_counterpart(gold_2, gold_1).unwrap();
    nodes.register(STORAGE, NodeProfile::ENDPOINT).unwrap();
    glue.attach();
    let mut rig = Rig {
        glue,
        world: TestWorld::default(),
        machines: Vec::new(),
    };
    rig.glue.chunk_load(&mut rig.world, OVERWORLD, [0, 0]);
    rig
}

/// 朝东的储能方块；`limit` 是它一个包的上限（它的等级的额定电压）。
fn storage(capacity: i64, packet: i64) -> PortSpec {
    PortSpec {
        packet_limit: packet,
        ..storage_facing_east(capacity, packet)
    }
}

/// 放开锁之后的那一步：把排着的效果做到世界上，再把结果告诉引擎。返回这一批做了哪些事。
/// 世界被拿掉的方块像游戏里一样引出 `block_changed` 和 `neighbor_notify`。
fn flush_effects(rig: &mut Rig) -> Vec<EffectJob> {
    if !rig.glue.has_effect_jobs() {
        return Vec::new();
    }
    let mut batch = rig.glue.take_effect_jobs();
    let before: Vec<[i32; 3]> = rig.world.blocks.keys().copied().collect();
    apply_effects(&mut rig.world, &mut batch);
    for pos in before {
        if !rig.world.blocks.contains_key(&pos) {
            rig.notify(pos, AIR);
        }
    }
    let jobs = batch.jobs.clone();
    rig.glue.finish_effects(&mut rig.world, batch);
    jobs
}

/// 一个 tick，两次引擎调用之后各做一次效果。
fn tick(rig: &mut Rig, done: &mut Vec<EffectJob>) {
    let level = rig.level();
    rig.glue.level_tick_pre(&mut rig.world, level);
    done.extend(flush_effects(rig));
    for machine in &mut rig.machines {
        let delta = rig.glue.take_delta(level, machine.pos);
        let credited = machine.balance.try_add(delta.credit).unwrap();
        machine.balance = credited.try_sub(delta.debit).unwrap();
    }
    for index in 0..rig.machines.len() {
        let (pos, spec, balance) = {
            let machine = &rig.machines[index];
            (machine.pos, machine.spec, machine.balance)
        };
        // 炸掉的机器没有方块实体了，不再报状态。
        if rig.world.blocks.contains_key(&pos) {
            rig.glue.publish(&mut rig.world, level, pos, spec, balance);
        }
    }
    rig.glue.level_tick_post(&mut rig.world, level);
    done.extend(flush_effects(rig));
    rig.glue.server_tick_end(&mut rig.world);
    rig.world.time += 1;
}

fn sounds(rig: &Rig) -> Vec<(String, f32, f32)> {
    let played = rig.world.host.sounds.iter();
    played
        .map(|sound| (sound.sound.clone(), sound.volume, sound.pitch))
        .collect()
}

// Java: NodeProfile::cable 的四个读数。
//   导体击穿：CableTier.conductorBreakdownEnergy（LV 33、HV 513；BuiltinEnergyProfiles.FUSE_LIMITS
//   的 33 / 513 和它相同）；绝缘击穿：LV–IV 是 9001；吸收值：
// Java GameTest: CableAlignmentGameTests.materialLayersSurviveReloadAndStripOneAtATime
//   （`block_tin_cable` 8、`block_tin_cable_1` 32、`block_gold_cable_1` 128、`block_gold_cable_2` 512）；
//   通电显示：AbstractWireBlockEntity.showsPower（裸线、而且这个等级会电人）。
//   特殊导线：IV 的导体击穿上限 8193，没有绝缘那一面。
#[test]
fn cable_profiles_carry_the_java_limits() {
    let limits = |tier, layers| NodeProfile::cable(tier, layers, 200).unwrap().limits;
    let bare = limits(CableTier::Lv, 0);
    assert_eq!(bare.fuse, Some(33));
    let insulation = bare.insulation.unwrap();
    assert_eq!(
        (
            insulation.breakdown,
            insulation.absorption,
            insulation.shows_power
        ),
        (9001.0, 8.0, true)
    );
    let insulated = limits(CableTier::Lv, 1).insulation.unwrap();
    assert_eq!((insulated.absorption, insulated.shows_power), (32.0, false));
    assert_eq!(limits(CableTier::Hv, 1).fuse, Some(513));
    assert_eq!(
        limits(CableTier::Hv, 1).insulation.unwrap().absorption,
        128.0
    );
    assert_eq!(
        limits(CableTier::Hv, 2).insulation.unwrap().absorption,
        512.0
    );
    // 玻璃纤维线（IV、0 层）不电人，通电也不显示。
    let glass = limits(CableTier::Iv, 0);
    assert_eq!(glass.fuse, Some(8193));
    assert!(!glass.insulation.unwrap().shows_power);
    // 层数超过这个等级允许的层数。
    assert!(NodeProfile::cable(CableTier::Lv, 2, 200).is_none());
    assert_eq!(
        NodeProfile::cable(CableTier::Lv, 1, 200)
            .unwrap()
            .cable_rating,
        32
    );

    let breaker = NodeProfile::special_cable(CableKind::Protective(Kind::Breaker)).limits;
    assert_eq!((breaker.fuse, breaker.insulation), (Some(8193), None));
}

// Java GameTest: Round11531GameTests.overvoltageIgnoresReceiverRoom（`meltInto(tin_cable_1, null)`）
//   (1,2,1) 朝东的 MFE（存 100000）→ (2,2,1) `block_tin_cable_1` → (3,2,1) 朝东的 BatBox（只剩 1 EU 的
//   空位）：线变成空气（"the tin cable did not melt"），BatBox 还在（"the cable did not protect the
//   BatBox"），没有掉落物（"a bare cable left …"）。
// Java: fuseConductors：`level.removeBlock(at, false)` + `cableBreakSound`（音量 1、音高 1）。
#[test]
fn a_melted_cable_is_removed_from_the_world_and_leaves_nothing() {
    let mut rig = rig();
    rig.place([1, 2, 1], STORAGE);
    rig.place([2, 2, 1], TIN_1);
    rig.place([3, 2, 1], STORAGE);
    rig.machine([1, 2, 1], storage(4_000_000, 512), 100_000);
    let sink = rig.machine([3, 2, 1], storage(40_000, 32), 40_000 - 1);
    let mut done = Vec::new();
    for _ in 0..12 {
        tick(&mut rig, &mut done);
    }
    let level = rig.level();
    let melted = EffectJob::Melt {
        level,
        id: LevelId::OVERWORLD,
        at: Position::new(2, 2, 1),
    };
    assert_eq!(done, [melted]);
    assert!(!rig.world.blocks.contains_key(&[2, 2, 1]));
    assert!(rig.world.blocks.contains_key(&[3, 2, 1]));
    assert!(rig.world.dropped.is_empty());
    assert_eq!(rig.machines[sink].balance, eu(40_000));
    assert_eq!(sounds(&rig), [(BURN_SOUND.0.to_owned(), 1.0, 1.0)]);
    let grid = rig.glue.engine().unwrap().grid(LevelId::OVERWORLD).unwrap();
    assert_eq!(grid.conductors(), 0);
    assert!(rig.glue.blast_log().is_empty());
}

// Java GameTest: FairGridGameTests.overvoltageStillDestroysLowTier
//   朝东的 MFSU（存 100000）紧贴着朝东的 MFE：20 tick 后 MFE 没了。
// Java: settlePlan 处理 `receiverPlan` 的循环：`level.removeBlock(at, false)`，
//   `playSound(GENERIC_EXPLODE, BLOCKS, 1.2F, 1.0F)`，`applySmallEntityBlast`（伤害来自
//   SmallBlastField，`explosion` 伤害类型，每点伤害推开 0.021875），`applySmallBlockBlast`（18 个
//   面 / 棱邻居里，爆炸抗性在 [0, 1] 的、或者“实测过”的线缆被拿掉；挖不动的不动；角上的不动），
//   `OverloadBlastLog.record`。
// 摆法是这里选的：MFE 上面一块泥土（抗性 0.5）、下面一块石头（抗性 6）、北面一块基岩（硬度 −1）、
//   南面一格 `block_tin_cable_1`（实测过的线缆）、西南棱上一格 `block_tin_cable`（没实测过，按登记
//   方块的抗性 6 算）、角上一块泥土；一头牛站在爆心正东 3 格。
#[test]
fn an_exploding_receiver_hurts_pushes_and_takes_weak_neighbours() {
    let mut rig = rig();
    let at = [2, 1, 2];
    rig.place([1, 1, 2], STORAGE);
    rig.place(at, STORAGE);
    rig.machine([1, 1, 2], storage(40_000_000, 2048), 100_000);
    rig.machine(at, storage(4_000_000, 512), 0);
    rig.world.terrain.insert([2, 2, 2], (0.5, 0.5, 1));
    rig.world.terrain.insert([2, 0, 2], (6.0, 1.5, 1));
    rig.world.terrain.insert([2, 1, 1], (0.0, -1.0, 0));
    rig.world.terrain.insert([3, 2, 3], (0.5, 0.5, 1));
    rig.place([2, 1, 3], TIN_1);
    rig.place([1, 1, 3], TIN);
    let cow = rig.world.spawn([5.5, 1.0, 2.5]);
    let mut done = Vec::new();
    for _ in 0..20 {
        tick(&mut rig, &mut done);
    }
    assert!(
        matches!(done[..], [EffectJob::Explode { at: exploded, .. }] if exploded == Position::new(2, 1, 2))
    );
    // MFE 没了；泥土和实测过的线缆没了；石头、基岩、没实测过的线缆、角上的泥土还在。
    assert!(!rig.world.blocks.contains_key(&at));
    assert!(!rig.world.terrain.contains_key(&[2, 2, 2]));
    assert!(!rig.world.blocks.contains_key(&[2, 1, 3]));
    assert!(rig.world.terrain.contains_key(&[2, 0, 2]));
    assert!(rig.world.terrain.contains_key(&[2, 1, 1]));
    assert!(rig.world.blocks.contains_key(&[1, 1, 3]));
    assert!(rig.world.terrain.contains_key(&[3, 2, 3]));
    assert_eq!(sounds(&rig), [(BLAST_SOUND.0.to_owned(), 1.2, 1.0)]);

    // 牛受的伤和 SmallBlastField 在同一个世界里量出来的一样（MFE 已经拿掉、邻居还在的时候量）。
    let origin = [2.5, 1.5, 2.5];
    let blocked = |x: i32, y: i32, z: i32| {
        let pos = [x, y, z];
        pos != at
            && (matches!(
                pos,
                [2, 2, 2] | [2, 0, 2] | [2, 1, 1] | [3, 2, 3] | [2, 1, 3] | [1, 1, 3]
            ) || pos == [1, 1, 2])
    };
    let field = SmallBlastField::new(origin, blocked).unwrap();
    let damage = field.damage_at([5.5, 1.0, 2.5]).unwrap();
    assert!(damage > 0);
    let mob = &rig.world.mobs[cow];
    assert_eq!(
        mob.hits,
        [("minecraft:explosion".to_owned(), damage as f32)]
    );
    // 推开的方向是从爆心指向牛，大小是 伤害 × 0.021875。
    let offset = [3.0f64, -0.5, 0.0];
    let length = (offset[0] * offset[0] + offset[1] * offset[1]).sqrt();
    let speed = f64::from(damage) * 0.021875;
    for axis in 0..3 {
        assert!((mob.velocity[axis] - offset[axis] / length * speed).abs() < 1e-12);
    }

    // 爆炸记了一条；波及的线缆立刻从电网里拿掉了；炸掉的端点不在了。
    let log = rig.glue.blast_log();
    assert_eq!(log.len(), 1);
    let near = log.near(LevelId::OVERWORLD, Position::new(0, 1, 2), 2, 0);
    assert_eq!(near.count(), 1);
    assert_eq!(
        log.near(LevelId::NETHER, Position::new(2, 1, 2), 2, 0)
            .count(),
        0
    );
    let engine = rig.glue.engine().unwrap();
    assert_eq!(engine.metrics().endpoints, 1);
    assert_eq!(engine.grid(LevelId::OVERWORLD).unwrap().conductors(), 1);
}

// Java GameTest: CableAlignmentGameTests.adjacentBareWiresShockOnceAndIdleWiresStop
//   源 → 两格裸锡线 → 汇，`generate(32)` 一次：站在线上的牛正好少 1 点血，远处的牛不受伤。
// Java: settle 的 `finally`：`entity.hurt(level.damageSources().lightningBolt(), damage)`。
#[test]
fn a_bare_cable_shocks_the_mob_beside_it_with_lightning_damage() {
    let mut rig = rig();
    rig.place([1, 3, 2], STORAGE);
    rig.place([2, 3, 2], TIN);
    rig.place([3, 3, 2], TIN);
    rig.place([4, 3, 2], STORAGE);
    let source = rig.machine([1, 3, 2], generator(), 0);
    rig.machine([4, 3, 2], load(), 0);
    let cow = rig.world.spawn([2.5, 3.0, 2.5]);
    let distant = rig.world.spawn([8.5, 3.0, 2.5]);
    let mut done = Vec::new();
    for now in 1..=30 {
        if now == 10 {
            rig.machines[source].balance = eu(32);
        }
        tick(&mut rig, &mut done);
    }
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(rig.world.mobs[cow].health, 19.0);
    assert_eq!(
        rig.world.mobs[cow].hits,
        [("minecraft:lightning_bolt".to_owned(), 1.0)]
    );
    assert_eq!(rig.world.mobs[distant].health, 20.0);
    // 线还在，没有声音。
    assert!(rig.world.blocks.contains_key(&[2, 3, 2]) && sounds(&rig).is_empty());
}

// 核对和剥皮（引擎的效果直接交给胶水）。
// Java: fuseConductors `!BuiltInRegistries.BLOCK.getKey(…).equals(fuse.getValue())` → 不熔；
//   stripInsulation → mio_icif_wire.removeInsulation → `changeInsulation(wire.getBareCounterpart())`，
//   `if (replacement.getInsulationLayers() == 0) saved.remove("CableColor")`；
// Java GameTest: CableAlignmentGameTests.materialLayersSurviveReloadAndStripOneAtATime
//   （`block_iron_cable_3` 一次剥一层，剥到裸线颜色清空）。这里用登记了的两对：
//   `block_gold_cable_2` → `block_gold_cable_1`（还有一层，颜色留着），`block_tin_cable_1` →
//   `block_tin_cable`（裸线，颜色清掉）；裸线没有可剥的。
#[test]
fn effects_are_checked_against_the_world_before_they_are_applied() {
    let mut rig = rig();
    rig.place([1, 1, 1], GOLD_2);
    rig.place([2, 1, 1], TIN_1);
    rig.place([3, 1, 1], TIN);
    rig.place([4, 1, 1], TIN_1);
    let mut done = Vec::new();
    for _ in 0..3 {
        tick(&mut rig, &mut done);
    }
    let nodes = rig.glue.nodes_mut();
    let (gold_2, tin_1, tin) = (
        nodes.by_name(GOLD_2).unwrap(),
        nodes.by_name(TIN_1).unwrap(),
        nodes.by_name(TIN).unwrap(),
    );
    let at = |x: i32| Position::new(x, 1, 1);
    let effects = [
        Effect::Strip {
            at: at(1),
            block: gold_2,
        },
        Effect::Strip {
            at: at(2),
            block: tin_1,
        },
        // 裸线没有少一层的对应方块。
        Effect::Strip {
            at: at(3),
            block: tin,
        },
        // 引擎以为 (4,1,1) 是裸线，世界里其实是绝缘线：不熔，让拓扑重新看。
        Effect::Melt {
            at: at(4),
            block: tin,
        },
    ];
    let before = rig
        .glue
        .engine()
        .unwrap()
        .topology()
        .metrics()
        .sampled_positions;
    rig.glue
        .queue_effects_for_test(&mut rig.world, LevelId::OVERWORLD, &effects);
    let jobs = flush_effects(&mut rig);
    assert_eq!(jobs.len(), 2);
    let stripped = [
        ([1, 1, 1], GOLD_1.to_owned(), false),
        ([2, 1, 1], TIN.to_owned(), true),
    ];
    assert_eq!(rig.world.stripped, stripped);
    assert!(rig.world.blocks.contains_key(&[4, 1, 1]));
    assert_eq!(sounds(&rig).len(), 2);
    // 两个没做成的位置各重新观察一次。
    tick(&mut rig, &mut done);
    let after = rig
        .glue
        .engine()
        .unwrap()
        .topology()
        .metrics()
        .sampled_positions;
    assert_eq!(after - before, 2);
}

// Java: applySmallBlockBlast 的三重循环：`distanceSquared == 0 || distanceSquared > 2` 的不算，
//   剩 6 个面邻居 + 12 个棱邻居 = 18 个，角上的 8 个不算。
#[test]
fn the_blast_reaches_faces_and_edges_only() {
    let center = Position::new(10, 20, 30);
    let reached: Vec<Position> = blast_neighbours(center).collect();
    assert_eq!(reached.len(), 18);
    assert!(!reached.contains(&center));
    assert!(reached.contains(&Position::new(11, 20, 30)));
    assert!(reached.contains(&Position::new(11, 21, 30)));
    assert!(!reached.contains(&Position::new(11, 21, 31)));
    // 第一个是 (−1, −1, 0)：dx、dy、dz 依次从 −1 数起，(−1, −1, −1) 是角。
    assert_eq!(reached[0], Position::new(9, 19, 30));
}
