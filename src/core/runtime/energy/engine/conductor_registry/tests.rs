//! `ConductorRegistry` 的测试。有 GameTest 的两条照搬断言；其余的 Java 版没有直接的测试，
//! 期望值按 `ConductorRegistry.java` 的类注释和方法注释写，每条注明是哪一句。

use super::*;
use crate::core::runtime::energy::engine::route_costs::RouteCosts;

fn p(x: i32, y: i32, z: i32) -> Position {
    Position::new(x, y, z)
}

/// 沿 X 轴的一条线：`x` 从 `from` 到 `to`（含），每格损耗 `loss`。
fn line(registry: &mut ConductorRegistry, from: i32, to: i32, z: i32, loss: i64) {
    for x in from..=to {
        registry.put(p(x, 0, z), loss).unwrap();
    }
}

// Java GameTest: Round1144GameTests.conductorIndexesKeepTheirRules
//   `new ConductorRegistry(1_000, 16)`，在 (x, 64, -1) 放 x = -2..18 共 21 个导体（损耗 100）：
//   快照里有 (17, 64, -1)；`setChunkActive(1, -1, false)` 返回 true，之后快照里没有 (17, …) 但有 (15, …)；
//   `setChunkActive(1, -1, true)` 返回 true，(17, …) 回来；`unloadChunk(-1, -1) == 2` 且 `size() == 19`。
#[test]
fn conductor_indexes_keep_their_rules() {
    let mut registry = ConductorRegistry::new(1_000, 16).unwrap();
    for x in -2..=18 {
        registry.put(p(x, 64, -1), 100).unwrap();
    }
    let inside = p(17, 64, -1);
    assert!(registry.snapshot().unwrap().contains(inside));
    assert!(registry.set_chunk_active(1, -1, false));
    {
        let snapshot = registry.snapshot().unwrap();
        assert!(!snapshot.contains(inside) && snapshot.contains(p(15, 64, -1)));
        // Java: `Snapshot.size` 是可用的导体数；被关掉的区块里有 x = 16、17、18 三个。
        assert_eq!(snapshot.size(), 18);
    }
    // Java: setChunkActive：状态没变返回 false；区块里没有导体也返回 false。
    assert!(!registry.set_chunk_active(1, -1, false));
    assert!(!registry.set_chunk_active(7, 7, false));
    assert!(registry.set_chunk_active(1, -1, true));
    assert!(registry.snapshot().unwrap().contains(inside));
    assert_eq!(registry.unload_chunk(-1, -1), 2);
    assert_eq!(registry.size(), 19);
    assert_eq!(registry.unload_chunk(-1, -1), 0);
}

// Java GameTest: Round11532GameTests.entryQueueDropsOverItsBounds（后半）
//   `new ConductorRegistry(2, 4)` 放满 a、b：`!hasRoomFor(c) && hasRoomFor(a)`。
// Java: put：到上限时再放新位置抛 "Registry capacity reached"；替换已有的不受限制。
#[test]
fn the_registry_at_its_bound() {
    let mut registry = ConductorRegistry::new(2, 4).unwrap();
    let (a, b, c) = (p(0, 0, 0), p(1, 0, 0), p(2, 0, 0));
    registry.put_with_faces(a, 0, ALL_FACES).unwrap();
    registry.put_with_faces(b, 0, ALL_FACES).unwrap();
    assert!(!registry.has_room_for(c) && registry.has_room_for(a));
    assert_eq!(registry.put(c, 0), Err(RegistryError::CapacityReached));
    assert_eq!(registry.put(a, 5), Ok(true));
    assert_eq!(registry.size(), 2);
    assert_eq!(
        RegistryError::CapacityReached.to_string(),
        "Registry capacity reached"
    );
}

