//! 从一个导体出发的最小损耗搜索和它的结果。
//! Java: core/runtime/energy/engine/ConductorGraph.java 的 `routesFrom`、`Routes`、`VertexHeap`

use super::{ConductorGraph, GraphError, NONE, saturated_add};

const FROM_SOURCE: i32 = -1;
const SEED_A: i32 = -2;
const SEED_B: i32 = -3;

impl ConductorGraph {
    /// 从一个导体出发，到它所在分量每个顶点的最小损耗路由。Java: `routesFrom`
    pub fn routes_from(&self, source_contact: u32) -> Result<Routes, GraphError> {
        let source = self.check(source_contact)?;
        let ordinal = self.ordinal(source);
        let key_base = self.component_key_start[ordinal];
        let key_count = (self.component_key_start[ordinal + 1] - key_base) as usize;
        let mut costs = vec![0i64; key_count];
        let mut parents = vec![0i32; key_count];
        let mut counts = vec![0u32; key_count];
        let mut roots = vec![0u8; key_count];
        let mut known = vec![false; key_count];
        let mut settled = vec![false; key_count];
        let mut heap = VertexHeap::new(key_count);
        let source_chain = if self.key_local[source] != NONE {
            NONE
        } else {
            self.chain_of[source]
        };
        let source_index = if source_chain == NONE {
            0
        } else {
            self.chain_index[source]
        };
        if source_chain == NONE {
            let local = self.key_local[source] as usize;
            costs[local] = self.losses[source];
            parents[local] = FROM_SOURCE;
            counts[local] = 1;
            known[local] = true;
            heap.update(local as u32, &costs);
        } else {
            // 从源所在的链朝两端的关键顶点各走一次。
            let chain = source_chain as usize;
            let length = self.interior_length(chain);
            let (end_a, end_b) = (self.chain_a[chain] as usize, self.chain_b[chain] as usize);
            let toward_a = saturated_add(
                self.interior_range(chain, 0, source_index + 1),
                self.losses[end_a],
            );
            let toward_b = saturated_add(
                self.interior_range(chain, source_index, length),
                self.losses[end_b],
            );
            let mut seed = |local: usize, cost: i64, parent: i32, count: u32| {
                if known[local] && costs[local] <= cost {
                    return;
                }
                costs[local] = cost;
                parents[local] = parent;
                counts[local] = count;
                known[local] = true;
                roots[local] = if parent == SEED_A { 1 } else { 2 };
                heap.update(local as u32, &costs);
            };
            seed(
                self.key_local[end_a] as usize,
                toward_a,
                SEED_A,
                source_index + 2,
            );
            seed(
                self.key_local[end_b] as usize,
                toward_b,
                SEED_B,
                length - source_index + 1,
            );
        }
        while let Some(local) = heap.take(&costs) {
            let local = local as usize;
            settled[local] = true;
            if costs[local] == i64::MAX {
                return Err(GraphError::CostOverflow);
            }
            let vertex = self.key_vertices[key_base as usize + local] as usize;
            for i in self.arc_offsets[vertex]..self.arc_offsets[vertex + 1] {
                let arc = self.arcs[i as usize];
                let chain = (arc >> 1) as usize;
                let far = if arc & 1 == 0 {
                    self.chain_b[chain] as usize
                } else {
                    self.chain_a[chain] as usize
                };
                let next = self.key_local[far] as usize;
                if settled[next] {
                    continue;
                }
                let proposed = saturated_add(
                    saturated_add(costs[local], self.interior_loss(chain)),
                    self.losses[far],
                );
                if !known[next] || proposed < costs[next] {
                    costs[next] = proposed;
                    parents[next] = arc as i32;
                    counts[next] = counts[local] + self.interior_length(chain) + 1;
                    roots[next] = roots[local];
                    known[next] = true;
                    heap.update(next as u32, &costs);
                }
            }
        }
        Ok(Routes {
            component: self.components[source],
            costs,
            parents,
            counts,
            roots,
            settled,
            source: source_contact,
            source_chain,
            source_index,
        })
    }
}

/// 到一个目标的选定通路：从哪一侧进它所在的链。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Via {
    /// 目标是关键顶点。
    Key,
    /// 目标和源在同一条链上，直接沿链走。
    Direct,
    /// 从链的 A 端进。
    A,
    /// 从链的 B 端进。
    B,
}

#[derive(Clone, Copy, Debug)]
struct Resolved {
    cost: i64,
    count: u32,
    via: Via,
}

