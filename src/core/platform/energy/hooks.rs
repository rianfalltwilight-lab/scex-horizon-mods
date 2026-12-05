//! 电网引擎在游戏里的入口：一个全局的 [`EnergyGlue`]，和 `lib.rs` 的每个 hook 对应的一个函数。
//! Java: IndependentSiEnergy.java 的 `SERVERS` / `install` / `current`，以及两个类上的 `@SubscribeEvent`
//!
//! 这里只做三件事：加锁、从事件里取字段、调 `glue.rs`。逻辑都在 `glue.rs`（有测试）；这个文件和
//! `world.rs` 的 `HostReads` / `HostWrites` 是只过了编译的部分。
//!
//! 锁的规矩：**拿着锁只读世界，不写世界。**写方块实体（`merge_data`）会通知比较器和邻居，游戏会在
//! 那个调用里再派发 `neighbor_notify`，而它又要这把锁。所以写回分三步：拿着锁取任务、放开锁写、
//! 再拿锁记结果（[`flush`]）。

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use mod_api::{
    BlockChangedEvent, BlockUpdateFlags, ChunkLoadEvent, ChunkTicketLevelUpdatedEvent,
    ChunkUnloadEvent, Compound, Host, HostBlockStates, HostSide, LevelDimension, LevelHost,
    LevelRef, LevelTickPostEvent, LevelTickPreEvent, LevelUnloadEvent, NeighborNotifyEvent,
    ServerHost, ServerTickEvent, ServerTickPhase, SoundSource,
};

use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::energy_mode::EnergyMode;
use crate::core::runtime::energy::independent_si_energy::{Delta, PortSpec};

use super::effect_host::HostEffects;
use super::effects::apply_effects;
use super::glue::{CableReport, EnergyGlue, Losses, write_back};
use super::independent::consts::STATE_ACTIVE;
use super::independent::{CableKind, CableTick, TransformerInput, TransformerTick};
use super::node_registry::{NodeProfile, NodeRegistryError};
use super::world::{HostReads, HostWrites};

/// 线损模型和调度方式现在用默认值：从配置算出 `EnergyMode` 的那一步还没写（PORTING.md）。
static GLUE: LazyLock<Mutex<EnergyGlue>> =
    LazyLock::new(|| Mutex::new(EnergyGlue::new(EnergyMode::DEFAULT)));

fn glue() -> MutexGuard<'static, EnergyGlue> {
    // 状态都是普通数据；上一次持锁的代码 panic 了也照常用（和 `MachineTable` 一样）。
    GLUE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 登记一种归引擎管的方块。在模组注册阶段调用；第一个服务器启动之后会被拒绝。
/// Java: `EnergyNodeRegistry.register(blockId, profile)`
pub fn register_node(block_id: &str, profile: NodeProfile) -> Result<u32, NodeRegistryError> {
    glue().nodes_mut().register(block_id, profile)
}

/// 登记“`block_id` 烧掉一层绝缘之后变成 `bare_id`”。两个都要先登记过。
/// Java: `mio_icif_block_wire.getBareCounterpart()`
pub fn set_bare_counterpart(block_id: &str, bare_id: &str) -> Result<(), NodeRegistryError> {
    let mut glue = glue();
    let nodes = glue.nodes_mut();
    match (nodes.by_name(block_id), nodes.by_name(bare_id)) {
        (Some(block), Some(bare)) => nodes.set_bare_counterpart(block, bare),
        // 没登记过的方块：和 Java 一样不是线缆就没有对应的裸线，什么都不做。
        _ => Ok(()),
    }
}

/// 服务器 tick 的计数（每个服务器 tick 结束时加一）。对外能量端口的每 tick 额度用它分 tick。
/// Java: `level.getServer().getTickCount()`（Java 在 tick 开始时加一；这里在结束时加，同一个 tick
/// 里所有读数都相同，额度只看“是不是同一个 tick”，结果一样）。
static SERVER_TICKS: AtomicI64 = AtomicI64::new(0);

/// 现在的服务器 tick 计数。不拿胶水的锁。
pub fn server_ticks() -> i64 {
    SERVER_TICKS.load(Ordering::Relaxed)
}

/// 没能写进存档的进出（诊断用）。
pub fn losses() -> Losses {
    glue().losses()
}

/// 放开锁之后把排着的进出写进方块实体的存档数据。
fn flush(host: &mut dyn ServerHost) {
    let jobs = {
        let mut glue = glue();
        if !glue.has_jobs() {
            return;
        }
        glue.take_jobs()
    };
    let lost = write_back(&mut HostWrites(host), &jobs);
    glue().finish_jobs(jobs, lost);
}

/// `server_about_to_start`
pub fn server_about_to_start() {
    glue().attach();
}

/// `block_changed`
pub fn block_changed(level: &dyn LevelHost, event: &BlockChangedEvent) {
    let mut glue = glue();
    if glue.is_idle() {
        return;
    }
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    glue.block_changed(event.dimension, pos, level.state_block(event.new));
}

