//! 导线索引的改动队列。Java: core/platform/neoforge/energy/PlatformTopology.java
//!
//! 事件处理函数不直接改索引，只往队列 `pending` 里放一条改动；`drain` 按每个服务器 tick 的工作量
//! 上限取出来执行。队列的键把同一个位置 / 区块 / 维度的改动合并成一条（新的换掉旧的，位置不变）。
//! 这个类不读写任何余额，也不搜索图。
//!
//! # 和 Java 版的对应
//!
//! - 维度是泛型 `L`（Java 是 `ServerLevel` 对象）。世界的读数和观察者回调合在一个 trait
//!   [`TopologyHost`] 里，调用时传进来（Java 是构造时给的 `Observer` 加上直接读 `ServerLevel`）。
//! - 服务器 tick 计数 `now` 由调用方传（Java: `server.getTickCount()`）。
//! - 回调拿不到拓扑对象，所以 Java 里为“回调里再调回拓扑”准备的东西没有了：`closed` 的中途检查、
//!   嵌套 `drain` 的保护、`processingByLevel` / `processingChunks`（一批改动执行到一半时的计数，
//!   只有重入的回调读得到）。
//! - Java 抛 `RuntimeException` 的地方返回 `Err(TopologyError)`；回调返回的 `Err` 和 Java 里回调抛异常
//!   一样处理（隔离区块，或者重建维度）。
//! - `failure` 字段在 Java 里只初始化成空串、没有任何地方给它赋值，没搬。
//! - 日志（隔离区块时的一条 warn）没搬；原因留在 `recovery_metrics().last_reason` 里。
//! - 区块扫描跨 tick 继续时，Java 用弱引用比较“还是不是同一个区块对象”；这里比较
//!   [`ChunkToken`]（适配层每次区块加载给一个新的）。

use std::fmt;

use super::consts::{FULL_CHUNK_LEVEL, MAXIMUM_NODES_LIMIT};
use super::linked_map::LinkedMap;
use crate::core::runtime::energy::engine::conductor_registry::{ConductorRegistry, Position};
use crate::core::runtime::energy::engine::hash::{FastMap, FastSet};

mod drain;
mod queue;
#[cfg(test)]
mod tests;

/// 区块坐标 `(x, z)`，单位是区块。
pub type Chunk = (i32, i32);

/// Java 里的 `RuntimeException`：构造参数不对、采样失败、观察者回调失败。内容是 Java 的异常消息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopologyError(pub String);

impl TopologyError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for TopologyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TopologyError {}

/// 一次区块加载的身份：同一个位置的区块卸载再加载后得到另一个值。
/// Java: `ChunkScan.source`（`WeakReference<LevelChunk>`，按对象身份比较）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkToken(pub u64);

/// 一个位置的采样结果。Java: `sample` 里读的 `losses.get(方块 ID)` 和 `state.hasBlockEntity()`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampled {
    /// 方块是登记过的导体时，它每格的损耗（毫 EU）；别的方块是 `None`。
    pub loss: Option<i64>,
    /// 这个方块状态带不带方块实体。
    pub has_block_entity: bool,
}

/// 世界的读数加上观察者回调。所有方法都在服务器线程上调用；实现不能加载区块。
///
/// Java: `ServerLevel` / `LevelChunk` 的几个读数 + `PlatformTopology.Observer`。
pub trait TopologyHost<L: Copy> {
    /// 区块现在可用就给它的身份，否则 `None`。不加载、不生成区块。
    /// Java: `level.getChunkSource().getChunkNow(x, z)`
    fn chunk(&mut self, level: L, chunk: Chunk) -> Option<ChunkToken>;

    /// 把区块里所有方块实体的位置追加到 `out`。Java: `chunk.getBlockEntitiesPos()`
    fn block_entity_positions(&mut self, level: L, chunk: Chunk, out: &mut Vec<Position>);

    /// 读一个已加载区块里的位置。Java: `chunk.getBlockState(at)` + `losses.get(…)`
    fn sample(&mut self, level: L, at: Position) -> Sampled;

    /// 一个位置采样完了（它的导线索引项已经更新）。位置可能是导线、端点或者空的。
    /// Java: `Observer.position`
    fn position(&mut self, _level: L, _at: Position) -> Result<(), TopologyError> {
        Ok(())
    }

