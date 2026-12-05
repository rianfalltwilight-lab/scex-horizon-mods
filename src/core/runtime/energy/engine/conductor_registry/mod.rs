//! 六邻格点阵上导体的登记表：有上限、增量维护。不访问、不加载世界。
//! Java: core/runtime/energy/engine/ConductorRegistry.java
//!
//! ## 连通分量（0.1.10.20，G1）和岛（0.1.11.0，P-3）
//! 登记表给每个连通分量留一张图。一次编辑只标记被编辑的位置和它的六个邻居；下一次
//! [`ConductorRegistry::snapshot`] 只重建含有被标记位置的分量，其余分量保留自己的图和缓存的路由搜索。
//! 一个分量是一个**岛**：碰到它的编辑当场结束它（[`ConductorRegistry::is_current_island`] 从那时起为 false），
//! 下一次快照建出新的岛。没被碰过的岛在之后每个快照里身份、顶点 ID、路由搜索都不变。
//!
//! - 顶点 ID：新岛从“已经发出去的最大 ID”之后取号（同一次快照里的新岛按最小位置排序），活着的时候不变；
//!   岛内顶点是它的位置按升序。ID 不再连续。ID 范围用完时所有岛重建并从 0 重新编号
//!   （[`ConductorRegistry::renumberings`]）。
//! - 路由缓存是所有岛共用的一个 LRU，有源数和路由顶点数两个上限。
//!
//! ## 和 Java 的差别
//! - Java 的 `Snapshot` 是会被编辑作废的对象（“lease”）。这里 [`Snapshot`] 借用登记表（`&mut`），
//!   借用期间编译器不允许编辑，所以不需要 "Stale snapshot" 的运行时检查，也没有 `isCurrent(snapshot)`。
//! - [`RouteIndex`]、[`Path`] 和 Java 一样绑定到岛而不是快照：它们持有岛和搜索结果的 `Arc`，
//!   每次使用检查岛是否还有效，失效时返回 [`RegistryError::StaleIsland`]（Java 抛异常）。
//! - 线程约束由 `&mut` 保证，没有 owner 线程检查；`close()` 是 `Drop`。
//! - 重建用的工作区留在登记表里重复使用。稳态（没有编辑、路由命中缓存）下 `snapshot()` 和
//!   `routes_from` 不分配内存。

mod island;
mod rebuild;
mod snapshot;
#[cfg(test)]
mod tests;

pub use island::IslandRef;
pub use snapshot::{Path, PathKey, RouteIndex, Snapshot};

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use super::conductor_graph::GraphError;
use super::consts::ALL_FACES;
use super::hash::{FastMap, FastSet};
use island::{Island, RouteCache};

/// 导体的位置。坐标由平台适配层给；这里不加载任何位置。顺序是先 x、再 y、再 z。
/// Java: `ConductorRegistry.Position`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Position {
    #[inline]
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// 面 `face` 那一侧的邻居；坐标溢出时没有。面的编号：下、上、北（−Z）、南（+Z）、西（−X）、东（+X）。
    /// Java: `ConductorRegistry.adjacent`（面号不在 0..6 时 Java 抛 "Invalid face"，这里返回 `None`）
    #[inline]
    pub fn adjacent(self, face: u8) -> Option<Self> {
        let Self { x, y, z } = self;
        Some(match face {
            0 => Self::new(x, y.checked_sub(1)?, z),
            1 => Self::new(x, y.checked_add(1)?, z),
            2 => Self::new(x, y, z.checked_sub(1)?),
            3 => Self::new(x, y, z.checked_add(1)?),
            4 => Self::new(x.checked_sub(1)?, y, z),
            5 => Self::new(x.checked_add(1)?, y, z),
            _ => return None,
        })
    }

    /// 所在区块的坐标。Java: `chunkKey(at)` 的 `at.x >> 4, at.z >> 4`
    /// （Java 再用 MurmurHash3 收尾函数混合成 long；这里直接拿坐标对当键，哈希器做同样的混合）。
    #[inline]
    pub(crate) const fn chunk(self) -> (i32, i32) {
        (self.x >> 4, self.z >> 4)
    }
}