// Java: 构造函数的三条检查和 put 的两条检查；“Identical updates retain valid cached work”
//   （完全相同的 put 返回 false，版本号不变）。
#[test]
fn invalid_arguments_and_identical_updates() {
    assert_eq!(
        ConductorRegistry::new(0, 4).err(),
        Some(RegistryError::InvalidBounds)
    );
    assert_eq!(
        ConductorRegistry::new(4, 0).err(),
        Some(RegistryError::InvalidBounds)
    );
    assert_eq!(
        ConductorRegistry::with_limits(4, 4, 0, 100).err(),
        Some(RegistryError::InvalidRouteBudget)
    );
    assert_eq!(
        ConductorRegistry::with_limits(4, 4, 16, 3).err(),
        Some(RegistryError::VertexRangeBelowNodes)
    );
    let mut registry = ConductorRegistry::new(8, 4).unwrap();
    assert_eq!(
        registry.put_with_faces(p(0, 0, 0), 0, 64),
        Err(RegistryError::InvalidFaceMask)
    );
    assert_eq!(
        registry.put(p(0, 0, 0), -1),
        Err(RegistryError::NegativeLoss)
    );
    assert_eq!(registry.put(p(0, 0, 0), 200), Ok(true));
    let revision = registry.revision();
    let rebuilds = {
        registry.snapshot().unwrap();
        registry.rebuild_count()
    };
    assert_eq!(registry.put(p(0, 0, 0), 200), Ok(false));
    assert_eq!(registry.revision(), revision);
    registry.snapshot().unwrap();
    assert_eq!(registry.rebuild_count(), rebuilds);
    assert!(!registry.remove(p(9, 9, 9)));
    assert!(registry.contains_registered(p(0, 0, 0)));
    assert_eq!(
        registry.permits_registered(p(0, 0, 0), 6),
        Err(RegistryError::UnknownFace)
    );
    assert_eq!(registry.permits_registered(p(1, 0, 0), 0), Ok(false));
}

// Java: 类注释 0.1.10.20：“the next snapshot() rebuilds only the components that contain a marked position,
//   and the other components keep their graphs and their cached route searches”；
//   0.1.11.0：“An edit that touches the island ends it at once”、“An island that no edit touched keeps its
//   identity, its vertex IDs and its route searches”、“a new island takes the IDs after the highest ID given
//   out so far (the new islands of one snapshot in the order of their smallest position)”。
#[test]
fn an_edit_rebuilds_only_the_touched_component() {
    let mut registry = ConductorRegistry::new(1_000, 16).unwrap();
    line(&mut registry, 0, 4, 10, 200);
    line(&mut registry, 0, 4, 0, 200);
    let (first, second) = {
        let mut snapshot = registry.snapshot().unwrap();
        // 两个新岛按最小位置排序：z = 0 的线先编号（0..4），z = 10 的线是 5..9。
        assert_eq!(snapshot.vertex(p(2, 0, 0)), Ok(2));
        assert_eq!(snapshot.vertex(p(0, 0, 10)), Ok(5));
        assert_eq!(snapshot.component_of(p(4, 0, 10)), Ok(5));
        assert_eq!(snapshot.size(), 10);
        snapshot.routes_from(p(0, 0, 10)).unwrap();
        assert_eq!(snapshot.route_computations(), 1);
        (
            snapshot.island(p(0, 0, 0)).unwrap(),
            snapshot.island(p(0, 0, 10)).unwrap(),
        )
    };
    assert_eq!(
        (
            registry.last_rebuilt_components(),
            registry.last_kept_components()
        ),
        (2, 0)
    );
    assert!(registry.is_current_island(&first) && registry.is_current_island(&second));
    assert_ne!(first, second);

    registry.put(p(5, 0, 0), 200).unwrap();
    // 编辑当场结束它碰到的岛，不等下一次快照；islandAt 仍然给出那个已经结束的岛。
    assert!(!registry.is_current_island(&first));
    assert!(registry.is_current_island(&second));
    assert_eq!(registry.island_at(p(0, 0, 0)), Some(first.clone()));

    let mut snapshot = registry.snapshot().unwrap();
    assert_eq!(snapshot.size(), 11);
    // 没被碰过的岛：同一个身份、同样的顶点 ID、缓存的搜索还在（不用重算）。
    assert_eq!(snapshot.island(p(0, 0, 10)), Some(second.clone()));
    assert_eq!(snapshot.vertex(p(0, 0, 10)), Ok(5));
    assert_eq!(snapshot.cached_sources(), 1);
    snapshot.routes_from(p(0, 0, 10)).unwrap();
    assert_eq!(snapshot.route_computations(), 0);
    // 新岛从已经发出去的最大 ID 之后取号：10..15。旧的 0..4 不再有主。
    assert_eq!(snapshot.component_of(p(0, 0, 0)), Ok(10));
    assert_eq!(snapshot.vertex(p(5, 0, 0)), Ok(15));
    assert_eq!(snapshot.position(15), Ok(p(5, 0, 0)));
    assert_eq!(snapshot.position(7), Ok(p(2, 0, 10)));
    assert_eq!(snapshot.position(2), Err(RegistryError::UnknownConductorId));
    assert_eq!(
        snapshot.position(16),
        Err(RegistryError::UnknownConductorId)
    );
    assert_ne!(snapshot.island(p(0, 0, 0)), Some(first));
    assert_eq!(snapshot.island(p(9, 9, 9)), None);
    assert_eq!(
        (
            registry.last_rebuilt_components(),
            registry.last_kept_components()
        ),
        (1, 1)
    );
    assert_eq!(registry.rebuilt_components_total(), 3);
    assert_eq!(registry.renumberings(), 0);
}