    /// 导线在 `at` 的开放面掩码（0..=63）。Java: `Observer.conductorFaces`
    fn conductor_faces(&mut self, _level: L, _at: Position) -> Result<u8, TopologyError> {
        Ok(crate::core::runtime::energy::engine::consts::ALL_FACES)
    }

    /// 一次方块状态写入，在任何排队的采样之前直接调用。这里只能改观察者自己的元数据。
    /// Java: `Observer.blockChanged`
    fn block_changed(&mut self, _level: L, _at: Position) -> Result<(), TopologyError> {
        Ok(())
    }

    /// 一个区块的索引项被移除之后。Java: `Observer.chunkRemoved`
    fn chunk_removed(&mut self, _level: L, _chunk: Chunk) -> Result<(), TopologyError> {
        Ok(())
    }

    /// 区块卸载事件里直接调用，这时它的方块实体还在。不能改索引。Java: `Observer.chunkUnloading`
    fn chunk_unloading(&mut self, _level: L, _chunk: Chunk) -> Result<(), TopologyError> {
        Ok(())
    }

    /// 一个维度的索引被关掉之后（维度卸载，或者重建开始）。Java: `Observer.levelRemoved`
    fn level_removed(&mut self, _level: L) {}

    /// 所有索引都被关掉之后。Java: `Observer.cleared`
    fn cleared(&mut self) {}

    /// `at` 的邻居更新和观察者有没有关系；答 `false` 就不排采样。Java: `Observer.interested`
    fn interested(&mut self, _level: L, _at: Position) -> bool {
        true
    }
}

/// 改动的种类。Java: `PlatformTopology.Kind`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// 重新读一个位置；它的区块不在就丢掉。
    Sample,
    /// 移除一个区块的索引项，再扫描它所有的方块实体位置。
    LoadChunk,
    /// 区块不在的区块改动，之后再试。不挡 `ready` / `chunk_ready`。
    DeferredLoad,
    /// 工作量用完的区块扫描剩下的部分。
    ScanChunk,
    /// 移除一个区块的索引项。
    UnloadChunk,
    /// 关掉一个维度的索引。
    UnloadLevel,
}

/// 改动的范围和坐标。Java: `Scope` + `Key.coordinate`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Target {
    Position(Position),
    Chunk(Chunk),
    Level,
}

/// 队列和隔离表的键；一个键最多一条排队的改动。Java: `PlatformTopology.Key`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key<L> {
    pub(super) level: L,
    pub(super) target: Target,
}

impl<L: Copy> Key<L> {
    pub(super) const fn position(level: L, at: Position) -> Self {
        Self {
            level,
            target: Target::Position(at),
        }
    }

    pub(super) const fn chunk(level: L, chunk: Chunk) -> Self {
        Self {
            level,
            target: Target::Chunk(chunk),
        }
    }

    pub(super) const fn level(level: L) -> Self {
        Self {
            level,
            target: Target::Level,
        }
    }

    /// 这个键所在的区块；维度范围的键没有。Java: `chunkKey(change)` 的坐标
    pub(super) const fn chunk_of(&self) -> Option<Chunk> {
        match self.target {
            Target::Position(at) => Some(at.chunk()),
            Target::Chunk(chunk) => Some(chunk),
            Target::Level => None,
        }
    }

    /// Java: `chunkKey(change)`
    pub(super) fn chunk_key(&self) -> Option<Self> {
        self.chunk_of().map(|chunk| Self::chunk(self.level, chunk))
    }
}

/// 可以跨 tick 继续的区块扫描。Java: `PlatformTopology.ChunkScan`
#[derive(Clone, Debug)]
pub(super) struct ChunkScan {
    pub(super) token: ChunkToken,
    pub(super) positions: Vec<Position>,
    /// 下一个要采样的位置。
    pub(super) next: usize,
}

/// 一条排队的改动。位置在键里；`scan` 只有 `ScanChunk` 才有。Java: `PlatformTopology.Change`
#[derive(Clone, Debug)]
pub(super) struct Change<L> {
    pub(super) key: Key<L>,
    pub(super) kind: Kind,
    pub(super) scan: Option<ChunkScan>,
}

impl<L: Copy> Change<L> {
    pub(super) const fn new(key: Key<L>, kind: Kind) -> Self {
        Self {
            key,
            kind,
            scan: None,
        }
    }

    const fn blocks(&self) -> bool {
        !matches!(self.kind, Kind::DeferredLoad)
    }
}

