//! 把 Horizon 的事件变成对引擎的调用。一个服务器一个引擎；这里还管着引擎不知道的三样东西：
//! 维度表、现在加载着的区块、还没写回方块实体的进出。
//! Java: IndependentSiEnergy.java 的 `install` / `attach` / `stopped`，PlatformTopology.java 的事件方法
//!       （`onNeighbours`、`onChunkLoad`、`onChunkUnload`、`onTicketLevel`、`onLevelUnload`、`onTick`、
//!       `onLevelTick`）
//!
//! 这个文件不碰 Horizon 的 host：世界的读数经过 [`WorldReads`]，所以测试里跑的就是游戏里跑的逻辑。
//! 每个 hook 对应这里的一个方法，`hooks.rs` 只做“加锁、取事件字段、调用”。
//!
//! # 一个服务器 tick 里的顺序
//!
//! 1. `level_tick_pre` → [`EnergyGlue::level_tick_pre`]：补结算上一个 tick 被暂停的端点。
//! 2. 方块实体 tick：端点对账（[`EnergyGlue::take_delta`] → 记进自己的储能 → [`EnergyGlue::publish`]）。
//! 3. `level_tick_post`（监听优先级 [`SETTLE_LISTENER_PRIORITY`](super::consts::SETTLE_LISTENER_PRIORITY)，
//!    排在别的模组之后）→ [`EnergyGlue::level_tick_post`]：排拓扑队列、发布改动、结算。
//! 4. `server_tick` 的结束阶段 → [`EnergyGlue::server_tick_end`]：再排一遍队列，帧号加一。
//!
//! # 没有保存前钩子（PORTING.md 缺口 13）时怎么不丢电
//!
//! 结算只改引擎的账，方块实体下一个 tick 才把它记进存档数据。方块实体不再 tick 的时候，胶水替它写：
//! 把没对账的进出取出来排成 [`WriteBack`]，由调用方在**放开锁之后**写进存档数据
//! （[`write_back`]；写方块实体会通知邻居，邻居更新会再进到这里）。取的时机：
//!
//! - 区块的票据等级从“tick 方块”降下来（[`EnergyGlue::ticket_level`]）；
//! - 一个维度上一帧 tick 了、这一帧没有（没有玩家的维度不 tick）（[`EnergyGlue::server_tick_end`]）；
//! - 服务器开始停止，世界还没保存（[`EnergyGlue::server_stopping`]）。
//!
//! 写不回去的：区块卸载事件里（Horizon：这时的改动不进存档）和维度关闭之后（已经存过盘）还没对账的，
//! 以及写的时候方块实体已经不在的。这些记在 [`EnergyGlue::losses`] 里，不悄悄丢。

use mod_api::{Compound, LevelDimension, LevelRef};

use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::energy_mode::EnergyMode;
use crate::core::runtime::energy::engine::hash::FastMap;
use crate::core::runtime::energy::independent_si_energy::{Delta, IndependentSiEnergy, PortSpec};
use crate::core::runtime::energy::topology::Chunk;

use super::consts::BLOCK_TICKING_LEVEL;
use super::effects::EffectQueue;
use super::independent::{IndependentTiles, IndependentTransformer, Report};
use super::levels::{LevelId, Levels};
use super::node_registry::NodeRegistry;
use super::world::{StateView, View, WorldReads, WorldWrites, settle_saved};

/// 一笔要写回方块实体存档数据的进出。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WriteBack {
    pub level: LevelRef,
    pub at: Position,
    pub delta: Delta,
    /// 这个位置是变压器：它的缓冲存在 `buffer` / `scex_energy_fraction` 里，不是 `energy`。进出已经
    /// 记进了这份状态，写回就是把它的键并进存档数据。
    pub transformer: Option<IndependentTransformer>,
}

/// 没能写进存档的进出（累计）。进账丢了是汇少电，出账丢了是源多出电。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Losses {
    /// 丢了几笔。
    pub entries: u64,
    pub credit: EnergyAmount,
    pub debit: EnergyAmount,
}

impl Losses {
    /// 一笔扣不动的出账（变压器的缓冲比电网记的出账少）。
    pub(super) fn add_debit(&mut self, debit: EnergyAmount) {
        self.add(Delta {
            credit: EnergyAmount::ZERO,
            debit,
        });
    }

    /// 一笔丢了的进出（拆掉的端点没对账的那部分）。
    pub(super) fn record(&mut self, delta: Delta) {
        self.add(delta);
    }

    fn add(&mut self, delta: Delta) {
        self.entries += 1;
        self.credit = self.credit.try_add(delta.credit).unwrap_or(self.credit);
        self.debit = self.debit.try_add(delta.debit).unwrap_or(self.debit);
    }

