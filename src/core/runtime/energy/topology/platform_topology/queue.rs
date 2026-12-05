//! 改动队列的进出和就绪查询。
//! Java: PlatformTopology.java 的 `enqueue`、`compactChange`、`queueChunkRemoval`、`onLevelUnload`、
//!       `ready`、`operational`、`chunkReady`、`snapshot`、`close`

use super::super::linked_map::LinkedMap;
use super::{Change, Chunk, Key, Kind, PlatformTopology, Target, TopologyError, TopologyHost};
use crate::core::runtime::energy::engine::conductor_registry::{ConductorRegistry, Snapshot};

impl<L: Copy + Eq + std::hash::Hash> PlatformTopology<L> {
    /// 拿掉一个区块排着的所有区块改动和位置改动，再排一次 `UnloadChunk`。Java: `queueChunkRemoval`
    pub(super) fn queue_chunk_removal(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        level: L,
        chunk: Chunk,
    ) {
        let counts = &mut self.counts;
        self.pending.retain(|key, change| {
            let matches = key.level == level
                && !matches!(key.target, Target::Level)
                && key.chunk_of() == Some(chunk);
            if matches {
                counts.removed(change);
            }
            !matches
        });
        self.enqueue(
            host,
            Change::new(Key::chunk(level, chunk), Kind::UnloadChunk),
            false,
        );
    }

    /// 维度卸载：丢掉它排着的所有工作、重建和隔离状态，排一次 `UnloadLevel`。
    /// Java: `onLevelUnload(LevelEvent.Unload)`
    pub fn on_level_unload(&mut self, host: &mut dyn TopologyHost<L>, level: L) {
        self.pending.retain(|key, _| key.level != level);
        self.counts.pending_by_level.remove(&level);
        self.counts.blocking_by_level.remove(&level);
        self.counts
            .pending_chunks
            .retain(|key, _| key.level != level);
        self.recovering.retain(|(other, _)| *other != level);
        self.known_chunks.remove(&level);
        self.quarantined.retain(|key, _| key.level != level);
        self.held_rebuilds.retain(|(other, _)| *other != level);
        self.rebuild_backoff.remove(&level);
        self.enqueue(
            host,
            Change::new(Key::level(level), Kind::UnloadLevel),
            false,
        );
    }

    /// 往队列里加一条改动，或者换掉同一个键的那条。`retry` 是拓扑自己产生的改动（重试、扫描的后续、
    /// 回放），它不换掉队列里更新的同键改动。Java: `enqueue(change, retry)`
    pub(super) fn enqueue(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        change: Change<L>,
        retry: bool,
    ) {
        if self.closed {
            return;
        }
        let level = change.key.level;
        // 任何提前返回之前先更新已知区块表：重建回放的就是它。
        match change.kind {
            Kind::UnloadLevel => {
                self.known_chunks.remove(&level);
            }
            Kind::UnloadChunk => {
                if let (Some(known), Some(chunk)) =
                    (self.known_chunks.get_mut(&level), change.key.chunk_of())
                {
                    known.remove(&chunk);
                }
                self.quarantined.remove(&change.key);
            }
            Kind::LoadChunk | Kind::Sample => {
                // 采样只在它的区块现在已加载时才把区块记进去。
                if let Some(chunk) = change.key.chunk_of()
                    && (change.kind == Kind::LoadChunk || host.chunk(level, chunk).is_some())
                {
                    self.known_chunks
                        .entry(level)
                        .or_default()
                        .insert(chunk, ());
                }
            }
            Kind::DeferredLoad | Kind::ScanChunk => {}
        }
        let queued = self.pending.contains_key(&change.key);
        if retry && queued {
            return;
        }
        self.readiness_revision += 1;
        if !queued && self.pending.len() >= self.maximum_queued {
            self.compact(host, change);
            return;
        }
        self.counts.add_blocking(&change);
        match self.pending.get_mut(&change.key) {
            // 被换掉的那条留着它的维度计数，只去掉它“挡住”的计数。
            Some(previous) => {
                let previous = std::mem::replace(previous, change);
                self.counts.remove_blocking(&previous);
            }
            None => {
                *self.counts.pending_by_level.entry(level).or_insert(0) += 1;
                self.pending.insert(change.key, change);
            }
        }
    }