/// 队列的三张计数表，和 `pending` 的内容始终一致。
/// Java: `pendingByLevel`、`blockingByLevel`、`pendingChunks`
#[derive(Debug)]
pub(super) struct Counts<L> {
    pub(super) pending_by_level: FastMap<L, u32>,
    /// 挡住 `ready` 的改动数（不算 `DeferredLoad`）。
    pub(super) blocking_by_level: FastMap<L, u32>,
    pub(super) pending_chunks: FastMap<Key<L>, u32>,
}

fn decrement<K: Eq + std::hash::Hash>(counts: &mut FastMap<K, u32>, key: &K) {
    if let Some(count) = counts.get_mut(key) {
        if *count <= 1 {
            counts.remove(key);
        } else {
            *count -= 1;
        }
    }
}

impl<L: Copy + Eq + std::hash::Hash> Counts<L> {
    fn new() -> Self {
        Self {
            pending_by_level: FastMap::default(),
            blocking_by_level: FastMap::default(),
            pending_chunks: FastMap::default(),
        }
    }

    /// 只加“挡住”的那两张表。
    fn add_blocking(&mut self, change: &Change<L>) {
        if !change.blocks() {
            return;
        }
        *self.blocking_by_level.entry(change.key.level).or_insert(0) += 1;
        if let Some(chunk) = change.key.chunk_key() {
            *self.pending_chunks.entry(chunk).or_insert(0) += 1;
        }
    }

    fn remove_blocking(&mut self, change: &Change<L>) {
        if !change.blocks() {
            return;
        }
        decrement(&mut self.blocking_by_level, &change.key.level);
        if let Some(chunk) = change.key.chunk_key() {
            decrement(&mut self.pending_chunks, &chunk);
        }
    }

    /// Java: `removedPending`
    pub(super) fn removed(&mut self, change: &Change<L>) {
        decrement(&mut self.pending_by_level, &change.key.level);
        self.remove_blocking(change);
    }

    fn clear(&mut self) {
        self.pending_by_level.clear();
        self.blocking_by_level.clear();
        self.pending_chunks.clear();
    }
}

/// 观察者自己维护导线索引时，拓扑只留每个区块的导线位置，用来检查容量。
/// Java: `PlatformTopology.Members`（0.1.11.0，P-8）
#[derive(Debug, Default)]
pub(super) struct Members {
    chunks: FastMap<Chunk, FastSet<Position>>,
    size: usize,
}

impl Members {
    pub(super) fn put(&mut self, at: Position, maximum_nodes: usize) -> Result<(), TopologyError> {
        let chunk = at.chunk();
        if self
            .chunks
            .get(&chunk)
            .is_some_and(|members| members.contains(&at))
        {
            return Ok(());
        }
        if self.size >= maximum_nodes {
            return Err(TopologyError::new("Registry capacity reached"));
        }
        self.chunks.entry(chunk).or_default().insert(at);
        self.size += 1;
        Ok(())
    }

    pub(super) fn remove(&mut self, at: Position) {
        let chunk = at.chunk();
        if let Some(members) = self.chunks.get_mut(&chunk)
            && members.remove(&at)
        {
            self.size -= 1;
            if members.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
    }

    pub(super) fn unload_chunk(&mut self, chunk: Chunk) {
        if let Some(members) = self.chunks.remove(&chunk) {
            self.size -= members.len();
        }
    }
}

/// 一个维度重建时的回放游标。Java: `PlatformTopology.Recovery`
#[derive(Debug)]
pub(super) struct Recovery {
    pub(super) chunks: Vec<Chunk>,
    pub(super) next: usize,
}

/// 诊断计数。Java: `PlatformTopology.Metrics`（没有 `failure`，见文件开头）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    pub dimensions: usize,
    pub queued: usize,
    pub chunk_loads: u64,
    pub chunk_unloads: u64,
    pub block_signals: u64,
    pub sampled_positions: u64,
    pub deferred_loads: u64,
    pub accessibility_changes: u64,
    pub closed: bool,
}

/// 重建和隔离的诊断计数。Java: `PlatformTopology.RecoveryMetrics`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryMetrics {
    pub rebuilds: u64,
    pub isolated_failures: u64,
    pub recovering_levels: usize,
    pub quarantined_chunks: usize,
    pub last_reason: String,
}