// Java: rebuildDirty 的注释“a breadth-first search over the link rule; a live component it meets is merged”：
//   补上缺口，两个分量并成一个；拆掉中间一格，又分成两个。
#[test]
fn components_merge_and_split() {
    let mut registry = ConductorRegistry::new(1_000, 16).unwrap();
    line(&mut registry, 0, 2, 0, 100);
    line(&mut registry, 4, 6, 0, 100);
    assert_eq!(
        registry.snapshot().unwrap().component_size(p(0, 0, 0)),
        Ok(3)
    );
    registry.put(p(3, 0, 0), 100).unwrap();
    {
        let snapshot = registry.snapshot().unwrap();
        assert_eq!(snapshot.component_size(p(0, 0, 0)), Ok(7));
        assert_eq!(
            snapshot.component_of(p(0, 0, 0)),
            snapshot.component_of(p(6, 0, 0))
        );
        let positions: Vec<i32> = snapshot
            .island_positions(p(6, 0, 0))
            .unwrap()
            .iter()
            .map(|at| at.x)
            .collect();
        assert_eq!(positions, [0, 1, 2, 3, 4, 5, 6]);
    }
    assert_eq!(
        (
            registry.last_rebuilt_components(),
            registry.last_kept_components()
        ),
        (1, 0)
    );
    assert!(registry.remove(p(3, 0, 0)));
    let snapshot = registry.snapshot().unwrap();
    assert_eq!(snapshot.component_size(p(0, 0, 0)), Ok(3));
    assert_ne!(
        snapshot.component_of(p(0, 0, 0)),
        snapshot.component_of(p(6, 0, 0))
    );
    assert!(!snapshot.contains(p(3, 0, 0)));
    assert_eq!(
        snapshot.vertex(p(3, 0, 0)),
        Err(RegistryError::UnregisteredPosition)
    );
}

// Java: 类注释 0.1.11.0：“When the ID range is used up, every island is built again and numbered from 0
//   (renumberings)”；number()：`nextVertex + needed > vertexLimit`。
//   范围 6：先建 3 格的岛（ID 0..2），再接一格 → 新岛要 4 个 ID，3 + 4 > 6 → 全部重建，从 0 编号。
#[test]
fn a_used_up_id_range_renumbers_every_island() {
    let mut registry = ConductorRegistry::with_limits(4, 4, 16, 6).unwrap();
    line(&mut registry, 0, 2, 0, 100);
    assert_eq!(registry.snapshot().unwrap().vertex(p(2, 0, 0)), Ok(2));
    registry.put(p(3, 0, 0), 100).unwrap();
    assert_eq!(registry.snapshot().unwrap().vertex(p(3, 0, 0)), Ok(3));
    assert_eq!(registry.renumberings(), 1);
    assert_eq!(registry.snapshot().unwrap().component_of(p(0, 0, 0)), Ok(0));
}

