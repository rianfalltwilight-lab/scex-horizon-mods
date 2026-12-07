//! 执行队列里的改动：取一批、采样、区块扫描，以及出错之后的隔离和重建。
//! Java: PlatformTopology.java 的 `drain`、`apply`、`scanChunk`、`sample`、`quarantine`、
//!       `beginRecovery`、`pumpRecovery`、`rebuild`、`isolateChunk`、`physicalBlockChanged`

use super::super::consts::{
    QUARANTINE_RETRY_TICKS, REBUILD_BACKOFF_FIRST_TICKS, REBUILD_BACKOFF_FORGET_TICKS,
    REBUILD_BACKOFF_MAX_SHIFT, REBUILD_BACKOFF_MAX_TICKS, RECOVERY_REASON_OVERFLOW,
};
use super::{
    Change, Chunk, ChunkScan, Key, Kind, PlatformTopology, Recovery, Target, TopologyError,
    TopologyHost,
};
use crate::core::runtime::energy::engine::conductor_registry::{ConductorRegistry, Position};
use crate::core::runtime::energy::engine::consts::ALL_FACES;

impl<L: Copy + Eq + std::hash::Hash> PlatformTopology<L> {
    /// 一次区块方块状态写入：直接转给观察者，不排采样（索引由邻居事件或者 `changed` 更新）。
    /// 观察者失败时只隔离 `at` 所在的区块。Java: `physicalBlockChanged`
    pub fn physical_block_changed(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        level: L,
        at: Position,
        now: i64,
    ) {
        if self.closed {
            return;
        }
        if let Err(error) = host.block_changed(level, at) {
            self.quarantine(host, Key::chunk(level, at.chunk()), error, now);
        }
    }

    /// 隔离 `position` 所在的区块。引擎自己在这个区块上的工作失败时调用。Java: `isolateChunk`
    pub fn isolate_chunk(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        level: L,
        position: Position,
        error: TopologyError,
        now: i64,
    ) {
        self.quarantine(host, Key::chunk(level, position.chunk()), error, now);
    }

    /// 隔离一个区块并移除它的索引项。被隔离的区块不 `chunk_ready`，它的维度不 `ready`，但维度里别的
    /// 区块照常工作。20 tick 后 `pump_recovery` 给它排一次 `LoadChunk`，失败就每 20 tick 再试；
    /// 一次成功的区块改动把它从隔离表里拿掉。Java: `quarantine`
    pub(super) fn quarantine(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        key: Key<L>,
        error: TopologyError,
        now: i64,
    ) {
        if self.closed {
            return;
        }
        let Some(chunk) = key.chunk_of() else {
            return;
        };
        self.readiness_revision += 1;
        if self
            .quarantined
            .insert(key, now + QUARANTINE_RETRY_TICKS)
            .is_none()
        {
            self.isolated_failures += 1;
        }
        self.last_recovery = error.0;
        if let Err(removal_failure) = self.remove_chunk(host, key.level, chunk) {
            self.last_recovery = removal_failure.0;
        }
    }

    /// 开始重建这些维度：关掉索引、通知观察者、忘掉隔离表里它们的区块，并记下要回放的已知区块。
    /// 调用方已经把这些维度排着的改动拿掉了。重建不删任何余额。Java: `beginRecovery`
    pub(super) fn begin_recovery(&mut self, host: &mut dyn TopologyHost<L>, levels: &[L]) {
        self.readiness_revision += 1;
        for &level in levels {
            let chunks: Vec<Chunk> = self
                .known_chunks
                .get(&level)
                .map(|known| known.keys().copied().collect())
                .unwrap_or_default();
            let recovery = Recovery { chunks, next: 0 };
            match self
                .recovering
                .iter_mut()
                .find(|(other, _)| *other == level)
            {
                Some(entry) => entry.1 = recovery,
                None => self.recovering.push((level, recovery)),
            }
            self.worlds.remove(&level);
            self.members.remove(&level);
            host.level_removed(level);
            self.quarantined.retain(|key, _| key.level != level);
            self.recoveries += 1;
        }
        self.last_recovery.clear();
        self.last_recovery.push_str(RECOVERY_REASON_OVERFLOW);
    }

