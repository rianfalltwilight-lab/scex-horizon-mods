//! 当前拓扑的视图，以及绑定到岛的路由搜索和路径。
//! Java: core/runtime/energy/engine/ConductorRegistry.java 的 `Snapshot`、`RouteIndex`、`Path`、`PathKey`

use std::hash::Hasher;
use std::sync::Arc;

use super::island::Island;
use super::{ConductorRegistry, IslandRef, Member, Position, RegistryError, SearchBudget};
use crate::core::runtime::energy::engine::conductor_graph::Routes;
use crate::core::runtime::energy::engine::route_costs::RouteCosts;

/// 当前拓扑的视图。借用登记表，所以它活着的时候不可能有编辑（Java 版靠运行时检查作废旧快照）。
/// Java: `ConductorRegistry.Snapshot`
#[derive(Debug)]
pub struct Snapshot<'a> {
    registry: &'a mut ConductorRegistry,
}

impl<'a> Snapshot<'a> {
    pub(super) fn new(registry: &'a mut ConductorRegistry) -> Self {
        Self { registry }
    }

    /// Java: `revision()`
    #[inline]
    pub fn revision(&self) -> u64 {
        self.registry.revision
    }

    /// 可用的导体数（不是顶点 ID 的范围）。Java: `size()`
    #[inline]
    pub fn size(&self) -> usize {
        self.registry.total
    }

    /// Java: `contains(at)`
    #[inline]
    pub fn contains(&self, at: Position) -> bool {
        self.registry.component_at.contains_key(&at)
    }

    #[inline]
    fn member(&self, at: Position) -> Result<(Member, &Arc<Island>), RegistryError> {
        let member = self
            .registry
            .component_at
            .get(&at)
            .copied()
            .ok_or(RegistryError::UnregisteredPosition)?;
        let entry = self.registry.islands[member.slot as usize]
            .as_ref()
            .ok_or(RegistryError::UnregisteredPosition)?;
        Ok((member, &entry.island))
    }

    fn island_of_vertex(&self, vertex: u32) -> Result<&Arc<Island>, RegistryError> {
        // 0.1.11.0：ID 有空洞（重建过的岛的 ID 不会再发出去）
        let index = self
            .registry
            .offsets
            .partition_point(|&offset| offset <= vertex);
        let island = index
            .checked_sub(1)
            .map(|index| &self.registry.ordered[index])
            .ok_or(RegistryError::UnknownConductorId)?;
        if (vertex - island.offset()) as usize >= island.positions.len() {
            return Err(RegistryError::UnknownConductorId);
        }
        Ok(island)
    }

    /// `at` 的顶点 ID。Java: `vertex(at)`
    #[inline]
    pub fn vertex(&self, at: Position) -> Result<u32, RegistryError> {
        let (member, island) = self.member(at)?;
        Ok(island.offset() + member.local)
    }

    /// 导线到机器的接触还要导线朝那一面开着。Java: `permits(at, face)`
    #[inline]
    pub fn permits(&self, at: Position, face: u8) -> Result<bool, RegistryError> {
        if face >= 6 {
            return Err(RegistryError::UnknownFace);
        }
        Ok(self.open_faces(at)? & (1 << face) != 0)
    }

    /// Java: `openFaces(at)`
    #[inline]
    pub fn open_faces(&self, at: Position) -> Result<u8, RegistryError> {
        let (member, island) = self.member(at)?;
        Ok(island.faces[member.local as usize])
    }

    /// 缓存里有多少个源的搜索。Java: `cachedSources()`
    #[inline]
    pub fn cached_sources(&self) -> usize {
        self.registry.routes.len()
    }

    /// Java: `cachedRouteVertices()`
    #[inline]
    pub fn cached_route_vertices(&self) -> i64 {
        self.registry.cached_route_vertices
    }

    /// 这个快照发布以来新算了多少次搜索。Java: `routeComputations()`
    #[inline]
    pub fn route_computations(&self) -> u64 {
        self.registry.route_computations
    }

    /// Java: `position(vertex)`
    pub fn position(&self, vertex: u32) -> Result<Position, RegistryError> {
        let island = self.island_of_vertex(vertex)?;
        Ok(island.positions[(vertex - island.offset()) as usize])
    }

    /// 从 `source` 到 `receiver` 的路径。Java: `path(source, receiver)`
    pub fn path(&mut self, source: Position, receiver: Position) -> Result<Path, RegistryError> {
        let target = self.vertex(receiver)?;
        self.routes_from(source)?.path(target)
    }