// Java: ConductorGraph 的路径代价含两端；Path.visit 从接收方走回源；
//   link()：`faces[from] & (1 << face)` 和 `faces[target] & (1 << (face ^ 1))` 都开着才相连；
//   “Changing only a face mask invalidates every old route lease”。
// Java GameTest: Round111279GameTests.proportionalLossIsPaidByTheSource 的每格锡线 200 milli-EU。
#[test]
fn paths_cost_every_conductor_and_follow_the_face_masks() {
    let mut registry = ConductorRegistry::new(1_000, 16).unwrap();
    line(&mut registry, 0, 3, 0, 200);
    let path = {
        let mut snapshot = registry.snapshot().unwrap();
        let path = snapshot.path(p(0, 0, 0), p(3, 0, 0)).unwrap();
        assert_eq!(path.loss_milli(), Ok(800));
        assert_eq!(path.vertex_count(), Ok(4));
        assert_eq!(path.component_size(), Ok(4));
        let mut visited = Vec::new();
        path.visit_indexed(|at, index| visited.push((at.x, index)))
            .unwrap();
        assert_eq!(visited, [(3, 3), (2, 2), (1, 1), (0, 0)]);
        // 同一次搜索、同一个接收方：键相等；另一个接收方：不等。
        let again = snapshot.path(p(0, 0, 0), p(3, 0, 0)).unwrap();
        let other = snapshot.path(p(0, 0, 0), p(2, 0, 0)).unwrap();
        assert_eq!(path.key(), again.key());
        assert_ne!(path.key(), other.key());
        assert!(snapshot.permits(p(1, 0, 0), 5).unwrap());
        path
    };
    // 把 x = 1 的东面（面 5）关掉：它和 x = 2 不再相连。
    registry
        .put_with_faces(p(1, 0, 0), 200, ALL_FACES & !(1 << 5))
        .unwrap();
    assert_eq!(path.loss_milli(), Err(RegistryError::StaleIsland));
    assert_eq!(
        path.visit(|_| panic!("a stale path was visited")),
        Err(RegistryError::StaleIsland)
    );
    assert_eq!(registry.permits_registered(p(1, 0, 0), 5), Ok(false));
    assert_eq!(registry.permits_registered(p(1, 0, 0), 4), Ok(true));
    let mut snapshot = registry.snapshot().unwrap();
    assert!(!snapshot.permits(p(1, 0, 0), 5).unwrap());
    assert_eq!(snapshot.component_size(p(0, 0, 0)), Ok(2));
    assert_eq!(
        snapshot.path(p(0, 0, 0), p(3, 0, 0)).err(),
        Some(RegistryError::Unreachable)
    );
    let index = snapshot.routes_from(p(0, 0, 0)).unwrap();
    let far = snapshot.vertex(p(3, 0, 0)).unwrap();
    let near = snapshot.vertex(p(1, 0, 0)).unwrap();
    assert_eq!(index.reaches(far), Ok(false));
    assert_eq!(index.loss_milli(near), Ok(Some(400)));
    // 公平分配看到的代价表：可达给损耗，不可达是 None。
    assert_eq!(index.loss_milli_to(near as i32), Some(400));
    assert_eq!(index.loss_milli_to(far as i32), None);
    assert_eq!(index.loss_milli_to(-1), None);
}

// Java: RouteIndex 的注释“Creating paths from it never searches again, even when the LRU evicts the source”；
//   Path / RouteIndex 检查的是自己的岛（0.1.11.0，P-3）：“an edit of another island leaves the path usable”；
//   碰到自己的岛之后抛 "Stale or foreign-thread island"。close() 之后同样。
#[test]
fn routes_stay_usable_until_their_own_island_is_edited() {
    let mut registry = ConductorRegistry::new(1_000, 16).unwrap();
    line(&mut registry, 0, 3, 0, 200);
    line(&mut registry, 0, 3, 10, 200);
    let (index, target) = {
        let mut snapshot = registry.snapshot().unwrap();
        let target = snapshot.vertex(p(3, 0, 0)).unwrap();
        (snapshot.routes_from(p(0, 0, 0)).unwrap(), target)
    };
    registry.put(p(4, 0, 10), 200).unwrap();
    registry.snapshot().unwrap();
    assert_eq!(index.loss_milli(target), Ok(Some(800)));
    assert!(registry.is_current_island(&index.island()));
    let path = index.path(target).unwrap();
    registry.remove(p(3, 0, 0));
    assert_eq!(index.reaches(target), Err(RegistryError::StaleIsland));
    assert_eq!(index.loss_milli_to(target as i32), None);
    assert_eq!(path.vertex_count(), Err(RegistryError::StaleIsland));
    assert_eq!(
        RegistryError::StaleIsland.to_string(),
        "Stale or foreign-thread island"
    );

    let kept = {
        let mut snapshot = registry.snapshot().unwrap();
        snapshot.path(p(0, 0, 10), p(4, 0, 10)).unwrap()
    };
    assert_eq!(kept.loss_milli(), Ok(1000));
    drop(registry);
    assert_eq!(kept.loss_milli(), Err(RegistryError::StaleIsland));
}