    /// 队列满了：压缩成每个区块一条；还是太多就丢掉所有排着的工作、重建涉及的维度。
    /// Java: `enqueue` 里 `pending.size() >= maximumQueued` 的分支
    fn compact(&mut self, host: &mut dyn TopologyHost<L>, change: Change<L>) {
        let mut compacted = LinkedMap::new();
        for (_, queued) in self.pending.drain_in_order() {
            compact_change(&mut compacted, queued);
        }
        compact_change(&mut compacted, change);
        self.pending.clear();
        self.counts.clear();
        self.queue_compactions += 1;
        if compacted.len() > self.maximum_queued {
            // 不同的区块太多了。重建一个维度占用的队列是有上限的。
            let mut levels: Vec<L> = Vec::new();
            for key in compacted.keys() {
                if !levels.contains(&key.level) {
                    levels.push(key.level);
                }
            }
            self.begin_recovery(host, &levels);
            return;
        }
        for (key, queued) in compacted.drain_in_order() {
            *self.counts.pending_by_level.entry(key.level).or_insert(0) += 1;
            self.counts.add_blocking(&queued);
            self.pending.insert(key, queued);
        }
    }

    /// 挡住就绪的改动还在排着。Java: `pendingFor(level)`
    fn pending_for(&self, level: L) -> bool {
        self.counts.blocking_by_level.contains_key(&level)
    }

    /// 这个维度的整个索引是完整、最新的。Java: `ready(level)`
    pub fn ready(&self, level: L) -> bool {
        self.operational(level)
            && !self.pending_for(level)
            && !self.quarantined.keys().any(|key| key.level == level)
    }

    /// 拓扑开着、维度不在重建、没有排着的维度卸载。这是 `chunk_ready` 的前提，不代表每个区块都就绪。
    /// Java: `operational(level)`（服务器线程和“维度还登记着”的检查由适配层保证）
    pub fn operational(&self, level: L) -> bool {
        !self.closed
            && !self.recovering.iter().any(|(other, _)| *other == level)
            && !self.held_rebuilds.iter().any(|(other, _)| *other == level)
            && !self.pending.contains_key(&Key::level(level))
    }

    /// 一个区块的索引项是完整、最新的。Java: `chunkReady(level, chunk)`
    pub fn chunk_ready(&self, level: L, chunk: Chunk) -> bool {
        let key = Key::chunk(level, chunk);
        self.operational(level)
            && !self.counts.pending_chunks.contains_key(&key)
            && !self.quarantined.contains_key(&key)
    }

    /// 这个维度的导线索引的快照（拓扑自己维护索引时）。维度没就绪时报错。
    /// Java: `snapshot(level)`。"Topology is pending, closed, failed or on another thread"
    ///
    /// 观察者自己维护索引时（`observer_index`）这里没有索引可给：调用方先问 `ready`，再用自己的登记表。
    pub fn snapshot(&mut self, level: L) -> Result<Snapshot<'_>, TopologyError> {
        if !self.ready(level) || self.observer_index {
            return Err(TopologyError::new(
                "Topology is pending, closed, failed or on another thread",
            ));
        }
        let (nodes, sources) = (self.maximum_nodes, self.maximum_sources);
        let registry = match self.worlds.entry(level) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert(
                ConductorRegistry::new(nodes, sources)
                    .map_err(|error| TopologyError::new(error.to_string()))?,
            ),
        };
        registry
            .snapshot()
            .map_err(|error| TopologyError::new(error.to_string()))
    }

    /// 关掉所有索引、丢掉所有排着的工作。之后所有状态查询答 `false`，所有事件处理什么都不做。
    /// Java: `close()`
    pub fn close(&mut self, host: &mut dyn TopologyHost<L>) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.worlds.clear();
        self.members.clear();
        host.cleared();
        self.pending.clear();
        self.counts.clear();
        self.known_chunks.clear();
        self.recovering.clear();
        self.quarantined.clear();
        self.held_rebuilds.clear();
        self.rebuild_backoff.clear();
    }
}

/// 把一条改动并进压缩后的队列（每个区块最多一条）。
///
/// 规则：`UnloadLevel` 换掉它的维度的所有项，并吸收这个维度之后的项；`UnloadChunk` 还是卸载；
/// 别的改动都变成它所在区块的 `LoadChunk`；位置改动不换掉它的区块排着的卸载。
/// Java: `compactChange`
fn compact_change<L: Copy + Eq + std::hash::Hash>(
    compacted: &mut LinkedMap<Key<L>, Change<L>>,
    change: Change<L>,
) {
    let level = change.key.level;
    let level_key = Key::level(level);
    if change.kind == Kind::UnloadLevel {
        compacted.retain(|key, _| key.level != level);
        compacted.insert(level_key, change);
        return;
    }
    if compacted.contains_key(&level_key) {
        return;
    }
    let Some(key) = change.key.chunk_key() else {
        return;
    };
    if matches!(change.key.target, Target::Position(_)) {
        // 之后的坐标通知不能撤销一次明确的卸载。
        if compacted
            .get(&key)
            .is_some_and(|previous| previous.kind == Kind::UnloadChunk)
        {
            return;
        }
        compacted.insert(key, Change::new(key, Kind::LoadChunk));
    } else if change.kind == Kind::UnloadChunk {
        compacted.insert(key, change);
    } else {
        compacted.insert(key, Change::new(key, Kind::LoadChunk));
    }
}
