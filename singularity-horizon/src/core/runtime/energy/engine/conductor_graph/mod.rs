//! 不可变的无向导体图（可以有环、可以不连通）和它上面的最小损耗路由。
//! Java: core/runtime/energy/engine/ConductorGraph.java
//!
//! ## 链压缩
//! 真实的线缆网络大多是长直线、分支很少。度数不是 2 的顶点是**关键顶点**（分叉、端头、孤立导体）；
//! 每个纯度数 2 的环提一个成员当关键顶点。其余顶点恰好在一条**链**上：两个关键顶点之间一段
//! 极大的度数 2 顶点（两端可以是同一个关键顶点，即一个圈）。没有内部顶点的链就是关键顶点之间的一条边。
//!
//! 最短路只在关键顶点上搜索，每条链当作一条带权边；链内部顶点的代价由链两端的代价和一个前缀和
//! O(1) 得出。所以搜索的工作量和保留的路由内存正比于分量里关键顶点的个数
//! （[`ConductorGraph::search_weight`]），不是线缆长度。代价和逐顶点搜索完全相同；等价路径之间
//! 选哪一条可能不同。
//!
//! 一条路径的代价是路径上**所有**顶点（含起点和终点）的损耗之和。
//!
//! 和 Java 的差别：[`Routes`] 不持有图的引用（Rust 里它要进缓存），查询时把图传进去；
//! Java 抛异常的地方返回 [`GraphError`]；邻接表只在构造时用，建完就丢（Java 一直留着）。
//!
//! 文件：这里是图的构造；搜索和结果在 `routes.rs`。

mod routes;
#[cfg(test)]
mod tests;

pub use routes::Routes;

use std::fmt;

/// Java 版抛出的异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphError {
    /// Java: "Graph dimensions outside representable range"（没有顶点，或太多）
    DimensionsOutOfRange,
    /// Java: "Negative conductor loss"
    NegativeLoss,
    /// Java: "Invalid conductor ID"
    InvalidConductorId,
    /// Java: "Self or duplicate link"
    SelfOrDuplicateLink,
    /// Java: `ArithmeticException("A reachable route cost cannot fit in long")`
    CostOverflow,
    /// Java: `IllegalStateException("Unreachable contact")`
    UnreachableContact,
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DimensionsOutOfRange => "Graph dimensions outside representable range",
            Self::NegativeLoss => "Negative conductor loss",
            Self::InvalidConductorId => "Invalid conductor ID",
            Self::SelfOrDuplicateLink => "Self or duplicate link",
            Self::CostOverflow => "A reachable route cost cannot fit in long",
            Self::UnreachableContact => "Unreachable contact",
        })
    }
}

impl std::error::Error for GraphError {}

const NONE: u32 = u32::MAX;

/// 溢出的和饱和到 `i64::MAX`；饱和的代价永远不会被选成可达。Java: `saturatedAdd`
#[inline]
fn saturated_add(a: i64, b: i64) -> i64 {
    a.checked_add(b).unwrap_or(i64::MAX)
}

/// Java: `ConductorGraph`
#[derive(Clone, Debug)]
pub struct ConductorGraph {
    losses: Vec<i64>,
    /// 顶点 -> 分量标签（分量里最小的顶点 ID）。
    components: Vec<u32>,
    component_sizes: Vec<u32>,
    /// 顶点 -> 分量内的关键顶点序号；链内部顶点是 `NONE`。
    key_local: Vec<u32>,
    /// 分量标签 -> 分量序号（只有标签位置有值）。
    component_ordinal: Vec<u32>,
    /// 分量序号 -> `key_vertices` 里的 [起, 止)。
    component_key_start: Vec<u32>,
    key_vertices: Vec<u32>,
    /// 内部顶点 -> 链，以及它在链上的序号（从 A 端数）。
    chain_of: Vec<u32>,
    chain_index: Vec<u32>,
    /// 链 -> 两端的关键顶点和它的内部顶点切片。
    chain_a: Vec<u32>,
    chain_b: Vec<u32>,
    chain_start: Vec<u32>,
    chain_interior: Vec<u32>,
    /// `chain_prefix[chain_prefix_start[c] + i]` = 前 i 个内部顶点的损耗之和。
    chain_prefix_start: Vec<u32>,
    chain_prefix: Vec<i64>,
    /// 关键顶点 -> 弧；弧 = 链 × 2 + 方向（0：从 A 出发，1：从 B 出发）。
    arc_offsets: Vec<u32>,
    arcs: Vec<u32>,
}