/// `neighbor_notify`
pub fn neighbor_notify(level: &dyn LevelHost, event: &NeighborNotifyEvent) {
    let mut glue = glue();
    if glue.is_idle() {
        return;
    }
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    // `Direction` 的次序是下、上、北、南、西、东，和 Java 的 `Direction.ordinal()` 相同。
    let skipped = event.skipped_side.map(|side| side as u8);
    glue.neighbor_notify(
        event.dimension,
        pos,
        level.state_block(event.state),
        skipped,
    );
}

/// `chunk_load`
pub fn chunk_load(host: &mut dyn ServerHost, event: &ChunkLoadEvent<'_>) {
    glue().chunk_load(&mut HostReads(&*host), event.dimension, event.chunk);
}

/// `chunk_unload`
pub fn chunk_unload(host: &mut dyn ServerHost, event: &ChunkUnloadEvent<'_>) {
    glue().chunk_unload(&mut HostReads(&*host), event.dimension, event.chunk);
}

/// `chunk_ticket_level_updated`
pub fn chunk_ticket_level_updated(host: &mut dyn ServerHost, event: &ChunkTicketLevelUpdatedEvent) {
    glue().ticket_level(
        &mut HostReads(&*host),
        event.chunk.level(),
        event.chunk.pos(),
        event.old.level(),
        event.new.level(),
    );
    flush(host);
}

/// `level_unload`
pub fn level_unload(host: &mut dyn ServerHost, event: &LevelUnloadEvent<'_>) {
    glue().level_unload(&mut HostReads(&*host), event.dimension);
}

/// `level_tick_pre`（只管服务端）
pub fn level_tick_pre(host: HostSide<'_>, event: &LevelTickPreEvent) {
    if let HostSide::Server(host) = host {
        glue().level_tick_pre(&mut HostReads(&*host), event.level);
        // 补结算也可能熔线、炸机器。
        flush_effects(host);
    }
}

/// `level_tick_post`（只管服务端）
pub fn level_tick_post(host: HostSide<'_>, event: &LevelTickPostEvent) {
    if let HostSide::Server(host) = host {
        glue().level_tick_post(&mut HostReads(&*host), event.level);
        flush_effects(host);
        flush_world(host);
    }
}

/// 放开锁之后把这次结算的过压效果（熔线、剥绝缘、爆炸、电击）做到世界上，再拿锁把结果告诉引擎。
/// 拿掉方块会再派发 `block_changed` / `neighbor_notify`，所以中间那一步不拿锁。
fn flush_effects(host: &mut dyn ServerHost) {
    let mut batch = {
        let mut glue = glue();
        if !glue.has_effect_jobs() {
            return;
        }
        glue.take_effect_jobs()
    };
    apply_effects(&mut HostEffects(&mut *host), &mut batch);
    glue().finish_effects(&mut HostReads(&*host), batch);
}

/// `server_tick`：只管结束阶段。冻结的那一步（世界不前进）也算一帧，和 Java 的
/// `ServerTickEvent.Post` 一样。
pub fn server_tick(host: &mut dyn ServerHost, event: &ServerTickEvent<'_>) {
    if !matches!(event.phase, ServerTickPhase::ServerTickEnd { .. }) {
        return;
    }
    glue().server_tick_end(&mut HostReads(&*host));
    SERVER_TICKS.fetch_add(1, Ordering::Relaxed);
    flush(host);
}

/// `server_stopping`
pub fn server_stopping(host: &mut dyn ServerHost) {
    glue().server_stopping();
    flush(host);
}

/// `server_stopped`
pub fn server_stopped(host: &mut dyn ServerHost) {
    glue().server_stopped(&mut HostReads(&*host));
}

/// 端点对账的第一步，在方块实体自己的 tick 开始时调用。见 [`EnergyGlue::take_delta`]。
pub fn take_delta(level: LevelRef, pos: [i32; 3]) -> Delta {
    glue().take_delta(level, pos)
}

/// 端点对账的第二步，在方块实体干完自己的活之后调用。见 [`EnergyGlue::publish`]。
pub fn publish(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    spec: PortSpec,
    balance: EnergyAmount,
) {
    glue().publish(&mut HostReads(host), level, pos, spec, balance);
}

/// 端点不在了。见 [`EnergyGlue::forget`]。
pub fn forget(level: LevelRef, pos: [i32; 3]) -> Delta {
    glue().forget(level, pos)
}

/// 方块被拆（`BlockPart::affect_neighbors_after_removal`，事件只给维度）：忘掉这个端点。这时方块实体
/// 已经不在了，没对账的进出（最多一个 tick 的）记不进它的储能，算作丢失（[`losses`]）。
/// 见 [`EnergyGlue::forget`] 和 PORTING.md 缺口 13。
/// 返回这个维度的句柄（调用方用它清自己按维度存的东西）；维度还没 tick 过是 `None`。
pub fn forget_removed(dimension: LevelDimension, pos: [i32; 3]) -> Option<LevelRef> {
    let mut glue = glue();
    let level = glue.handle_of(dimension)?;
    let pending = glue.forget(level, pos);
    if !pending.is_zero() {
        glue.lost.record(pending);
    }
    Some(level)
}