/// 一个服务器上所有维度的拓扑跟踪。Java: `PlatformTopology`
#[derive(Debug)]
pub struct PlatformTopology<L> {
    pub(super) maximum_nodes: usize,
    pub(super) maximum_sources: usize,
    pub(super) maximum_queued: usize,
    pub(super) work_per_tick: u32,
    /// 观察者自己维护导线索引（引擎）；这时用 `members`，不用 `worlds`。
    pub(super) observer_index: bool,
    pub(super) worlds: FastMap<L, ConductorRegistry>,
    pub(super) members: FastMap<L, Members>,
    /// 改动队列，按每个键第一次插入的顺序。
    pub(super) pending: LinkedMap<Key<L>, Change<L>>,
    pub(super) counts: Counts<L>,
    /// 见过加载、还没见过卸载的区块；重建时回放它们。
    pub(super) known_chunks: FastMap<L, LinkedMap<Chunk, ()>>,
    pub(super) recovering: Vec<(L, Recovery)>,
    /// 出错重建的退避：{次数, 上次重建的 tick, 下次允许的 tick}。
    pub(super) rebuild_backoff: FastMap<L, [i64; 3]>,
    pub(super) held_rebuilds: Vec<(L, String)>,
    /// 被隔离的区块 → 下次重试的 tick。
    pub(super) quarantined: LinkedMap<Key<L>, i64>,
    pub(super) recoveries: u64,
    pub(super) isolated_failures: u64,
    pub(super) readiness_revision: u64,
    pub(super) filtered_signals: u64,
    pub(super) last_recovery: String,
    pub(super) closed: bool,
    pub(super) chunk_loads: u64,
    pub(super) chunk_unloads: u64,
    pub(super) block_signals: u64,
    pub(super) sampled_positions: u64,
    pub(super) deferred_loads: u64,
    pub(super) accessibility_changes: u64,
    pub(super) queue_compactions: u64,
    pub(super) budget_tick: i64,
    pub(super) remaining_work: u32,
    /// `drain` 每次重复使用的缓冲。
    pub(super) batch: Vec<Change<L>>,
    pub(super) due: Vec<Key<L>>,
}

impl<L: Copy + Eq + std::hash::Hash> PlatformTopology<L> {
    /// 一个空的拓扑。它只通过之后的区块加载事件和方块事件发现导线，不扫描已经加载的区块。
    ///
    /// `observer_index`：观察者自己维护导线索引（Java: `Observer.keepsConductorIndex()`）。
    /// Java: 构造函数。"Positive limits and nonnegative conductor losses required"
    /// （损耗表在这里由 [`TopologyHost::sample`] 给，所以只检查上限）
    pub fn new(
        maximum_nodes: usize,
        maximum_sources: usize,
        maximum_queued: usize,
        work_per_tick: u32,
        observer_index: bool,
    ) -> Result<Self, TopologyError> {
        if maximum_nodes == 0
            || maximum_nodes > MAXIMUM_NODES_LIMIT
            || maximum_sources == 0
            || maximum_queued == 0
            || work_per_tick == 0
        {
            return Err(TopologyError::new(
                "Positive limits and nonnegative conductor losses required",
            ));
        }
        Ok(Self {
            maximum_nodes,
            maximum_sources,
            maximum_queued,
            work_per_tick,
            observer_index,
            worlds: FastMap::default(),
            members: FastMap::default(),
            pending: LinkedMap::new(),
            counts: Counts::new(),
            known_chunks: FastMap::default(),
            recovering: Vec::new(),
            rebuild_backoff: FastMap::default(),
            held_rebuilds: Vec::new(),
            quarantined: LinkedMap::new(),
            recoveries: 0,
            isolated_failures: 0,
            readiness_revision: 0,
            filtered_signals: 0,
            last_recovery: String::new(),
            closed: false,
            chunk_loads: 0,
            chunk_unloads: 0,
            block_signals: 0,
            sampled_positions: 0,
            deferred_loads: 0,
            accessibility_changes: 0,
            queue_compactions: 0,
            budget_tick: i64::MIN,
            remaining_work: 0,
            batch: Vec::new(),
            due: Vec::new(),
        })
    }

    /// 0.1.11.23：没有观察者感兴趣、所以没有排采样的邻居事件数。Java: `filteredSignals()`
    pub fn filtered_signals(&self) -> u64 {
        self.filtered_signals
    }

    /// 队列或者就绪状态每变一次就加一。缓存 `ready` / `chunk_ready` 结果的调用方要比较它。
    /// Java: `readinessRevision()`
    pub fn readiness_revision(&self) -> u64 {
        self.readiness_revision
    }