// Java: routes()：缓存按访问顺序淘汰，`routeCache.size() >= maximumCachedSources` 时先淘汰最久没用的；
//   “Cached searches are free”；dissolve() 释放被拆掉的分量的缓存项。
//   一条 5 格的直线只有两个端头是关键顶点，每次搜索的权重是 2。
#[test]
fn the_route_cache_is_a_bounded_lru() {
    let mut registry = ConductorRegistry::new(100, 2).unwrap();
    line(&mut registry, 0, 4, 0, 100);
    {
        let mut snapshot = registry.snapshot().unwrap();
        assert_eq!(snapshot.search_weight(p(2, 0, 0)), Ok(2));
        for x in 0..3 {
            snapshot.routes_from(p(x, 0, 0)).unwrap();
        }
        assert_eq!(snapshot.route_computations(), 3);
        assert_eq!(snapshot.cached_sources(), 2);
        assert_eq!(snapshot.cached_route_vertices(), 4);
        // x = 0 已经被淘汰；x = 1 还在，读它一次让它变成最近用过的。
        snapshot.routes_from(p(1, 0, 0)).unwrap();
        assert_eq!(snapshot.route_computations(), 3);
        // x = 0 要重算，并把现在最久没用的 x = 2 挤出去。
        snapshot.routes_from(p(0, 0, 0)).unwrap();
        assert_eq!(snapshot.route_computations(), 4);
        snapshot.routes_from(p(1, 0, 0)).unwrap();
        assert_eq!(snapshot.route_computations(), 4);
        snapshot.routes_from(p(2, 0, 0)).unwrap();
        assert_eq!(snapshot.route_computations(), 5);
        assert_eq!(snapshot.cached_sources(), 2);
    }
    // 拆掉这个分量：它的缓存项全部释放。
    registry.remove(p(4, 0, 0));
    let snapshot = registry.snapshot().unwrap();
    assert_eq!(snapshot.cached_sources(), 0);
    assert_eq!(snapshot.cached_route_vertices(), 0);
}

// Java: SearchBudget：构造函数 "Positive search budget required"；没 reset 就用抛
//   "Search budget must be reset before use"；“An unaffordable search leaves the allowance unchanged”；
//   “Repeating reset for the same tick cannot replenish an exhausted allowance”。
// Java: Snapshot.routesFrom(source, budget)：“Returns null if an uncached search cannot fit this tick's
//   allowance. Cached searches are free.”
#[test]
fn the_search_budget_bounds_new_searches() {
    assert_eq!(
        SearchBudget::new(0).err(),
        Some(RegistryError::InvalidSearchBudget)
    );
    let mut budget = SearchBudget::new(10).unwrap();
    assert_eq!(budget.try_consume(1), Err(RegistryError::BudgetNotReset));
    assert_eq!(
        budget.remaining_vertices(),
        Err(RegistryError::BudgetNotReset)
    );
    budget.reset(5);
    assert_eq!(budget.try_consume(7), Ok(true));
    assert_eq!(budget.try_consume(4), Ok(false));
    assert_eq!(budget.remaining_vertices(), Ok(3));
    budget.reset(5);
    assert_eq!(budget.remaining_vertices(), Ok(3));
    budget.reset(6);
    assert_eq!(budget.remaining_vertices(), Ok(10));

    let mut registry = ConductorRegistry::new(100, 8).unwrap();
    line(&mut registry, 0, 4, 0, 100);
    let mut snapshot = registry.snapshot().unwrap();
    let mut small = SearchBudget::new(3).unwrap();
    assert_eq!(
        snapshot
            .routes_from_within(p(0, 0, 0), &mut small)
            .map(|found| found.is_some()),
        Err(RegistryError::BudgetNotReset)
    );
    small.reset(1);
    // 权重 2：第一次搜索付得起，第二个源付不起（剩 1），额度不动。
    assert!(
        snapshot
            .routes_from_within(p(0, 0, 0), &mut small)
            .unwrap()
            .is_some()
    );
    assert!(
        snapshot
            .routes_from_within(p(1, 0, 0), &mut small)
            .unwrap()
            .is_none()
    );
    assert_eq!(small.remaining_vertices(), Ok(1));
    // 缓存里的搜索不花额度。
    assert!(
        snapshot
            .routes_from_within(p(0, 0, 0), &mut small)
            .unwrap()
            .is_some()
    );
    assert_eq!(small.remaining_vertices(), Ok(1));
    assert_eq!(snapshot.route_computations(), 1);
}