/// 端点对账时记不进储能的进出（放不下的进账、扣不动的出账），记成丢失（[`losses`]）。
pub fn record_loss(delta: Delta) {
    if !delta.is_zero() {
        glue().lost.record(delta);
    }
}

/// 端点的面、角色或者身份变了。见 [`EnergyGlue::changed`]。
pub fn changed(host: &dyn Host, level: LevelRef, pos: [i32; 3]) {
    glue().changed(&mut HostReads(host), level, pos);
}

/// 变压器的方块实体 tick。见 [`EnergyGlue::transformer_tick`]。
pub fn transformer_tick(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    input: TransformerInput,
    saved: &Compound,
) -> Option<TransformerTick> {
    glue().transformer_tick(&mut HostReads(host), level, pos, input, saved)
}

/// 特殊导线的方块实体 tick。见 [`EnergyGlue::cable_tick`]。
pub fn cable_tick(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    kind: CableKind,
    now: i64,
    saved: &Compound,
) -> Option<CableTick> {
    glue().cable_tick(&mut HostReads(host), level, pos, kind, now, saved)
}

/// 潜行空手右键了 `pos`：那里是活着的变压器就换到下一个模式，返回（它的维度句柄，新模式）。
/// 见 [`EnergyGlue::cycle_transformer`]。
pub fn cycle_transformer(
    host: &dyn Host,
    dimension: LevelDimension,
    pos: [i32; 3],
) -> Option<(LevelRef, i32)> {
    let mut glue = glue();
    if glue.is_idle() {
        return None;
    }
    let level = glue.handle_of(dimension)?;
    let next = glue.cycle_transformer(&mut HostReads(host), level, pos)?;
    Some((level, next))
}

/// 方块状态的 `active` 属性要改（方块实体 tick 里发现的）：排着，等 tick 结束、放开锁之后去改。
pub fn queue_active(level: LevelRef, pos: [i32; 3], active: bool, neighbors: bool) {
    let mut pending = pending();
    pending.states.push(ActiveJob {
        level,
        pos,
        active,
        neighbors,
    });
}

/// 一次“把方块状态的 `active` 改成某个值”。
#[derive(Clone, Copy, Debug)]
struct ActiveJob {
    level: LevelRef,
    pos: [i32; 3],
    active: bool,
    /// 另外通知邻居（检测线的红石输出变了）。Java: `level.updateNeighborsAt(worldPosition, block)`
    neighbors: bool,
}

/// 要在放开胶水的锁之后对世界做的事。
#[derive(Default)]
struct Pending {
    states: Vec<ActiveJob>,
    reports: Vec<CableReport>,
}

static PENDING: LazyLock<Mutex<Pending>> = LazyLock::new(Mutex::default);

fn pending() -> MutexGuard<'static, Pending> {
    PENDING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 保护线动作的声音。
// Java: IndependentSpecialCableBlockEntity.report：断开时 `FIRE_EXTINGUISH`（保险丝）或
//       `IRON_TRAPDOOR_CLOSE`，音量 0.8、音高 1.4；合上时 `IRON_TRAPDOOR_OPEN`，音量 0.6、音高 1.6
fn report_sound(report: &CableReport) -> (&'static str, f32, f32) {
    match (report.report.opened, report.report.blown) {
        (true, true) => ("minecraft:block.fire.extinguish", 0.8, 1.4),
        (true, false) => ("minecraft:block.iron_trapdoor.close", 0.8, 1.4),
        (false, _) => ("minecraft:block.iron_trapdoor.open", 0.6, 1.6),
    }
}

/// 放开锁之后：改排着的方块状态、播保护线动作的声音。改方块状态会再派发 `block_changed` /
/// `neighbor_notify`，它们要胶水的锁，所以这里两把锁都不拿着。
fn flush_world(host: &mut dyn ServerHost) {
    let (states, reports) = {
        let mut glue = glue();
        let mut pending = pending();
        if pending.states.is_empty() && !glue.has_reports() {
            return;
        }
        let mut reports = std::mem::take(&mut pending.reports);
        glue.take_reports(&mut reports);
        (std::mem::take(&mut pending.states), reports)
    };
    for job in &states {
        let Some(state) = job.level.block_state(&*host, job.pos) else {
            continue;
        };
        let value = if job.active { "true" } else { "false" };
        let next = state.with(&host.block_states(), STATE_ACTIVE, value);
        let flags = if job.neighbors {
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS
        } else {
            BlockUpdateFlags::CLIENTS
        };
        if let Ok(next) = next
            && next != state
        {
            let _ = job.level.set_block(host, job.pos, next, flags);
        }
    }
    for report in &reports {
        let (sound, volume, pitch) = report_sound(report);
        let at = report.at;
        let center = [
            f64::from(at.x) + 0.5,
            f64::from(at.y) + 0.5,
            f64::from(at.z) + 0.5,
        ];
        report
            .level
            .play_sound(host, sound, center, SoundSource::Blocks, volume, pitch);
    }
    // 把缓冲还回去接着用。
    let mut pending = pending();
    let (mut states, mut reports) = (states, reports);
    states.clear();
    reports.clear();
    if pending.states.is_empty() {
        pending.states = states;
    }
    pending.reports = reports;
}