/// Java 版抛出的异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RegistryError {
    /// "Positive bounded registry/cache sizes required"
    InvalidBounds,
    /// "Positive route-array budget required"
    InvalidRouteBudget,
    /// "Vertex ID range below the node bound"
    VertexRangeBelowNodes,
    /// "Invalid conductor face mask"
    InvalidFaceMask,
    /// "Negative conductor loss"
    NegativeLoss,
    /// "Registry capacity reached"
    CapacityReached,
    /// "Unknown conductor face"
    UnknownFace,
    /// "Unregistered conductor position"
    UnregisteredPosition,
    /// "Unknown conductor ID"
    UnknownConductorId,
    /// "Unreachable conductor"
    Unreachable,
    /// "Stale or foreign-thread island"
    StaleIsland,
    /// "Positive search budget required"
    InvalidSearchBudget,
    /// "Search budget must be reset before use"
    BudgetNotReset,
    /// 图抛出的异常。
    Graph(GraphError),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidBounds => "Positive bounded registry/cache sizes required",
            Self::InvalidRouteBudget => "Positive route-array budget required",
            Self::VertexRangeBelowNodes => "Vertex ID range below the node bound",
            Self::InvalidFaceMask => "Invalid conductor face mask",
            Self::NegativeLoss => "Negative conductor loss",
            Self::CapacityReached => "Registry capacity reached",
            Self::UnknownFace => "Unknown conductor face",
            Self::UnregisteredPosition => "Unregistered conductor position",
            Self::UnknownConductorId => "Unknown conductor ID",
            Self::Unreachable => "Unreachable conductor",
            Self::StaleIsland => "Stale or foreign-thread island",
            Self::InvalidSearchBudget => "Positive search budget required",
            Self::BudgetNotReset => "Search budget must be reset before use",
            Self::Graph(error) => return error.fmt(f),
        })
    }
}

impl std::error::Error for RegistryError {}

impl From<GraphError> for RegistryError {
    fn from(error: GraphError) -> Self {
        Self::Graph(error)
    }
}

/// 一个世界 tick 里所有选路共用的工作额度。缓存没命中的搜索开始前按分量的关键顶点数扣；
/// 同一个 tick 里重复 `reset` 不会补回已经用掉的额度。
/// Java: `ConductorRegistry.SearchBudget`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchBudget {
    maximum_vertices: i64,
    tick: i64,
    remaining_vertices: i64,
    initialized: bool,
}

impl SearchBudget {
    /// Java: `new SearchBudget(maximumVerticesPerTick)`
    pub const fn new(maximum_vertices_per_tick: i64) -> Result<Self, RegistryError> {
        if maximum_vertices_per_tick <= 0 {
            return Err(RegistryError::InvalidSearchBudget);
        }
        Ok(Self {
            maximum_vertices: maximum_vertices_per_tick,
            tick: 0,
            remaining_vertices: 0,
            initialized: false,
        })
    }

    /// Java: `reset(currentTick)`
    #[inline]
    pub fn reset(&mut self, current_tick: i64) {
        if self.initialized && self.tick == current_tick {
            return;
        }
        self.tick = current_tick;
        self.remaining_vertices = self.maximum_vertices;
        self.initialized = true;
    }

    /// 付不起的搜索不动额度，留到以后再试。Java: `tryConsume(vertices)`
    #[inline]
    pub fn try_consume(&mut self, vertices: u32) -> Result<bool, RegistryError> {
        if !self.initialized {
            return Err(RegistryError::BudgetNotReset);
        }
        if vertices as i64 > self.remaining_vertices {
            return Ok(false);
        }
        self.remaining_vertices -= vertices as i64;
        Ok(true)
    }