impl ConductorGraph {
    /// `conductor_loss_milli[v]` 是顶点 v 的损耗；`links` 是无向边，不能有自环和重复。
    /// Java: `new ConductorGraph(long[] conductorLossMilli, int[][] links)`
    pub fn new(conductor_loss_milli: &[i64], links: &[[u32; 2]]) -> Result<Self, GraphError> {
        let count = conductor_loss_milli.len();
        if count == 0 || count >= i32::MAX as usize || links.len() > (i32::MAX as usize - 1) / 2 {
            return Err(GraphError::DimensionsOutOfRange);
        }
        if conductor_loss_milli.iter().any(|&loss| loss < 0) {
            return Err(GraphError::NegativeLoss);
        }
        let losses = conductor_loss_milli.to_vec();
        let mut offsets = vec![0u32; count + 1];
        // 0.1.10.44（P-7）：给边的键排序来找重复。
        let mut keys = Vec::with_capacity(links.len());
        for &[a, b] in links {
            if a as usize >= count || b as usize >= count {
                return Err(GraphError::InvalidConductorId);
            }
            if a == b {
                return Err(GraphError::SelfOrDuplicateLink);
            }
            keys.push(((a.min(b) as u64) << 32) | a.max(b) as u64);
            offsets[a as usize + 1] += 1;
            offsets[b as usize + 1] += 1;
        }
        keys.sort_unstable();
        if keys.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(GraphError::SelfOrDuplicateLink);
        }
        drop(keys);
        for i in 1..=count {
            offsets[i] += offsets[i - 1];
        }
        let mut neighbours = vec![0u32; links.len() * 2];
        let mut cursor = offsets.clone();
        for &[a, b] in links {
            neighbours[cursor[a as usize] as usize] = b;
            cursor[a as usize] += 1;
            neighbours[cursor[b as usize] as usize] = a;
            cursor[b as usize] += 1;
        }
        drop(cursor);
        let degree = |v: usize| offsets[v + 1] - offsets[v];
        let other = |v: usize, previous: u32| {
            let first = neighbours[offsets[v] as usize];
            if first != previous {
                first
            } else {
                neighbours[offsets[v] as usize + 1]
            }
        };

        // 给物理分量打标签（标签 = 分量里最小的顶点 ID）。端点机器不是导线顶点，不会把两个域并起来。
        let mut components = vec![NONE; count];
        let mut component_ordinal = vec![NONE; count];
        let mut queue = vec![0u32; count];
        let mut component_count = 0u32;
        for seed in 0..count {
            if components[seed] != NONE {
                continue;
            }
            component_ordinal[seed] = component_count;
            component_count += 1;
            let (mut head, mut tail) = (0usize, 0usize);
            queue[tail] = seed as u32;
            tail += 1;
            components[seed] = seed as u32;
            while head < tail {
                let vertex = queue[head] as usize;
                head += 1;
                for i in offsets[vertex]..offsets[vertex + 1] {
                    let next = neighbours[i as usize] as usize;
                    if components[next] != NONE {
                        continue;
                    }
                    components[next] = seed as u32;
                    queue[tail] = next as u32;
                    tail += 1;
                }
            }
        }
        drop(queue);
        let component_count = component_count as usize;
        let ordinal_of = |v: usize| component_ordinal[components[v] as usize] as usize;
        let mut component_sizes = vec![0u32; component_count];
        for v in 0..count {
            component_sizes[ordinal_of(v)] += 1;
        }