    /// 分量的标签：它最小的顶点 ID。岛有效期间不变；重新编号之前不会被后来的岛再用。
    /// Java: `componentOf(at)`
    #[inline]
    pub fn component_of(&self, at: Position) -> Result<u32, RegistryError> {
        Ok(self.member(at)?.1.offset())
    }

    /// `at` 处导体所在的岛；这个位置没有导体时为 `None`。之后用
    /// [`ConductorRegistry::is_current_island`] 检查它是否还有效。Java: `island(at)`
    #[inline]
    pub fn island(&self, at: Position) -> Option<IslandRef> {
        self.member(at)
            .ok()
            .map(|(_, island)| IslandRef(island.clone()))
    }

    /// `at` 所在的岛的全部导体，升序。Java: `islandPositions(at)`
    #[inline]
    pub fn island_positions(&self, at: Position) -> Result<&[Position], RegistryError> {
        Ok(&self.member(at)?.1.positions)
    }

    /// Java: `componentSize(at)`
    #[inline]
    pub fn component_size(&self, at: Position) -> Result<usize, RegistryError> {
        Ok(self.member(at)?.1.positions.len())
    }

    /// 从这个位置搜索的工作量 / 保留的路由大小（只算关键顶点）。Java: `searchWeight(at)`
    pub fn search_weight(&self, at: Position) -> Result<u32, RegistryError> {
        let (member, island) = self.member(at)?;
        Ok(island.graph.search_weight(member.local)?)
    }

    /// 从 `source` 出发的搜索，不受额度限制（用缓存的，或者现在算）。Java: `routesFrom(source)`
    pub fn routes_from(&mut self, source: Position) -> Result<RouteIndex, RegistryError> {
        let (member, island) = self.member(source)?;
        let island = island.clone();
        let routes = self
            .registry
            .routes(member.slot, member.local, None)?
            .ok_or(RegistryError::StaleIsland)?;
        Ok(RouteIndex { island, routes })
    }

    /// 没缓存的搜索放不进这个 tick 的额度时返回 `None`。缓存的搜索不花额度（分量没变时跨快照也是）。
    /// 额度要盖得住最大的单个分量才能保证最终有进展；搜索不能中断。
    /// Java: `routesFrom(source, budget)`
    pub fn routes_from_within(
        &mut self,
        source: Position,
        budget: &mut SearchBudget,
    ) -> Result<Option<RouteIndex>, RegistryError> {
        budget.remaining_vertices()?;
        let (member, island) = self.member(source)?;
        let island = island.clone();
        let routes = self
            .registry
            .routes(member.slot, member.local, Some(budget))?;
        Ok(routes.map(|routes| RouteIndex { island, routes }))
    }
}

/// 一次算好的搜索，绑定到它的岛。从它取路径不会再搜索，即使 LRU 已经把这个源淘汰了。
/// 接收方参数是快照的顶点 ID；别的分量里的接收方不可达。
/// Java: `ConductorRegistry.RouteIndex`
#[derive(Clone, Debug)]
pub struct RouteIndex {
    island: Arc<Island>,
    routes: Arc<Routes>,
}

impl RouteIndex {
    /// 这次搜索所在的岛。
    #[inline]
    pub fn island(&self) -> IslandRef {
        IslandRef(self.island.clone())
    }

    /// `receiver` 在这个岛里的序号；不在这个岛里时为 `None`。岛有效期间可用。Java: `local(receiver)`
    #[inline]
    fn local(&self, receiver: u32) -> Result<Option<u32>, RegistryError> {
        if !self.island.is_active() {
            return Err(RegistryError::StaleIsland);
        }
        Ok(receiver
            .checked_sub(self.island.offset())
            .filter(|&local| (local as usize) < self.island.positions.len()))
    }

    /// Java: `reaches(receiver)`
    pub fn reaches(&self, receiver: u32) -> Result<bool, RegistryError> {
        match self.local(receiver)? {
            Some(local) => Ok(self.routes.reaches(&self.island.graph, local)?),
            None => Ok(false),
        }
    }

    /// 到 `receiver` 的路径损耗；不可达时为 `None`（Java 的 `lossMilliTo` 抛 "Unreachable contact"）。
    pub fn loss_milli(&self, receiver: u32) -> Result<Option<i64>, RegistryError> {
        match self.local(receiver)? {
            Some(local) => Ok(self.routes.loss_milli_to(&self.island.graph, local)?),
            None => Ok(None),
        }
    }