    /// Java: `remainingVertices()`
    #[inline]
    pub fn remaining_vertices(&self) -> Result<i64, RegistryError> {
        if !self.initialized {
            return Err(RegistryError::BudgetNotReset);
        }
        Ok(self.remaining_vertices)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Conductor {
    loss: i64,
    faces: u8,
}

/// 一个位置属于哪个岛（槽位）以及它在岛里的序号。
/// Java: `componentAt` + 每个分量自己的 `local` 表，合成一张表。
#[derive(Clone, Copy, Debug)]
struct Member {
    slot: u32,
    local: u32,
}

#[derive(Debug)]
struct Entry {
    island: Arc<Island>,
    /// 这个岛里有缓存路由搜索的源顶点。
    cached_sources: FastSet<u32>,
}

/// 重建用的工作区。
#[derive(Debug, Default)]
struct Scratch {
    work: VecDeque<Position>,
    queue: VecDeque<Position>,
    assigned: FastSet<Position>,
    group: Vec<Position>,
    losses: Vec<i64>,
    links: Vec<[u32; 2]>,
    fresh: Vec<Arc<Island>>,
}

/// Java: `ConductorRegistry`
#[derive(Debug)]
pub struct ConductorRegistry {
    maximum_nodes: usize,
    maximum_cached_sources: usize,
    maximum_cached_route_vertices: i64,
    /// 顶点 ID 的范围；下一个新岛从 `next_vertex` 开始。
    vertex_limit: u32,
    next_vertex: u32,
    renumberings: u64,
    conductors: FastMap<Position, Conductor>,
    chunks: FastMap<(i32, i32), FastSet<Position>>,
    inactive_chunks: FastSet<(i32, i32)>,
    revision: u64,
    rebuilds: u64,
    /// 已经建进某个岛的可用导体。
    component_at: FastMap<Position, Member>,
    islands: Vec<Option<Entry>>,
    free_slots: Vec<u32>,
    live: usize,
    /// 所在分量要重建的位置（被编辑的位置和它们的邻居）。
    dirty: FastSet<Position>,
    routes: RouteCache,
    cached_route_vertices: i64,
    last_rebuilt: u32,
    last_kept: u32,
    rebuilt_total: u64,
    // 当前快照
    snapshot_valid: bool,
    ordered: Vec<Arc<Island>>,
    offsets: Vec<u32>,
    total: usize,
    route_computations: u64,
    scratch: Scratch,
}

impl ConductorRegistry {
    /// Java: `new ConductorRegistry(maximumNodes, maximumCachedSources)`
    /// （路由顶点上限是两者的乘积，顶点 ID 范围是整个 `int`）
    pub fn new(maximum_nodes: usize, maximum_cached_sources: usize) -> Result<Self, RegistryError> {
        let vertices = (maximum_nodes as i64).saturating_mul(maximum_cached_sources as i64);
        Self::with_limits(
            maximum_nodes,
            maximum_cached_sources,
            vertices,
            i32::MAX as u32,
        )
    }

    /// 同时限制保留的源数和路由数组的总大小，并给出顶点 ID 的范围 `[0, vertex_limit)`
    /// （不小于 `maximum_nodes`；范围小就经常重新编号，给测试用）。
    /// Java: `new ConductorRegistry(maximumNodes, maximumCachedSources, maximumCachedRouteVertices, vertexLimit)`
    pub fn with_limits(
        maximum_nodes: usize,
        maximum_cached_sources: usize,
        maximum_cached_route_vertices: i64,
        vertex_limit: u32,
    ) -> Result<Self, RegistryError> {
        if maximum_nodes == 0
            || maximum_nodes > (i32::MAX as usize - 1) / 6
            || maximum_cached_sources == 0
        {
            return Err(RegistryError::InvalidBounds);
        }
        if maximum_cached_route_vertices <= 0 {
            return Err(RegistryError::InvalidRouteBudget);
        }
        if (vertex_limit as usize) < maximum_nodes || vertex_limit > i32::MAX as u32 {
            return Err(RegistryError::VertexRangeBelowNodes);
        }
        Ok(Self {
            maximum_nodes,
            maximum_cached_sources,
            maximum_cached_route_vertices,
            vertex_limit,
            next_vertex: 0,
            renumberings: 0,
            conductors: FastMap::default(),
            chunks: FastMap::default(),
            inactive_chunks: FastSet::default(),
            revision: 0,
            rebuilds: 0,
            component_at: FastMap::default(),
            islands: Vec::new(),
            free_slots: Vec::new(),
            live: 0,
            dirty: FastSet::default(),
            routes: RouteCache::default(),
            cached_route_vertices: 0,
            last_rebuilt: 0,
            last_kept: 0,
            rebuilt_total: 0,
            snapshot_valid: false,
            ordered: Vec::new(),
            offsets: Vec::new(),
            total: 0,
            route_computations: 0,
            scratch: Scratch::default(),
        })
    }

    /// Java: `changed()`：版本号加一，当前快照作废。
    #[inline]
    fn changed(&mut self) {
        self.revision += 1;
        self.snapshot_valid = false;
    }

    /// 标记一个位置和它的六个邻居：它们的分量在下一次快照时重建。Java: `touch(at)`
    fn touch(&mut self, at: Position) {
        self.mark(at);
        for face in 0..6 {
            if let Some(next) = at.adjacent(face) {
                self.mark(next);
            }
        }
    }

    /// 被标记的位置当场结束它所在的岛，不等下一次快照（0.1.11.0，P-3）。Java: `mark(at)`
    #[inline]
    fn mark(&mut self, at: Position) {
        self.dirty.insert(at);
        if let Some(member) = self.component_at.get(&at)
            && let Some(entry) = &self.islands[member.slot as usize]
        {
            entry.island.end();
        }
    }

    /// 登记或替换一个六面全开的导体。Java: `put(at, lossMilli)`
    pub fn put(&mut self, at: Position, loss_milli: i64) -> Result<bool, RegistryError> {
        self.put_with_faces(at, loss_milli, ALL_FACES)
    }

    /// `at` 已经登记，或者还放得下一个导体（0.1.11.32，线缆审计 E-1）。
    /// 要加导体的调用方先问：到上限时 `put` 仍然报错。Java: `hasRoomFor(at)`
    #[inline]
    pub fn has_room_for(&self, at: Position) -> bool {
        self.conductors.contains_key(&at) || self.conductors.len() < self.maximum_nodes
    }

    /// 登记或替换。和原来完全相同的更新返回 `false`，缓存的工作全部保留；
    /// 只改面掩码也会让经过它的路由作废。Java: `put(at, lossMilli, openFaces)`
    pub fn put_with_faces(
        &mut self,
        at: Position,
        loss_milli: i64,
        open_faces: u8,
    ) -> Result<bool, RegistryError> {
        if open_faces & !ALL_FACES != 0 {
            return Err(RegistryError::InvalidFaceMask);
        }
        if loss_milli < 0 {
            return Err(RegistryError::NegativeLoss);
        }
        let next = Conductor {
            loss: loss_milli,
            faces: open_faces,
        };
        let previous = self.conductors.get(&at).copied();
        if previous == Some(next) {
            return Ok(false);
        }
        if previous.is_none() && self.conductors.len() >= self.maximum_nodes {
            return Err(RegistryError::CapacityReached);
        }
        self.changed();
        self.conductors.insert(at, next);
        if previous.is_none() {
            self.chunks.entry(at.chunk()).or_default().insert(at);
        }
        self.touch(at);
        Ok(true)
    }

    /// Java: `remove(at)`
    pub fn remove(&mut self, at: Position) -> bool {
        if !self.conductors.contains_key(&at) {
            return false;
        }
        self.changed();
        self.conductors.remove(&at);
        let key = at.chunk();
        if let Some(members) = self.chunks.get_mut(&key) {
            members.remove(&at);
            if members.is_empty() {
                self.chunks.remove(&key);
                self.inactive_chunks.remove(&key);
            }
        }
        self.touch(at);
        true
    }

    /// 卸载一个区块，返回移除的导体数。工作量正比于这个区块里登记的导体，不是整个世界。
    /// Java: `unloadChunk(chunkX, chunkZ)`
    pub fn unload_chunk(&mut self, chunk_x: i32, chunk_z: i32) -> usize {
        let key = (chunk_x, chunk_z);
        let Some(members) = self.chunks.remove(&key) else {
            return 0;
        };
        self.changed();
        for &at in &members {
            self.conductors.remove(&at);
            self.touch(at);
        }
        self.inactive_chunks.remove(&key);
        members.len()
    }

    /// 保留登记，但把不可用区块里的导体排除在所有路由之外。状态没变或区块里没有导体时返回 `false`。
    /// Java: `setChunkActive(chunkX, chunkZ, available)`
    pub fn set_chunk_active(&mut self, chunk_x: i32, chunk_z: i32, available: bool) -> bool {
        let key = (chunk_x, chunk_z);
        if !self.chunks.contains_key(&key) || self.inactive_chunks.contains(&key) == !available {
            return false;
        }
        self.changed();
        if available {
            self.inactive_chunks.remove(&key);
        } else {
            self.inactive_chunks.insert(key);
        }
        // touch 要 `&mut self`：先把这个区块的成员表拿出来，标记完再放回去。
        if let Some(members) = self.chunks.remove(&key) {
            for &at in &members {
                self.touch(at);
            }
            self.chunks.insert(key, members);
        }
        true
    }

    /// 登记的导体数（含不可用区块里的）。Java: `size()`
    #[inline]
    pub fn size(&self) -> usize {
        self.conductors.len()
    }

    /// 不建快照的成员查询。Java: `containsRegistered(at)`
    #[inline]
    pub fn contains_registered(&self, at: Position) -> bool {
        self.conductors.contains_key(&at)
    }

    /// 常数时间的接触查询；没有导体的位置没有开着的面。Java: `permitsRegistered(at, face)`
    #[inline]
    pub fn permits_registered(&self, at: Position, face: u8) -> Result<bool, RegistryError> {
        if face >= 6 {
            return Err(RegistryError::UnknownFace);
        }
        Ok(self
            .conductors
            .get(&at)
            .is_some_and(|conductor| conductor.faces & (1 << face) != 0))
    }

    /// Java: `revision()`
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// 建过多少次快照。Java: `rebuildCount()`
    #[inline]
    pub fn rebuild_count(&self) -> u64 {
        self.rebuilds
    }

    /// 上一次快照重建了几个分量。Java: `lastRebuiltComponents()`
    #[inline]
    pub fn last_rebuilt_components(&self) -> u32 {
        self.last_rebuilt
    }

    /// 上一次快照原样保留了几个分量。Java: `lastKeptComponents()`
    #[inline]
    pub fn last_kept_components(&self) -> u32 {
        self.last_kept
    }

    /// Java: `rebuiltComponentsTotal()`
    #[inline]
    pub fn rebuilt_components_total(&self) -> u64 {
        self.rebuilt_total
    }

    /// 顶点 ID 范围被用完、所有岛重建并重新编号的次数。Java: `renumberings()`
    #[inline]
    pub fn renumberings(&self) -> u64 {
        self.renumberings
    }

    /// `island` 是这张表的岛，而且建好之后没有编辑碰过它。Java: `isCurrentIsland(island)`
    pub fn is_current_island(&self, island: &IslandRef) -> bool {
        if !island.0.is_active() {
            return false;
        }
        // 还有效的岛一定在自己的槽位里；用它的第一个位置找回槽位，确认是这张表的岛。
        self.component_at
            .get(&island.0.positions[0])
            .and_then(|member| self.islands[member.slot as usize].as_ref())
            .is_some_and(|entry| Arc::ptr_eq(&entry.island, &island.0))
    }

    /// 现在持有 `at` 的岛，不建快照；这个位置不在任何已建的岛里时为 `None`。
    /// 得到的可能是已经被编辑结束的岛。Java: `islandAt(at)`
    pub fn island_at(&self, at: Position) -> Option<IslandRef> {
        let member = self.component_at.get(&at)?;
        let entry = self.islands[member.slot as usize].as_ref()?;
        Some(IslandRef(entry.island.clone()))
    }

    /// Java: `available(at)`
    #[inline]
    fn available(&self, at: Position) -> bool {
        self.conductors.contains_key(&at) && self.chunk_active(at)
    }

    /// `at` 所在的区块没有被关掉（没有区块被关掉时不查表）。Java: `chunkActive(at)`
    #[inline]
    fn chunk_active(&self, at: Position) -> bool {
        self.inactive_chunks.is_empty() || !self.inactive_chunks.contains(&at.chunk())
    }

    /// `to` 处的导体可用，并且朝着“面 `face` 开着的那个导体”开着。Java: `linkedTo(to, face)`
    #[inline]
    fn linked_to(&self, to: Position, face: u8) -> bool {
        self.conductors
            .get(&to)
            .is_some_and(|target| target.faces & (1 << (face ^ 1)) != 0)
            && self.chunk_active(to)
    }
}

impl Drop for ConductorRegistry {
    /// Java: `close()`：之后所有岛的路由和路径都不能再用。
    fn drop(&mut self) {
        for entry in self.islands.iter().flatten() {
            entry.island.end();
        }
    }
}
