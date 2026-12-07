//! 快照的发布：只重建被编辑碰到的分量、给新岛编号、路由搜索的缓存。
//! Java: core/runtime/energy/engine/ConductorRegistry.java 的 `snapshot`、`number`、`rebuildDirty`、
//! `dissolve`、`build`、`link`、`routes`

use std::collections::VecDeque;
use std::sync::Arc;

use super::island::{Island, NO_OFFSET};
use super::{ConductorRegistry, Entry, Member, Position, RegistryError, Scratch, SearchBudget};
use super::{FastSet, Snapshot};
use crate::core::runtime::energy::engine::conductor_graph::{ConductorGraph, Routes};

impl ConductorRegistry {
    /// 把任意多次编辑合并成一次重建，给出当前的拓扑。只有含被编辑位置（或其邻居）的分量会重建；
    /// 没有编辑时直接返回，不做任何工作。Java: `snapshot()`
    pub fn snapshot(&mut self) -> Result<Snapshot<'_>, RegistryError> {
        if !self.snapshot_valid {
            self.publish()?;
        }
        Ok(Snapshot::new(self))
    }

    fn publish(&mut self) -> Result<(), RegistryError> {
        self.rebuild_dirty()?;
        self.number()?;
        self.ordered.clear();
        self.ordered.extend(
            self.islands
                .iter()
                .flatten()
                .map(|entry| entry.island.clone()),
        );
        self.ordered.sort_unstable_by_key(|island| island.offset());
        self.offsets.clear();
        self.offsets
            .extend(self.ordered.iter().map(|island| island.offset()));
        self.total = self
            .ordered
            .iter()
            .map(|island| island.positions.len())
            .sum();
        self.rebuilds += 1;
        self.route_computations = 0;
        self.snapshot_valid = true;
        Ok(())
    }

    /// 给每个新分量发“已经发出去的最大 ID”之后的顶点 ID（新分量之间按最小位置排序）。
    /// 范围用完时所有分量重建，从 0 重新编号。Java: `number()`（0.1.11.0）
    fn number(&mut self) -> Result<(), RegistryError> {
        let mut needed = 0u64;
        let mut any = false;
        for entry in self.islands.iter().flatten() {
            if entry.island.offset() == NO_OFFSET {
                any = true;
                needed += entry.island.positions.len() as u64;
            }
        }
        if !any {
            return Ok(());
        }
        if self.next_vertex as u64 + needed > self.vertex_limit as u64 {
            for entry in self.islands.iter().flatten() {
                entry.island.end();
                self.dirty.extend(entry.island.positions.iter().copied());
            }
            self.rebuild_dirty()?;
            self.next_vertex = 0;
            self.renumberings += 1;
        }
        let mut fresh = std::mem::take(&mut self.scratch.fresh);
        fresh.clear();
        fresh.extend(
            self.islands
                .iter()
                .flatten()
                .filter(|entry| entry.island.offset() == NO_OFFSET)
                .map(|entry| entry.island.clone()),
        );
        fresh.sort_unstable_by_key(|island| island.positions[0]);
        for island in fresh.drain(..) {
            island.set_offset(self.next_vertex);
            self.next_vertex += island.positions.len() as u32;
        }
        self.scratch.fresh = fresh;
        Ok(())
    }

    /// 重建被标记位置所在的分量；其余分量原样不动。Java: `rebuildDirty()`
    fn rebuild_dirty(&mut self) -> Result<(), RegistryError> {
        if self.dirty.is_empty() {
            self.last_rebuilt = 0;
            self.last_kept = self.live as u32;
            return Ok(());
        }
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut dirty = std::mem::take(&mut self.dirty);
        let result = self.rebuild_marked(&dirty, &mut scratch);
        dirty.clear();
        self.dirty = dirty;
        self.scratch = scratch;
        result
    }

    fn rebuild_marked(
        &mut self,
        dirty: &FastSet<Position>,
        scratch: &mut Scratch,
    ) -> Result<(), RegistryError> {
        scratch.work.clear();
        scratch.assigned.clear();
        for &at in dirty {
            if let Some(member) = self.component_at.get(&at).copied() {
                self.dissolve(member.slot, &mut scratch.work);
            }
            if self.available(at) {
                scratch.work.push_back(at);
            }
        }
        let mut kept = self.live as i64;
        let mut rebuilt = 0u32;
        while let Some(start) = scratch.work.pop_front() {
            if scratch.assigned.contains(&start) || !self.available(start) {
                continue;
            }
            // 按连接规则做广度优先搜索；碰到的活着的分量并进来。
            scratch.group.clear();
            scratch.queue.clear();
            scratch.queue.push_back(start);
            scratch.assigned.insert(start);
            while let Some(at) = scratch.queue.pop_front() {
                scratch.group.push(at);
                let open = self.conductors[&at].faces;
                for face in 0..6u8 {
                    if open & (1 << face) == 0 {
                        continue;
                    }
                    let Some(next) = at.adjacent(face) else {
                        continue;
                    };
                    if !self.linked_to(next, face) || scratch.assigned.contains(&next) {
                        continue;
                    }
                    if let Some(member) = self.component_at.get(&next).copied() {
                        self.dissolve(member.slot, &mut scratch.work);
                        kept -= 1;
                    }
                    scratch.assigned.insert(next);
                    scratch.queue.push_back(next);
                }
            }
            self.build(&mut scratch.group, &mut scratch.losses, &mut scratch.links)?;
            rebuilt += 1;
        }
        self.last_rebuilt = rebuilt;
        self.last_kept = kept.max(0) as u32;
        self.rebuilt_total += rebuilt as u64;
        Ok(())
    }

    /// 拆掉一个活着的分量：它的位置进 `work`，它缓存的路由搜索全部释放。Java: `dissolve(component, work)`
    fn dissolve(&mut self, slot: u32, work: &mut VecDeque<Position>) {
        let Some(entry) = self.islands[slot as usize].take() else {
            return;
        };
        entry.island.end();
        self.live -= 1;
        self.free_slots.push(slot);
        for &at in &entry.island.positions {
            if self
                .component_at
                .get(&at)
                .is_some_and(|member| member.slot == slot)
            {
                self.component_at.remove(&at);
            }
            work.push_back(at);
        }
        for &source in &entry.cached_sources {
            if self.routes.remove((slot, source)) {
                self.cached_route_vertices -= search_weight(&entry.island.graph, source);
            }
        }
    }

    /// 用一组连通的位置建一个分量。Java: `build(group)` + `link`
    fn build(
        &mut self,
        group: &mut [Position],
        losses: &mut Vec<i64>,
        links: &mut Vec<[u32; 2]>,
    ) -> Result<(), RegistryError> {
        group.sort_unstable();
        let slot = self
            .free_slots
            .last()
            .copied()
            .unwrap_or(self.islands.len() as u32);
        losses.clear();
        let mut faces = Vec::with_capacity(group.len());
        for (local, &at) in group.iter().enumerate() {
            let conductor = self.conductors[&at];
            losses.push(conductor.loss);
            faces.push(conductor.faces);
            self.component_at.insert(
                at,
                Member {
                    slot,
                    local: local as u32,
                },
            );
        }
        links.clear();
        for (local, &at) in group.iter().enumerate() {
            // 每对只连一次：+X、+Y、+Z，和旧的全局构建同一个顺序。
            for face in [5u8, 1, 3] {
                let Some(next) = at.adjacent(face) else {
                    continue;
                };
                let Some(target) = self.component_at.get(&next) else {
                    continue;
                };
                if target.slot == slot
                    && faces[local] & (1 << face) != 0
                    && faces[target.local as usize] & (1 << (face ^ 1)) != 0
                {
                    links.push([local as u32, target.local]);
                }
            }
        }
        let graph = match ConductorGraph::new(losses, links) {
            Ok(graph) => graph,
            Err(error) => {
                // 输入由这张表自己生成，走不到这里；真走到了也不留下指向空槽位的条目。
                for at in group.iter() {
                    self.component_at.remove(at);
                }
                return Err(error.into());
            }
        };
        let entry = Entry {
            island: Arc::new(Island::new(group.to_vec(), faces, graph)),
            cached_sources: FastSet::default(),
        };
        if self.free_slots.pop().is_some() {
            self.islands[slot as usize] = Some(entry);
        } else {
            self.islands.push(Some(entry));
        }
        self.live += 1;
        Ok(())
    }

    /// 岛 `slot` 里从 `source` 出发的搜索：缓存里有就用缓存的（不花额度）；没有就在额度内现算，
    /// 额度不够时返回 `None`。Java: `routes(snapshot, component, source, budget)`
    pub(super) fn routes(
        &mut self,
        slot: u32,
        source: u32,
        budget: Option<&mut SearchBudget>,
    ) -> Result<Option<Arc<Routes>>, RegistryError> {
        let key = (slot, source);
        if let Some(found) = self.routes.get(key) {
            return Ok(Some(found));
        }
        let Some(entry) = self.islands[slot as usize].as_ref() else {
            return Err(RegistryError::StaleIsland);
        };
        // 链压缩后的搜索：工作量和路由数组的大小都正比于关键顶点数。
        let weight = entry.island.graph.search_weight(source)?;
        if let Some(budget) = budget
            && !budget.try_consume(weight)?
        {
            return Ok(None);
        }
        let result = Arc::new(entry.island.graph.routes_from(source)?);
        self.route_computations += 1;
        let weight = weight as i64;
        if weight <= self.maximum_cached_route_vertices {
            while !self.routes.is_empty()
                && (self.routes.len() >= self.maximum_cached_sources
                    || self.cached_route_vertices > self.maximum_cached_route_vertices - weight)
            {
                let Some((evicted_slot, evicted_source)) = self.routes.pop_eldest() else {
                    break;
                };
                if let Some(evicted) = self.islands[evicted_slot as usize].as_mut() {
                    evicted.cached_sources.remove(&evicted_source);
                    self.cached_route_vertices -=
                        search_weight(&evicted.island.graph, evicted_source);
                }
            }
            self.routes.insert(key, result.clone());
            if let Some(entry) = self.islands[slot as usize].as_mut() {
                entry.cached_sources.insert(source);
            }
            self.cached_route_vertices += weight;
        }
        Ok(Some(result))
    }
}

/// 已经缓存过的源一定是合法顶点。
#[inline]
fn search_weight(graph: &ConductorGraph, source: u32) -> i64 {
    graph
        .search_weight(source)
        .map_or(0, |weight| weight as i64)
}