    /// Java: `path(int receiver)`
    pub fn path(&self, receiver: u32) -> Result<Path, RegistryError> {
        let local = self.local(receiver)?.ok_or(RegistryError::Unreachable)?;
        if !self.routes.reaches(&self.island.graph, local)? {
            return Err(RegistryError::Unreachable);
        }
        Ok(Path {
            island: self.island.clone(),
            routes: self.routes.clone(),
            local,
            receiver,
        })
    }
}

/// 公平分配直接拿它当代价表。岛已经失效时所有接触点都按不可达处理（Java 抛异常）：
/// 过期的路由上不会有能量流动。
impl RouteCosts for RouteIndex {
    #[inline]
    fn loss_milli_to(&self, receiver_contact: i32) -> Option<i64> {
        let receiver = u32::try_from(receiver_contact).ok()?;
        self.loss_milli(receiver).ok().flatten()
    }
}

/// 选定的一条路由，不可变。每次访问都检查岛是否还有效（0.1.11.0，P-3：检查的是路径所在的岛，
/// 不是快照；别的岛被编辑不影响它）。Java: `ConductorRegistry.Path`
#[derive(Clone, Debug)]
pub struct Path {
    island: Arc<Island>,
    routes: Arc<Routes>,
    local: u32,
    receiver: u32,
}

impl Path {
    #[inline]
    fn active(&self) -> Result<(), RegistryError> {
        if self.island.is_active() {
            Ok(())
        } else {
            Err(RegistryError::StaleIsland)
        }
    }

    /// Java: `lossMilli()`
    pub fn loss_milli(&self) -> Result<i64, RegistryError> {
        self.active()?;
        self.routes
            .loss_milli_to(&self.island.graph, self.local)?
            .ok_or(RegistryError::Unreachable)
    }

    /// `visit` 回调的次数，在放行效果遍历之前就能知道。Java: `vertexCount()`
    pub fn vertex_count(&self) -> Result<u32, RegistryError> {
        self.active()?;
        Ok(self
            .routes
            .vertex_count_to(&self.island.graph, self.local)?)
    }

    /// 从接收方走回源，两端都访问。Java: `visit(visitor)`
    pub fn visit(&self, mut visitor: impl FnMut(Position)) -> Result<(), RegistryError> {
        self.visit_indexed(|position, _| visitor(position))
    }

    /// 和 `visit` 一样，另外给出每个导体在它的分量里的序号（`0..component_size()`），
    /// 调用方可以用数组按导体存数据。Java: `visitIndexed(visitor)`（0.1.10.44）
    pub fn visit_indexed(
        &self,
        mut visitor: impl FnMut(Position, u32),
    ) -> Result<(), RegistryError> {
        self.active()?;
        let positions = &self.island.positions;
        self.routes
            .visit_path(&self.island.graph, self.local, |id| {
                visitor(positions[id as usize], id)
            })?;
        Ok(())
    }

    /// 这条路径的身份（哪一次搜索、哪个接收方顶点）。同一次搜索、同一个接收方的两个 `Path` 键相等，
    /// 岛有效期间调用方可以按路径存数据。Java: `key()`（0.1.10.7）
    #[inline]
    pub fn key(&self) -> PathKey {
        PathKey {
            routes: self.routes.clone(),
            receiver: self.receiver,
        }
    }

    /// 这条路径所在的岛。Java: `component()`
    pub fn island(&self) -> Result<IslandRef, RegistryError> {
        self.active()?;
        Ok(IslandRef(self.island.clone()))
    }

    /// Java: `componentSize()`
    pub fn component_size(&self) -> Result<usize, RegistryError> {
        self.active()?;
        Ok(self.island.positions.len())
    }

    /// 按序号访问这条路径所在分量的每个导体。Java: `visitComponent(visitor)`（0.1.11.283）
    pub fn visit_component(
        &self,
        mut visitor: impl FnMut(Position, u32),
    ) -> Result<(), RegistryError> {
        self.active()?;
        for (index, &position) in self.island.positions.iter().enumerate() {
            visitor(position, index as u32);
        }
        Ok(())
    }
}

/// 一条路径的搜索（按对象身份）和接收方顶点。键自己持有搜索结果，所以它的地址在键活着的时候
/// 不会被别的搜索占用。Java: `PathKey(ConductorGraph.Routes routes, int receiver)`
#[derive(Clone, Debug)]
pub struct PathKey {
    routes: Arc<Routes>,
    receiver: u32,
}

impl PartialEq for PathKey {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.routes, &other.routes) && self.receiver == other.receiver
    }
}

impl Eq for PathKey {}

impl std::hash::Hash for PathKey {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_usize(Arc::as_ptr(&self.routes) as usize);
        state.write_u32(self.receiver);
    }
}