    /// 丢掉 `level` 排着的所有改动，整个重建它的索引。两次出错重建之间有退避：第一次之后等 20 tick，
    /// 每次翻倍到 1200，6000 tick 没有重建就从头算；退避期间要的重建先挂着（这期间维度不结算）。
    /// Java: `rebuild(level, reason)`
    pub fn rebuild(&mut self, host: &mut dyn TopologyHost<L>, level: L, reason: &str, now: i64) {
        if self.closed {
            return;
        }
        let backoff = self
            .rebuild_backoff
            .entry(level)
            .or_insert([0, i64::MIN / 2, i64::MIN]);
        if now < backoff[2] {
            match self
                .held_rebuilds
                .iter_mut()
                .find(|(other, _)| *other == level)
            {
                Some(entry) => {
                    entry.1.clear();
                    entry.1.push_str(reason);
                }
                None => self.held_rebuilds.push((level, reason.to_owned())),
            }
            self.readiness_revision += 1;
            return;
        }
        if now - backoff[1] > REBUILD_BACKOFF_FORGET_TICKS {
            backoff[0] = 0;
        }
        backoff[0] += 1;
        backoff[1] = now;
        let shift = REBUILD_BACKOFF_MAX_SHIFT.min(backoff[0] - 1);
        backoff[2] = now + REBUILD_BACKOFF_MAX_TICKS.min(REBUILD_BACKOFF_FIRST_TICKS << shift);
        self.held_rebuilds.retain(|(other, _)| *other != level);
        let counts = &mut self.counts;
        self.pending.retain(|key, change| {
            if key.level == level {
                counts.removed(change);
            }
            key.level != level
        });
        self.begin_recovery(host, &[level]);
        self.last_recovery.clear();
        self.last_recovery.push_str(reason);
    }

    /// 把重建和隔离的工作挪进队列，队列有多少空位挪多少（绝不超过 `maximum_queued`，所以不会触发
    /// 压缩或者新的重建）。一个维度的区块都回放完、又没有挡住的改动排着时，它离开重建。
    /// Java: `pumpRecovery`
    fn pump_recovery(&mut self, host: &mut dyn TopologyHost<L>, now: i64) {
        // 0.1.11.32：挂着的重建在退避结束时开始
        if !self.held_rebuilds.is_empty() {
            for (level, reason) in self.held_rebuilds.clone() {
                let allowed = self
                    .rebuild_backoff
                    .get(&level)
                    .is_none_or(|backoff| now >= backoff[2]);
                if allowed {
                    self.rebuild(host, level, &reason, now);
                }
            }
        }
        let mut index = 0;
        while index < self.recovering.len() {
            let level = self.recovering[index].0;
            loop {
                let scan = &mut self.recovering[index].1;
                if self.pending.len() >= self.maximum_queued || scan.next >= scan.chunks.len() {
                    break;
                }
                let chunk = scan.chunks[scan.next];
                scan.next += 1;
                // 重建记下已知区块之后，区块可能已经卸载了；回放它会造出一个永远等不到的延迟加载。
                let known = self
                    .known_chunks
                    .get(&level)
                    .is_some_and(|known| known.contains_key(&chunk));
                if known {
                    self.enqueue(
                        host,
                        Change::new(Key::chunk(level, chunk), Kind::LoadChunk),
                        true,
                    );
                }
            }
            index += 1;
        }
        self.due.clear();
        for (key, &retry_at) in self.quarantined.iter() {
            if retry_at <= now {
                self.due.push(*key);
            }
        }
        for at in 0..self.due.len() {
            if self.pending.len() >= self.maximum_queued {
                break;
            }
            let key = self.due[at];
            // 重试之前先定下一次重试的时间，这样失败的重试又等 20 tick。
            self.quarantined.insert(key, now + QUARANTINE_RETRY_TICKS);
            self.enqueue(host, Change::new(key, Kind::LoadChunk), true);
        }
        // 只剩延迟加载的维度在这里离开重建：不在的区块不能拖住整个维度。
        let blocking = &self.counts.blocking_by_level;
        self.recovering.retain(|(level, scan)| {
            !(scan.next == scan.chunks.len() && !blocking.contains_key(level))
        });
    }