/// 一次搜索的结果。不引用世界，也不引用图；拓扑变了由调用方换掉。
/// Java: `ConductorGraph.Routes`
#[derive(Clone, Debug)]
pub struct Routes {
    component: u32,
    costs: Vec<i64>,
    parents: Vec<i32>,
    counts: Vec<u32>,
    /// 每个关键顶点的路由从源的哪一侧出发（1 = 朝 A，2 = 朝 B）；源是关键顶点时为 0。
    roots: Vec<u8>,
    settled: Vec<bool>,
    source: u32,
    source_chain: u32,
    source_index: u32,
}

impl Routes {
    /// 搜索的起点。
    #[inline]
    pub fn source(&self) -> u32 {
        self.source
    }

    fn resolve(&self, graph: &ConductorGraph, target: u32) -> Result<Option<Resolved>, GraphError> {
        let target = graph.check(target)?;
        if graph.components[target] != self.component {
            return Ok(None);
        }
        let local = graph.key_local[target];
        if local != NONE {
            let local = local as usize;
            if !self.settled[local] {
                return Ok(None);
            }
            return Ok(Some(Resolved {
                cost: self.costs[local],
                count: self.counts[local],
                via: Via::Key,
            }));
        }
        let chain = graph.chain_of[target] as usize;
        let index = graph.chain_index[target];
        let length = graph.interior_length(chain);
        let mut best: Option<Resolved> = None;
        if graph.chain_of[target] == self.source_chain {
            let (from, to) = (
                index.min(self.source_index),
                index.max(self.source_index) + 1,
            );
            best = Some(Resolved {
                cost: graph.interior_range(chain, from, to),
                count: to - from,
                via: Via::Direct,
            });
        }
        // 只从“自己的路由没有沿这条链走过”的那一端进链；否则不会更便宜，还会重复顶点。
        let a = graph.key_local[graph.chain_a[chain] as usize] as usize;
        if self.settled[a] && self.enters_fresh(a, chain, index, true) {
            let cost = saturated_add(self.costs[a], graph.interior_range(chain, 0, index + 1));
            if best.is_none_or(|found| cost < found.cost) {
                best = Some(Resolved {
                    cost,
                    count: self.counts[a] + index + 1,
                    via: Via::A,
                });
            }
        }
        let b = graph.key_local[graph.chain_b[chain] as usize] as usize;
        if self.settled[b] && self.enters_fresh(b, chain, index, false) {
            let cost = saturated_add(self.costs[b], graph.interior_range(chain, index, length));
            if best.is_none_or(|found| cost < found.cost) {
                best = Some(Resolved {
                    cost,
                    count: self.counts[b] + length - index,
                    via: Via::B,
                });
            }
        }
        if best.is_some_and(|found| found.cost == i64::MAX) {
            return Err(GraphError::CostOverflow);
        }
        Ok(best)
    }

    fn enters_fresh(&self, local: usize, chain: usize, index: u32, from_a: bool) -> bool {
        if chain as u32 == self.source_chain {
            // 这里每条路由都从这条链出发：从 A 进，只有当它是朝 B 离开源、且目标在 A 一侧时才行；反之亦然。
            return if from_a {
                self.roots[local] == 2 && index < self.source_index
            } else {
                self.roots[local] == 1 && index > self.source_index
            };
        }
        let parent = self.parents[local];
        parent < 0 || (parent as u32 >> 1) as usize != chain
    }

    /// `receiver_contact` 和源连通。Java: `reaches`
    pub fn reaches(
        &self,
        graph: &ConductorGraph,
        receiver_contact: u32,
    ) -> Result<bool, GraphError> {
        Ok(self.resolve(graph, receiver_contact)?.is_some())
    }

    /// 到 `receiver_contact` 的最小路径损耗（含两端）；不连通时为 `None`
    /// （Java 的 `lossMilliTo` 抛 "Unreachable contact"）。
    pub fn loss_milli_to(
        &self,
        graph: &ConductorGraph,
        receiver_contact: u32,
    ) -> Result<Option<i64>, GraphError> {
        Ok(self
            .resolve(graph, receiver_contact)?
            .map(|found| found.cost))
    }

    /// [`Routes::visit_path`] 回调的次数，含源和接收方。Java: `vertexCountTo`
    pub fn vertex_count_to(
        &self,
        graph: &ConductorGraph,
        receiver_contact: u32,
    ) -> Result<u32, GraphError> {
        self.resolve(graph, receiver_contact)?
            .map(|found| found.count)
            .ok_or(GraphError::UnreachableContact)
    }