        // 关键顶点：度数 != 2，再加每个纯度数 2 的环里的一个成员。
        let mut key: Vec<bool> = (0..count).map(|v| degree(v) != 2).collect();
        let mut walked = vec![false; count];
        for start in 0..count {
            if key[start] || walked[start] {
                continue;
            }
            // 朝一个方向走；碰到关键顶点或走过的顶点，说明这一段止于关键顶点。回到起点说明是纯环。
            let (mut previous, mut vertex) = (start as u32, start);
            walked[start] = true;
            loop {
                let next = other(vertex, previous) as usize;
                if next == start {
                    key[start] = true;
                    break;
                }
                if key[next] || walked[next] {
                    break;
                }
                walked[next] = true;
                previous = vertex as u32;
                vertex = next;
            }
        }
        drop(walked);

        // 每个分量里给关键顶点连续编号，分量内按顶点 ID 升序。
        let mut component_key_start = vec![0u32; component_count + 1];
        for v in 0..count {
            if key[v] {
                component_key_start[ordinal_of(v) + 1] += 1;
            }
        }
        for i in 1..=component_count {
            component_key_start[i] += component_key_start[i - 1];
        }
        let mut key_vertices = vec![0u32; component_key_start[component_count] as usize];
        let mut key_local = vec![NONE; count];
        let mut fill = component_key_start[..component_count].to_vec();
        for v in 0..count {
            if !key[v] {
                continue;
            }
            let ordinal = ordinal_of(v);
            key_local[v] = fill[ordinal] - component_key_start[ordinal];
            key_vertices[fill[ordinal] as usize] = v as u32;
            fill[ordinal] += 1;
        }

        // 链。每条只发现一次：从 ID 较小的那端的关键顶点出发；关键顶点之间的直连边只在 a < b 时记。
        // 内部顶点在走的时候认领。
        let mut chain_of = vec![NONE; count];
        let mut chain_index = vec![0u32; count];
        let (mut chain_a, mut chain_b) = (Vec::new(), Vec::new());
        let mut chain_start = vec![0u32];
        let mut chain_interior = Vec::new();
        for a in 0..count {
            if !key[a] {
                continue;
            }
            for i in offsets[a]..offsets[a + 1] {
                let first = neighbours[i as usize] as usize;
                if key[first] {
                    if a < first {
                        chain_a.push(a as u32);
                        chain_b.push(first as u32);
                        chain_start.push(chain_interior.len() as u32);
                    }
                    continue;
                }
                if chain_of[first] != NONE {
                    continue; // 已经从另一端认领
                }
                let chain = chain_a.len() as u32;
                let (mut previous, mut vertex, mut index) = (a as u32, first, 0u32);
                while !key[vertex] {
                    chain_of[vertex] = chain;
                    chain_index[vertex] = index;
                    index += 1;
                    chain_interior.push(vertex as u32);
                    // 简单图里不可能有经过同一个关键顶点的两顶点圈（a-x-a）；
                    // 更长的圈会在这里回到 a，链正确结束。
                    let next = other(vertex, previous) as usize;
                    previous = vertex as u32;
                    vertex = next;
                }
                chain_a.push(a as u32);
                chain_b.push(vertex as u32);
                chain_start.push(chain_interior.len() as u32);
            }
        }
        let chain_count = chain_a.len();
        let mut chain_prefix_start = vec![0u32; chain_count + 1];
        for c in 0..chain_count {
            chain_prefix_start[c + 1] =
                chain_prefix_start[c] + (chain_start[c + 1] - chain_start[c]) + 1;
        }
        let mut chain_prefix = vec![0i64; chain_prefix_start[chain_count] as usize];
        for c in 0..chain_count {
            let base = chain_prefix_start[c] as usize;
            let mut sum = 0i64;
            for i in chain_start[c]..chain_start[c + 1] {
                sum = saturated_add(sum, losses[chain_interior[i as usize] as usize]);
                chain_prefix[base + (i - chain_start[c]) as usize + 1] = sum;
            }
        }
        // 每个关键顶点的弧（圈形链给同一个关键顶点贡献两个方向）。
        let mut arc_offsets = vec![0u32; count + 1];
        for c in 0..chain_count {
            arc_offsets[chain_a[c] as usize + 1] += 1;
            arc_offsets[chain_b[c] as usize + 1] += 1;
        }
        for i in 1..=count {
            arc_offsets[i] += arc_offsets[i - 1];
        }
        let mut arcs = vec![0u32; arc_offsets[count] as usize];
        let mut arc_cursor = arc_offsets[..count].to_vec();
        for c in 0..chain_count {
            let a = chain_a[c] as usize;
            arcs[arc_cursor[a] as usize] = 2 * c as u32; // 从 A 出发，朝 B 走
            arc_cursor[a] += 1;
            let b = chain_b[c] as usize;
            arcs[arc_cursor[b] as usize] = 2 * c as u32 + 1; // 从 B 出发，朝 A 走
            arc_cursor[b] += 1;
        }