    fn merge(&mut self, other: Self) {
        self.entries += other.entries;
        self.credit = self.credit.try_add(other.credit).unwrap_or(self.credit);
        self.debit = self.debit.try_add(other.debit).unwrap_or(self.debit);
    }
}

/// 把排好的进出写进方块实体的存档数据。**不要拿着胶水的锁调用。**返回没写成的。
pub fn write_back(writes: &mut dyn WorldWrites, jobs: &[WriteBack]) -> Losses {
    let mut lost = Losses::default();
    for job in jobs {
        let pos = [job.at.x, job.at.y, job.at.z];
        let settled = match job.transformer {
            // 变压器：进出已经记进了状态，把它的键原样并进去。
            Some(state) => {
                let mut patch = Compound::new();
                state.write(&mut patch);
                Some((patch, EnergyAmount::ZERO))
            }
            None => writes
                .saved_data(job.level, pos)
                .and_then(|saved| settle_saved(&saved, job.delta)),
        };
        let written = settled.and_then(|(patch, shortfall)| {
            writes
                .merge_saved(job.level, pos, patch)
                .then_some(shortfall)
        });
        match written {
            Some(shortfall) if shortfall.is_zero() => {}
            Some(shortfall) => lost.add(Delta {
                credit: EnergyAmount::ZERO,
                debit: shortfall,
            }),
            None => lost.add(job.delta),
        }
    }
    lost
}

/// 电网的胶水状态。游戏里只有一个（`hooks.rs` 的全局量），测试里每条测试一个。
#[derive(Debug)]
pub struct EnergyGlue {
    pub(super) engine: Option<IndependentSiEnergy<LevelId>>,
    pub(super) levels: Levels,
    pub(super) nodes: NodeRegistry,
    /// 过压效果：等着做到世界上的，和最近的爆炸记录（`effects.rs`）。
    pub(super) effects: EffectQueue,
    /// 活着的变压器和特殊导线（Java 的方块实体对象）。
    pub(super) tiles: IndependentTiles,
    /// 保护线动作的记录，等调用方放开锁之后去播声音。
    reports: Vec<CableReport>,
    /// 现在加载着的区块 → 这次加载的令牌（Java: `getChunkNow` 和 `ChunkScan.source` 的弱引用）。
    chunks: FastMap<(LevelId, Chunk), u64>,
    next_token: u64,
    mode: EnergyMode,
    jobs: Vec<WriteBack>,
    stalled: Vec<LevelId>,
    pub(super) lost: Losses,
}

/// 一根保护线的一次动作（跳闸、重合、闭锁、熔断、复位），要在世界里表现出来。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CableReport {
    pub level: LevelRef,
    pub at: Position,
    pub report: Report,
}

impl EnergyGlue {
    pub fn new(mode: EnergyMode) -> Self {
        Self {
            engine: None,
            levels: Levels::new(),
            nodes: NodeRegistry::new(),
            effects: EffectQueue::default(),
            tiles: IndependentTiles::new(),
            reports: Vec::new(),
            chunks: FastMap::default(),
            next_token: 0,
            mode,
            jobs: Vec::new(),
            stalled: Vec::new(),
            lost: Losses::default(),
        }
    }

    /// 方块登记表。服务器启动前往里登记。
    pub fn nodes_mut(&mut self) -> &mut NodeRegistry {
        &mut self.nodes
    }

    pub fn levels(&self) -> &Levels {
        &self.levels
    }

    pub fn engine(&self) -> Option<&IndependentSiEnergy<LevelId>> {
        self.engine.as_ref()
    }

    /// 没能写进存档的进出。
    pub fn losses(&self) -> Losses {
        self.lost
    }

    /// 没有引擎，或者一种方块也没登记：这时任何事件都和电网无关，入口直接返回。
    pub fn is_idle(&self) -> bool {
        self.engine.is_none() || self.nodes.is_empty()
    }

    /// 服务器要启动了：冻结登记表，建一个新引擎。
    /// Java: `install()` 的 `ServerAboutToStartEvent` 监听 → `attach(server)`
    pub fn attach(&mut self) {
        self.nodes.freeze();
        self.chunks.clear();
        self.levels.close_all();
        self.jobs.clear();
        self.tiles.clear();
        self.reports.clear();
        self.effects.clear();
        self.engine = IndependentSiEnergy::new(self.mode).ok();
    }