    /// 沿选定的路径从接收方走回源，两端都访问。Java: `visitPath`
    pub fn visit_path(
        &self,
        graph: &ConductorGraph,
        receiver_contact: u32,
        mut visitor: impl FnMut(u32),
    ) -> Result<(), GraphError> {
        let found = self
            .resolve(graph, receiver_contact)?
            .ok_or(GraphError::UnreachableContact)?;
        let interior =
            |chain: usize, i: u32| graph.chain_interior[(graph.chain_start[chain] + i) as usize];
        let mut key = match found.via {
            Via::Key => receiver_contact,
            via => {
                let chain = graph.chain_of[receiver_contact as usize] as usize;
                let index = graph.chain_index[receiver_contact as usize];
                match via {
                    Via::Direct => {
                        let mut i = index;
                        loop {
                            visitor(interior(chain, i));
                            if i == self.source_index {
                                return Ok(());
                            }
                            if self.source_index > i {
                                i += 1;
                            } else {
                                i -= 1;
                            }
                        }
                    }
                    Via::A => {
                        for i in (0..=index).rev() {
                            visitor(interior(chain, i));
                        }
                        graph.chain_a[chain]
                    }
                    _ => {
                        for i in index..graph.interior_length(chain) {
                            visitor(interior(chain, i));
                        }
                        graph.chain_b[chain]
                    }
                }
            }
        };
        loop {
            visitor(key);
            let parent = self.parents[graph.key_local[key as usize] as usize];
            if parent == FROM_SOURCE {
                return Ok(());
            }
            if parent == SEED_A || parent == SEED_B {
                let chain = self.source_chain as usize;
                if parent == SEED_A {
                    for i in 0..=self.source_index {
                        visitor(interior(chain, i));
                    }
                } else {
                    for i in (self.source_index..graph.interior_length(chain)).rev() {
                        visitor(interior(chain, i));
                    }
                }
                return Ok(());
            }
            let chain = (parent as u32 >> 1) as usize;
            let length = graph.interior_length(chain);
            if parent & 1 == 0 {
                // 从 A 到达 B：内部顶点按 B -> A 走，然后是 A
                for i in (0..length).rev() {
                    visitor(interior(chain, i));
                }
                key = graph.chain_a[chain];
            } else {
                // 从 B 到达 A
                for i in 0..length {
                    visitor(interior(chain, i));
                }
                key = graph.chain_b[chain];
            }
        }
    }
}

/// 带位置索引的二叉堆：代价降低后不会留下重复或过期的条目。
/// 顺序是（代价，序号）的全序，所以取出顺序是确定的。Java: `ConductorGraph.VertexHeap`
struct VertexHeap {
    nodes: Vec<u32>,
    positions: Vec<u32>,
}

impl VertexHeap {
    fn new(capacity: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(capacity),
            positions: vec![NONE; capacity],
        }
    }

    #[inline]
    fn less(costs: &[i64], a: u32, b: u32) -> bool {
        let (cost_a, cost_b) = (costs[a as usize], costs[b as usize]);
        cost_a < cost_b || (cost_a == cost_b && a < b)
    }

    #[inline]
    fn swap(&mut self, a: usize, b: usize) {
        self.nodes.swap(a, b);
        self.positions[self.nodes[a] as usize] = a as u32;
        self.positions[self.nodes[b] as usize] = b as u32;
    }

    /// 加入一个顶点，或在它的代价降低后把它上移。
    fn update(&mut self, vertex: u32, costs: &[i64]) {
        let mut at = self.positions[vertex as usize];
        if at == NONE {
            at = self.nodes.len() as u32;
            self.nodes.push(vertex);
            self.positions[vertex as usize] = at;
        }
        let mut at = at as usize;
        while at > 0 {
            let parent = (at - 1) / 2;
            if !Self::less(costs, self.nodes[at], self.nodes[parent]) {
                break;
            }
            self.swap(at, parent);
            at = parent;
        }
    }

    fn take(&mut self, costs: &[i64]) -> Option<u32> {
        let result = *self.nodes.first()?;
        self.positions[result as usize] = NONE;
        let last = self.nodes.pop()?;
        if !self.nodes.is_empty() {
            self.nodes[0] = last;
            self.positions[last as usize] = 0;
            let size = self.nodes.len();
            let mut at = 0usize;
            loop {
                let mut child = 2 * at + 1;
                if child >= size {
                    break;
                }
                if child + 1 < size && Self::less(costs, self.nodes[child + 1], self.nodes[child]) {
                    child += 1;
                }
                if !Self::less(costs, self.nodes[child], self.nodes[at]) {
                    break;
                }
                self.swap(at, child);
                at = child;
            }
        }
        Some(result)
    }
}