        Ok(Self {
            losses,
            components,
            component_sizes,
            key_local,
            component_ordinal,
            component_key_start,
            key_vertices,
            chain_of,
            chain_index,
            chain_a,
            chain_b,
            chain_start,
            chain_interior,
            chain_prefix_start,
            chain_prefix,
            arc_offsets,
            arcs,
        })
    }

    /// 顶点数。
    #[inline]
    pub fn vertex_count(&self) -> usize {
        self.losses.len()
    }

    #[inline]
    fn check(&self, vertex: u32) -> Result<usize, GraphError> {
        if (vertex as usize) < self.losses.len() {
            Ok(vertex as usize)
        } else {
            Err(GraphError::InvalidConductorId)
        }
    }

    #[inline]
    fn ordinal(&self, vertex: usize) -> usize {
        self.component_ordinal[self.components[vertex] as usize] as usize
    }

    /// 物理导体分量的标签（分量里最小的顶点 ID）。Java: `componentOf`
    pub fn component_of(&self, vertex: u32) -> Result<u32, GraphError> {
        Ok(self.components[self.check(vertex)?])
    }

    /// 这个顶点所在分量的导体数。Java: `componentSize`
    pub fn component_size(&self, vertex: u32) -> Result<u32, GraphError> {
        let vertex = self.check(vertex)?;
        Ok(self.component_sizes[self.ordinal(vertex)])
    }

    /// 一次 [`ConductorGraph::routes_from`] 的搜索工作量和保留的内存：分量里关键顶点的个数。
    /// 至少 1，至多分量大小。Java: `searchWeight`
    pub fn search_weight(&self, vertex: u32) -> Result<u32, GraphError> {
        let vertex = self.check(vertex)?;
        let ordinal = self.ordinal(vertex);
        Ok((self.component_key_start[ordinal + 1] - self.component_key_start[ordinal]).max(1))
    }

    #[inline]
    fn interior_loss(&self, chain: usize) -> i64 {
        self.chain_prefix[self.chain_prefix_start[chain + 1] as usize - 1]
    }

    #[inline]
    fn interior_length(&self, chain: usize) -> u32 {
        self.chain_start[chain + 1] - self.chain_start[chain]
    }

    /// 链上内部顶点 [from, to) 的损耗之和，从 A 端数。
    #[inline]
    fn interior_range(&self, chain: usize, from: u32, to: u32) -> i64 {
        let base = self.chain_prefix_start[chain] as usize;
        self.chain_prefix[base + to as usize] - self.chain_prefix[base + from as usize]
    }
}