    /// 按队列顺序取出改动并执行，最多用完这个 tick 剩下的工作量。一个服务器 tick 里所有维度的 tick 和
    /// 服务器 tick 共用 `work_per_tick`；每取出一条改动占一个单位。一条改动失败时隔离它的区块（维度
    /// 范围的改动失败则重建维度），同一批里别的改动照常执行。
    ///
    /// `only_level`：只取这个维度的改动；`None` 取所有维度的。
    /// Java: `onTick`（`None`）、`onLevelTick`（`Some`）→ `drain(onlyLevel)`
    pub fn drain(&mut self, host: &mut dyn TopologyHost<L>, now: i64, only_level: Option<L>) {
        if self.closed {
            return;
        }
        self.pump_recovery(host, now);
        // 新的服务器 tick 把额度补满。
        if now != self.budget_tick {
            self.budget_tick = now;
            self.remaining_work = self.work_per_tick;
        }
        if self.remaining_work == 0
            || self.pending.is_empty()
            || only_level.is_some_and(|level| !self.counts.pending_by_level.contains_key(&level))
        {
            return;
        }
        let mut batch = std::mem::take(&mut self.batch);
        batch.clear();
        let counts = &mut self.counts;
        let taken = self.pending.take_in_order(
            self.remaining_work as usize,
            |key, _| only_level.is_none_or(|level| key.level == level),
            |_, change| {
                counts.removed(&change);
                batch.push(change);
            },
        );
        self.remaining_work -= taken as u32;
        for change in batch.drain(..) {
            let key = change.key;
            match self.apply(host, change) {
                // 只有这条改动把区块处理完了，区块才算恢复；重新排队的扫描或者延迟加载留着隔离。
                Ok(()) => {
                    if matches!(key.target, Target::Chunk(_)) && !self.pending.contains_key(&key) {
                        self.quarantined.remove(&key);
                    }
                }
                Err(error) => match key.chunk_key() {
                    Some(chunk) => self.quarantine(host, chunk, error, now),
                    // Java 先记下异常再调 `beginRecovery`，后者又把原因改成“队列溢出”那一句，照搬。
                    None => self.begin_recovery(host, &[key.level]),
                },
            }
        }
        self.batch = batch;
        let pending = &self.counts.pending_by_level;
        self.recovering.retain(|(level, scan)| {
            !(scan.next == scan.chunks.len() && !pending.contains_key(level))
        });
        self.readiness_revision += 1;
    }

    /// 移除一个区块的索引项并通知观察者（维度没有索引时也通知）。Java: `removeChunk`
    fn remove_chunk(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        level: L,
        chunk: Chunk,
    ) -> Result<(), TopologyError> {
        if let Some(registry) = self.worlds.get_mut(&level) {
            registry.unload_chunk(chunk.0, chunk.1);
        }
        if let Some(known) = self.members.get_mut(&level) {
            known.unload_chunk(chunk);
        }
        host.chunk_removed(level, chunk)
    }

    /// 队列里有更新的改动让这一条没用了：排着的维度卸载，或者同一个区块排着的加载 / 卸载。
    /// 排着的采样和延迟加载不算。Java: `superseded(change)`
    fn superseded(&self, key: Key<L>) -> bool {
        if self.pending.contains_key(&Key::level(key.level)) {
            return true;
        }
        key.chunk_key()
            .and_then(|chunk| self.pending.get(&chunk))
            .is_some_and(|newer| matches!(newer.kind, Kind::LoadChunk | Kind::UnloadChunk))
    }

    /// 采样区块扫描里的位置，直到扫完、工作量用完、或者有更新的改动取代了这次扫描。
    /// 还有位置没采样就作为 `ScanChunk` 放回队列。
    ///
    /// `prepaid`：取出这条改动时占的那个单位算在第一个位置上（`ScanChunk`）；`LoadChunk` 的那个单位
    /// 已经花在取位置表上了。Java: `scanChunk`
    fn scan_chunk(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        key: Key<L>,
        mut scan: ChunkScan,
        mut prepaid: bool,
    ) -> Result<(), TopologyError> {
        while scan.next < scan.positions.len() {
            if self.superseded(key) {
                return Ok(());
            }
            if !prepaid {
                if self.remaining_work == 0 {
                    break;
                }
                self.remaining_work -= 1;
            }
            prepaid = false;
            let at = scan.positions[scan.next];
            scan.next += 1;
            self.sample(host, key.level, at)?;
        }
        if scan.next < scan.positions.len() && !self.superseded(key) {
            let rest = Change {
                key,
                kind: Kind::ScanChunk,
                scan: Some(scan),
            };
            self.enqueue(host, rest, true);
        }
        Ok(())
    }