    /// 把这个维度的电网里保护线动作的记录收过来。
    fn collect_reports(&mut self, level: LevelId) {
        let (Some(engine), Some(handle)) = (self.engine.as_mut(), self.levels.handle(level)) else {
            return;
        };
        let reports = &mut self.reports;
        if let Some(grid) = engine.grid_mut(level) {
            grid.drain_reports(|at, report| {
                reports.push(CableReport {
                    level: handle,
                    at,
                    report,
                });
            });
        }
    }

    /// 取走保护线动作的记录（放开锁之后去播声音）；`out` 是调用方重复使用的缓冲。
    pub fn take_reports(&mut self, out: &mut Vec<CableReport>) {
        out.append(&mut self.reports);
    }

    /// 有没有等着表现的保护线动作。
    pub fn has_reports(&self) -> bool {
        !self.reports.is_empty()
    }

    pub(super) fn parts<'a>(
        &'a mut self,
        reads: &'a mut dyn WorldReads,
    ) -> Option<(&'a mut IndependentSiEnergy<LevelId>, View<'a>)> {
        let engine = self.engine.as_mut()?;
        let view = View {
            reads,
            levels: &mut self.levels,
            nodes: &mut self.nodes,
            chunks: &self.chunks,
            tiles: &mut self.tiles,
            entities: &mut self.effects.entities,
        };
        Some((engine, view))
    }

    pub(super) fn level_of(
        &mut self,
        reads: &mut dyn WorldReads,
        handle: LevelRef,
    ) -> Option<LevelId> {
        self.levels.of_ref(handle, || reads.dimension_name(handle))
    }

    /// 把一个维度（或者它的一个区块）里没对账的进出排成写回任务。
    fn queue_write_back(&mut self, level: LevelId, chunk: Option<Chunk>) {
        let (Some(engine), Some(handle)) = (self.engine.as_mut(), self.levels.handle(level)) else {
            return;
        };
        if chunk.is_some_and(|chunk| !engine.touches_chunk(level, chunk)) {
            return;
        }
        let (jobs, tiles, lost) = (&mut self.jobs, &mut self.tiles, &mut self.lost);
        engine.drain_deltas(level, chunk, |at, delta| {
            // 变压器的缓冲不在 `energy` 键里：把进出记进它的状态，写回的时候写它自己的键。
            let transformer = tiles.transformer(level, at).map(|state| {
                let shortfall = state.apply_delta(delta.credit, delta.debit);
                if !shortfall.is_zero() {
                    lost.add_debit(shortfall);
                }
                *state
            });
            jobs.push(WriteBack {
                level: handle,
                at,
                delta,
                transformer,
            });
        });
    }

    /// `block_changed`：一次方块状态写入。`block` 是新状态的方块 id。
    /// Java: mixin 的 `setBlockState` 注入 → `PlatformTopology.physicalBlockChanged` → `blockChanged`
    /// （只在新方块归引擎管时做事：建这个维度的电网；另一半是外来 FE 的探测，没搬）
    pub fn block_changed(&mut self, dimension: LevelDimension, pos: [i32; 3], block: Option<&str>) {
        if !block.is_some_and(|id| self.nodes.by_name(id).is_some()) {
            return;
        }
        let (Some(engine), Some(level)) =
            (self.engine.as_mut(), self.levels.of_dimension(dimension))
        else {
            return;
        };
        let at = Position::new(pos[0], pos[1], pos[2]);
        let mut view = StateView {
            chunks: &self.chunks,
            at,
            controlled: true,
        };
        engine.block_changed(&mut view, level, at);
    }

    /// `neighbor_notify`：`pos` 的方块要通知邻居。`block` 是它的方块 id，`skipped` 是没被通知的面。
    /// Java: `PlatformTopology.onNeighbours(BlockEvent.NeighborNotifyEvent)`
    pub fn neighbor_notify(
        &mut self,
        dimension: LevelDimension,
        pos: [i32; 3],
        block: Option<&str>,
        skipped: Option<u8>,
    ) {
        if self.is_idle() {
            return;
        }
        let controlled = block.is_some_and(|id| self.nodes.by_name(id).is_some());
        let (Some(engine), Some(level)) =
            (self.engine.as_mut(), self.levels.of_dimension(dimension))
        else {
            return;
        };
        let at = Position::new(pos[0], pos[1], pos[2]);
        let mut view = StateView {
            chunks: &self.chunks,
            at,
            controlled,
        };
        engine.neighbours(&mut view, level, at, skipped);
    }

    /// `chunk_load`：记下这次加载，排一次整区块扫描（扫描在 tick 结束时做，那时用
    /// `LevelRef::block_entities` 列出区块里的方块实体）。Java: `PlatformTopology.onChunkLoad`
    pub fn chunk_load(&mut self, reads: &mut dyn WorldReads, dimension: &str, chunk: [i32; 2]) {
        if self.is_idle() {
            return;
        }
        let Some(level) = self.levels.of_name(dimension) else {
            return;
        };
        if self.levels.handle(level).is_none()
            && let Some(handle) = reads.level(dimension)
        {
            self.levels.set_handle(level, handle);
        }
        let chunk = (chunk[0], chunk[1]);
        self.next_token += 1;
        self.chunks.insert((level, chunk), self.next_token);
        if let Some((engine, mut view)) = self.parts(reads) {
            engine.chunk_load(&mut view, level, chunk);
        }
    }

    /// `chunk_unload`。这个区块里还没对账的进出已经没法进存档了，记成丢失。
    /// Java: `PlatformTopology.onChunkUnload`
    pub fn chunk_unload(&mut self, reads: &mut dyn WorldReads, dimension: &str, chunk: [i32; 2]) {
        if self.is_idle() {
            return;
        }
        let Some(level) = self.levels.of_name(dimension) else {
            return;
        };
        let chunk = (chunk[0], chunk[1]);
        if let Some(engine) = self.engine.as_mut()
            && engine.touches_chunk(level, chunk)
        {
            let lost = &mut self.lost;
            engine.drain_deltas(level, Some(chunk), |_, delta| lost.add(delta));
        }
        if let Some((engine, mut view)) = self.parts(reads) {
            engine.chunk_unload(&mut view, level, chunk);
        }
        self.chunks.remove(&(level, chunk));
        self.tiles.forget_chunk(level, Some(chunk));
    }

    /// `chunk_ticket_level_updated`。区块不再 tick 方块时把它没对账的进出排成写回任务。
    /// Java: `PlatformTopology.onTicketLevel`
    pub fn ticket_level(
        &mut self,
        reads: &mut dyn WorldReads,
        handle: LevelRef,
        chunk: [i32; 2],
        old: Option<u8>,
        new: Option<u8>,
    ) {
        if self.is_idle() {
            return;
        }
        let Some(level) = self.level_of(reads, handle) else {
            return;
        };
        let chunk = (chunk[0], chunk[1]);
        let ticking =
            |ticket: Option<u8>| ticket.is_some_and(|ticket| ticket <= BLOCK_TICKING_LEVEL);
        if ticking(old) && !ticking(new) {
            self.queue_write_back(level, Some(chunk));
        }
        if let Some((engine, mut view)) = self.parts(reads) {
            engine.ticket_level(&mut view, level, chunk, old, new);
        }
    }

    /// `level_unload`：维度关了（已经存过盘）。Java: `PlatformTopology.onLevelUnload`
    pub fn level_unload(&mut self, reads: &mut dyn WorldReads, dimension: &str) {
        if self.is_idle() {
            return;
        }
        let Some(level) = self.levels.of_name(dimension) else {
            return;
        };
        if let Some(engine) = self.engine.as_mut() {
            let lost = &mut self.lost;
            engine.drain_deltas(level, None, |_, delta| lost.add(delta));
        }
        if let Some((engine, mut view)) = self.parts(reads) {
            engine.level_unload(&mut view, level);
        }
        self.chunks.retain(|(owner, _), _| *owner != level);
        self.tiles.forget_chunk(level, None);
        self.levels.close(level);
    }

    /// `level_tick_pre`。Java: `IndependentSiEnergy.beforeLevel(LevelTickEvent.Pre)`
    pub fn level_tick_pre(&mut self, reads: &mut dyn WorldReads, handle: LevelRef) {
        if self.is_idle() {
            return;
        }
        let Some(level) = self.level_of(reads, handle) else {
            return;
        };
        if let Some((engine, mut view)) = self.parts(reads) {
            engine.before_level(&mut view, level);
        }
        self.collect_reports(level);
        self.collect_effects(reads, level);
    }

    /// `level_tick_post`。Java: `PlatformTopology.onLevelTick` + `IndependentSiEnergy.afterLevel`
    pub fn level_tick_post(&mut self, reads: &mut dyn WorldReads, handle: LevelRef) {
        if self.is_idle() {
            return;
        }
        let Some(level) = self.level_of(reads, handle) else {
            return;
        };
        let Some((engine, mut view)) = self.parts(reads) else {
            return;
        };
        engine.after_level(&mut view, level);
        let frame = engine.ticks();
        self.levels.mark_ended(level, frame);
        self.collect_reports(level);
        self.collect_effects(reads, level);
    }

    /// `server_tick` 的结束阶段。先把这一帧没有 tick 的维度的进出排成写回任务，再排拓扑队列、帧号加一。
    /// Java: `PlatformTopology.onTick(ServerTickEvent.Post)` + `IndependentSiEnergy.tick`
    pub fn server_tick_end(&mut self, reads: &mut dyn WorldReads) {
        if self.is_idle() {
            return;
        }
        let Some(frame) = self.engine.as_ref().map(IndependentSiEnergy::ticks) else {
            return;
        };
        let mut stalled = std::mem::take(&mut self.stalled);
        self.levels.stalled(frame, |level| stalled.push(level));
        for level in stalled.drain(..) {
            self.queue_write_back(level, None);
        }
        self.stalled = stalled;
        if let Some((engine, mut view)) = self.parts(reads) {
            engine.server_tick(&mut view);
        }
    }

    /// `server_stopping`：世界还开着、还没保存。所有没对账的进出排成写回任务。
    pub fn server_stopping(&mut self) {
        for level in self.levels.ids() {
            self.queue_write_back(level, None);
        }
    }

    /// `server_stopped`：关掉引擎。下一次服务器启动建一个新的。
    /// Java: `IndependentSiEnergy.stopped(ServerStoppedEvent)` + `PlatformTopology.onStopped`
    pub fn server_stopped(&mut self, reads: &mut dyn WorldReads) {
        if let Some((engine, mut view)) = self.parts(reads) {
            engine.close(&mut view);
        }
        self.engine = None;
        self.chunks.clear();
        self.levels.close_all();
        self.jobs.clear();
        self.tiles.clear();
        self.reports.clear();
        self.effects.clear();
    }

    /// `block_changed` 这类事件给的维度现在的句柄；这个维度还没有 tick 过（没见过句柄）是 `None`。
    pub fn handle_of(&mut self, dimension: LevelDimension) -> Option<LevelRef> {
        let level = self.levels.of_dimension(dimension)?;
        self.levels.handle(level)
    }

    /// 活着的变压器和特殊导线（诊断和测试用）。
    pub fn tiles(&self) -> &IndependentTiles {
        &self.tiles
    }

    /// 端点对账的第一步：上次对账以来电网给它的进出。端点在自己的 tick 开始时调用。
    pub fn take_delta(&self, handle: LevelRef, pos: [i32; 3]) -> Delta {
        match (self.engine.as_ref(), self.levels.find(handle)) {
            (Some(engine), Some(level)) => {
                engine.take_delta(level, Position::new(pos[0], pos[1], pos[2]))
            }
            _ => Delta::default(),
        }
    }

    /// 端点对账的第二步：报上现在的余额和端口参数。端点干完自己的活之后调用。
    pub fn publish(
        &mut self,
        reads: &mut dyn WorldReads,
        handle: LevelRef,
        pos: [i32; 3],
        spec: PortSpec,
        balance: EnergyAmount,
    ) {
        if self.engine.is_none() {
            return;
        }
        let Some(level) = self.level_of(reads, handle) else {
            return;
        };
        if let Some(engine) = self.engine.as_mut() {
            engine.publish(level, Position::new(pos[0], pos[1], pos[2]), spec, balance);
        }
    }

    /// 端点不在了（方块被拆）：返回还没对账的进出，调用方在方块实体消失前记进它的储能。
    pub fn forget(&mut self, handle: LevelRef, pos: [i32; 3]) -> Delta {
        match (self.engine.as_mut(), self.levels.find(handle)) {
            (Some(engine), Some(level)) => {
                engine.forget_port(level, Position::new(pos[0], pos[1], pos[2]))
            }
            _ => Delta::default(),
        }
    }

    /// 端点的面、角色或者身份变了（余额变化不用调）。Java: `IndependentSiEnergy.changed(tile)`
    pub fn changed(&mut self, reads: &mut dyn WorldReads, handle: LevelRef, pos: [i32; 3]) {
        if self.is_idle() {
            return;
        }
        let Some(level) = self.level_of(reads, handle) else {
            return;
        };
        if let Some((engine, mut view)) = self.parts(reads) {
            engine.changed(&mut view, level, Position::new(pos[0], pos[1], pos[2]));
        }
    }

    /// 有排着的写回任务。
    pub fn has_jobs(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// 取走排着的写回任务（放开锁之后交给 [`write_back`]）。
    pub fn take_jobs(&mut self) -> Vec<WriteBack> {
        std::mem::take(&mut self.jobs)
    }

    /// 写完了：记下没写成的，把缓冲还回来接着用。
    pub fn finish_jobs(&mut self, mut jobs: Vec<WriteBack>, lost: Losses) {
        self.lost.merge(lost);
        jobs.clear();
        if self.jobs.is_empty() {
            self.jobs = jobs;
        }
    }
}