    /// 队列压缩和溢出重建的次数。Java: `queueCompactions()`
    pub fn queue_compactions(&self) -> u64 {
        self.queue_compactions
    }

    /// Java: `recoveryMetrics()`
    pub fn recovery_metrics(&self) -> RecoveryMetrics {
        RecoveryMetrics {
            rebuilds: self.recoveries,
            isolated_failures: self.isolated_failures,
            recovering_levels: self.recovering.len() + self.held_rebuilds.len(),
            quarantined_chunks: self.quarantined.len(),
            last_reason: self.last_recovery.clone(),
        }
    }

    /// Java: `metrics()`
    pub fn metrics(&self) -> Metrics {
        Metrics {
            dimensions: if self.observer_index {
                self.members.len()
            } else {
                self.worlds.len()
            },
            queued: self.pending.len(),
            chunk_loads: self.chunk_loads,
            chunk_unloads: self.chunk_unloads,
            block_signals: self.block_signals,
            sampled_positions: self.sampled_positions,
            deferred_loads: self.deferred_loads,
            accessibility_changes: self.accessibility_changes,
            closed: self.closed,
        }
    }

    /// 排一次对 `position` 的采样。不触发邻居事件的改动（改面、改角色）之后调用。
    /// Java: `changed(level, position)`
    pub fn changed(&mut self, host: &mut dyn TopologyHost<L>, level: L, position: Position) {
        self.enqueue(
            host,
            Change::new(Key::position(level, position), Kind::Sample),
            false,
        );
    }

    /// 邻居更新：给变了的位置和每个被通知的邻居各排一次采样。`skipped_side` 是没被通知的那一面
    /// （`Direction` 序号），`None` 表示六面都通知。Java: `onNeighbours(BlockEvent.NeighborNotifyEvent)`
    pub fn on_neighbours(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        level: L,
        at: Position,
        skipped_side: Option<u8>,
    ) {
        self.block_signals += 1;
        // 0.1.11.23：离任何电网都很远的方块更新（农场、红石时钟、树）以前会排七次采样。
        if !host.interested(level, at) {
            self.filtered_signals += 1;
            return;
        }
        self.changed(host, level, at);
        for face in 0..6u8 {
            if skipped_side == Some(face) {
                continue;
            }
            if let Some(neighbour) = at.adjacent(face) {
                self.changed(host, level, neighbour);
            }
        }
    }

    /// 区块加载：排一次整区块扫描。Java: `onChunkLoad(ChunkEvent.Load)`
    pub fn on_chunk_load(&mut self, host: &mut dyn TopologyHost<L>, level: L, chunk: Chunk) {
        self.chunk_loads += 1;
        self.enqueue(
            host,
            Change::new(Key::chunk(level, chunk), Kind::LoadChunk),
            false,
        );
    }

    /// 区块卸载：取消这个区块排着的工作，排一次索引项的移除。Java: `onChunkUnload(ChunkEvent.Unload)`
    pub fn on_chunk_unload(&mut self, host: &mut dyn TopologyHost<L>, level: L, chunk: Chunk) {
        self.chunk_unloads += 1;
        // Java 在这里只记一条日志（"Energy chunk unload callback failed"），不隔离。
        let _ = host.chunk_unloading(level, chunk);
        self.queue_chunk_removal(host, level, chunk);
    }

    /// 区块票据等级变化。`None` 是没有票据。只有“可访问”变了才排工作。
    /// Java: `onTicketLevel(ChunkTicketLevelUpdatedEvent)`
    pub fn on_ticket_level(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        level: L,
        chunk: Chunk,
        old_level: Option<u8>,
        new_level: Option<u8>,
    ) {
        let full = |ticket: Option<u8>| ticket.is_some_and(|ticket| ticket <= FULL_CHUNK_LEVEL);
        let (was_full, now_full) = (full(old_level), full(new_level));
        if was_full == now_full {
            return;
        }
        self.accessibility_changes += 1;
        // 区块可能在卸载事件之前很久就不可访问了；反过来，还留在内存里的区块可能不经过新的加载事件
        // 就重新可访问。
        if now_full {
            self.enqueue(
                host,
                Change::new(Key::chunk(level, chunk), Kind::LoadChunk),
                false,
            );
        } else {
            self.queue_chunk_removal(host, level, chunk);
        }
    }
}