    /// 执行一条取出来的改动。
    ///
    /// 区块不在时：区块改动先移除一次旧的索引项，再作为 `DeferredLoad` 等着；位置改动移除区块的
    /// 索引项后丢掉。区块在时：区块改动先移除旧的索引项再从头扫描；`ScanChunk` 只有区块还是原来那次
    /// 加载时才接着扫。Java: `apply(change)`
    fn apply(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        change: Change<L>,
    ) -> Result<(), TopologyError> {
        let key = change.key;
        let level = key.level;
        let (chunk, position) = match key.target {
            Target::Level => {
                // 只有 `UnloadLevel` 是维度范围的。
                self.worlds.remove(&level);
                self.members.remove(&level);
                host.level_removed(level);
                return Ok(());
            }
            Target::Chunk(chunk) => (chunk, None),
            Target::Position(at) => (at.chunk(), Some(at)),
        };
        if change.kind == Kind::UnloadChunk {
            return self.remove_chunk(host, level, chunk);
        }
        if self.superseded(key) {
            return Ok(());
        }
        let Some(token) = host.chunk(level, chunk) else {
            if position.is_some() {
                return self.remove_chunk(host, level, chunk);
            }
            // 先撤掉旧的路由，再让这次重试不挡别人；区块一直不在时不重复通知。
            if change.kind != Kind::DeferredLoad {
                self.remove_chunk(host, level, chunk)?;
            }
            if self.superseded(key) {
                return Ok(());
            }
            self.deferred_loads += 1;
            self.enqueue(host, Change::new(key, Kind::DeferredLoad), true);
            return Ok(());
        };
        if let Some(at) = position {
            return self.sample(host, level, at);
        }
        match change.scan {
            Some(scan) if change.kind == Kind::ScanChunk && scan.token == token => {
                self.scan_chunk(host, key, scan, true)
            }
            _ => {
                // 整个重扫：先移除，上次扫描之后删掉的方块实体才会消失。
                self.remove_chunk(host, level, chunk)?;
                if self.superseded(key) {
                    return Ok(());
                }
                let mut positions = Vec::new();
                host.block_entity_positions(level, chunk, &mut positions);
                let scan = ChunkScan {
                    token,
                    positions,
                    next: 0,
                };
                self.scan_chunk(host, key, scan, false)
            }
        }
    }

    /// 读一个已加载区块里的位置并更新它的索引项，然后通知观察者。
    /// Java: `sample`。"Registered conductor requires a block entity"、"Invalid conductor face mask"、
    /// "Registry capacity reached"
    fn sample(
        &mut self,
        host: &mut dyn TopologyHost<L>,
        level: L,
        at: Position,
    ) -> Result<(), TopologyError> {
        let sampled = host.sample(level, at);
        if let Some(loss) = sampled.loss {
            if !sampled.has_block_entity {
                return Err(TopologyError::new(
                    "Registered conductor requires a block entity",
                ));
            }
            let faces = host.conductor_faces(level, at)?;
            if self.observer_index {
                // 0.1.11.0（P-8）：导线由观察者登记；这里做和登记表一样的检查（面掩码、容量）。
                if faces & !ALL_FACES != 0 {
                    return Err(TopologyError::new("Invalid conductor face mask"));
                }
                self.members
                    .entry(level)
                    .or_default()
                    .put(at, self.maximum_nodes)?;
            } else {
                let (nodes, sources) = (self.maximum_nodes, self.maximum_sources);
                let registry = match self.worlds.entry(level) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => entry.insert(
                        ConductorRegistry::new(nodes, sources)
                            .map_err(|error| TopologyError::new(error.to_string()))?,
                    ),
                };
                registry
                    .put_with_faces(at, loss, faces)
                    .map_err(|error| TopologyError::new(error.to_string()))?;
            }
        } else if self.observer_index {
            if let Some(known) = self.members.get_mut(&level) {
                known.remove(at);
            }
        } else if let Some(registry) = self.worlds.get_mut(&level) {
            registry.remove(at);
        }
        self.sampled_positions += 1;
        host.position(level, at)
    }
}
