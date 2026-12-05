use super::*;

fn path(graph: &ConductorGraph, routes: &Routes, target: u32) -> Vec<u32> {
    let mut visited = Vec::new();
    routes
        .visit_path(graph, target, |v| visited.push(v))
        .unwrap();
    visited
}

/// 不做链压缩的逐顶点最短路（O(V^2) Dijkstra），当对照。
fn reference_costs(losses: &[i64], links: &[[u32; 2]], source: usize) -> Vec<Option<i64>> {
    let n = losses.len();
    let mut cost: Vec<Option<i64>> = vec![None; n];
    let mut done = vec![false; n];
    cost[source] = Some(losses[source]);
    loop {
        let mut best: Option<usize> = None;
        for v in 0..n {
            if !done[v] && cost[v].is_some() && best.is_none_or(|b| cost[v] < cost[b]) {
                best = Some(v);
            }
        }
        let Some(v) = best else { break };
        done[v] = true;
        for &[a, b] in links {
            let (a, b) = (a as usize, b as usize);
            let next = if a == v {
                b
            } else if b == v {
                a
            } else {
                continue;
            };
            let proposed = cost[v].unwrap() + losses[next];
            if cost[next].is_none_or(|c| proposed < c) {
                cost[next] = Some(proposed);
            }
        }
    }
    cost
}

// Java GameTest: Round1144GameTests.conductorIndexesKeepTheirRules
//   `new ConductorGraph(new long[]{0, 0, 0}, new int[][]{{0, 1}, {1, 2}, {1, 0}})` 抛
//   IllegalArgumentException，消息 "Self or duplicate link"；去掉重复的那条就能建。
#[test]
fn duplicate_links_are_refused() {
    let error = ConductorGraph::new(&[0, 0, 0], &[[0, 1], [1, 2], [1, 0]]).unwrap_err();
    assert_eq!(error, GraphError::SelfOrDuplicateLink);
    assert_eq!(error.to_string(), "Self or duplicate link");
    assert!(ConductorGraph::new(&[0, 0, 0], &[[0, 1], [1, 2]]).is_ok());
}

// Java: ConductorGraph 构造函数的其余检查和消息。
#[test]
fn invalid_graphs_are_refused() {
    assert_eq!(
        ConductorGraph::new(&[], &[]).unwrap_err(),
        GraphError::DimensionsOutOfRange
    );
    assert_eq!(
        ConductorGraph::new(&[0, -1], &[]).unwrap_err(),
        GraphError::NegativeLoss
    );
    assert_eq!(
        ConductorGraph::new(&[0, 0], &[[0, 2]]).unwrap_err(),
        GraphError::InvalidConductorId
    );
    assert_eq!(
        ConductorGraph::new(&[0, 0], &[[1, 1]]).unwrap_err(),
        GraphError::SelfOrDuplicateLink
    );
}

// Java GameTest: Round111279GameTests.proportionalLossIsPaidByTheSource
//   12 格锡线（每格 200 milli-EU）一条直线，源在一端、负载在另一端：路径损耗 12 × 0.2 EU。
// Java: ConductorGraph 类注释：路径代价含起点和终点（`costs[local] = losses[sourceContact]`）。
#[test]
fn a_straight_line_costs_every_conductor_on_it() {
    let losses = [200i64; 12];
    let links: Vec<[u32; 2]> = (0..11).map(|i| [i, i + 1]).collect();
    let graph = ConductorGraph::new(&losses, &links).unwrap();
    assert_eq!(graph.vertex_count(), 12);
    let routes = graph.routes_from(0).unwrap();
    assert_eq!(routes.source(), 0);
    assert_eq!(routes.loss_milli_to(&graph, 11), Ok(Some(2400)));
    assert_eq!(routes.loss_milli_to(&graph, 0), Ok(Some(200)));
    assert_eq!(routes.vertex_count_to(&graph, 11), Ok(12));
    // 从接收方走回源。
    assert_eq!(
        path(&graph, &routes, 11),
        (0..12).rev().collect::<Vec<u32>>()
    );
    // 一条直线只有两个端头是关键顶点。
    assert_eq!(graph.search_weight(5), Ok(2));
    assert_eq!(graph.component_size(5), Ok(12));
    // 源在链中间：两侧都能到，代价是中间那一段。
    let middle = graph.routes_from(5).unwrap();
    assert_eq!(middle.loss_milli_to(&graph, 3), Ok(Some(600)));
    assert_eq!(middle.loss_milli_to(&graph, 11), Ok(Some(1400)));
    assert_eq!(path(&graph, &middle, 3), [3, 4, 5]);
    assert_eq!(path(&graph, &middle, 8), [8, 7, 6, 5]);
    assert_eq!(path(&graph, &middle, 0), [0, 1, 2, 3, 4, 5]);
}

// Java GameTest: Round11531GameTests.tieBreakPrefersLessPhysicalLoss
//   源和汇之间有一条 3 格锡线（每格 0.2）和一条 3 格玻璃纤维绕路（每格 0.025），两条并排互连；
//   物理损耗小的路径承载能量。这里核对图给出的最小损耗：从锡线一端进、玻璃纤维走中间。
// 布局（Java 测试的方块）：锡 x=2..4 在 y=2，玻璃 x=2..4 在 y=3，上下相邻的互连。
//   顶点 0..2 = 锡，3..5 = 玻璃。源接触 0（锡 x=2），汇接触 2（锡 x=4）。
//   最便宜：0 → 3 → 4 → 5 → 2 = 200 + 25 × 3 + 200 = 475，比直走 600 便宜。
#[test]
fn the_cheapest_route_may_take_a_detour() {
    let losses = [200, 200, 200, 25, 25, 25];
    let links = [[0, 1], [1, 2], [3, 4], [4, 5], [0, 3], [1, 4], [2, 5]];
    let graph = ConductorGraph::new(&losses, &links).unwrap();
    let routes = graph.routes_from(0).unwrap();
    assert_eq!(routes.loss_milli_to(&graph, 2), Ok(Some(475)));
    assert_eq!(path(&graph, &routes, 2), [2, 5, 4, 3, 0]);
    assert_eq!(routes.vertex_count_to(&graph, 2), Ok(5));
}

// Java: ConductorGraph 类注释：不连通的部分各是一个分量，标签是分量里最小的顶点 ID；
//   另一个分量的接触点不可达（`reaches` 为 false，`lossMilliTo` 抛 "Unreachable contact"）。
#[test]
fn components_are_labelled_by_their_lowest_vertex() {
    let graph = ConductorGraph::new(&[1, 1, 1, 1, 1], &[[0, 1], [3, 4]]).unwrap();
    assert_eq!(graph.component_of(1), Ok(0));
    assert_eq!(graph.component_of(2), Ok(2));
    assert_eq!(graph.component_of(4), Ok(3));
    assert_eq!(graph.component_size(2), Ok(1));
    let routes = graph.routes_from(0).unwrap();
    assert_eq!(routes.reaches(&graph, 1), Ok(true));
    assert_eq!(routes.reaches(&graph, 3), Ok(false));
    assert_eq!(routes.loss_milli_to(&graph, 3), Ok(None));
    assert_eq!(
        routes.vertex_count_to(&graph, 3),
        Err(GraphError::UnreachableContact)
    );
    assert_eq!(
        routes.reaches(&graph, 9),
        Err(GraphError::InvalidConductorId)
    );
    // 孤立导体：自己到自己。
    let alone = graph.routes_from(2).unwrap();
    assert_eq!(alone.loss_milli_to(&graph, 2), Ok(Some(1)));
    assert_eq!(path(&graph, &alone, 2), [2]);
}

// Java: ConductorGraph 类注释：“each pure degree-2 cycle promotes one member to key”；
//   环上两个方向取便宜的那个。6 个顶点的环，损耗 1、10、1、1、1、1。
#[test]
fn a_pure_cycle_gets_one_key_vertex() {
    let losses = [1, 10, 1, 1, 1, 1];
    let links = [[0, 1], [1, 2], [2, 3], [3, 4], [4, 5], [5, 0]];
    let graph = ConductorGraph::new(&losses, &links).unwrap();
    assert_eq!(graph.search_weight(3), Ok(1));
    let routes = graph.routes_from(0).unwrap();
    // 0 → 5 → 4 → 3 → 2 = 5，比 0 → 1 → 2 = 12 便宜。
    assert_eq!(routes.loss_milli_to(&graph, 2), Ok(Some(5)));
    assert_eq!(path(&graph, &routes, 2), [2, 3, 4, 5, 0]);
    assert_eq!(routes.loss_milli_to(&graph, 1), Ok(Some(11)));
    // 源在链内部（不是关键顶点 0）。
    let inner = graph.routes_from(3).unwrap();
    assert_eq!(inner.loss_milli_to(&graph, 1), Ok(Some(12)));
    assert_eq!(inner.loss_milli_to(&graph, 5), Ok(Some(3)));
    assert_eq!(inner.loss_milli_to(&graph, 0), Ok(Some(4)));
}

// Java: ConductorGraph 类注释：“The costs are identical to a full per-vertex search”。
//   用固定种子生成带环、带分支、不连通的图，每个源、每个目标都和逐顶点 Dijkstra 对照，
//   并检查走出来的路径：首尾正确、相邻顶点有边、损耗之和等于报的代价、顶点数等于 vertexCountTo。
#[test]
fn chain_compression_gives_the_per_vertex_costs() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move |bound: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % bound
    };
    for _ in 0..60 {
        let n = 1 + next(40) as usize;
        let losses: Vec<i64> = (0..n).map(|_| next(5) as i64 * 25).collect();
        let mut links: Vec<[u32; 2]> = Vec::new();
        // 以长链为主，偶尔跳接，偶尔断开。
        for v in 1..n as u32 {
            match next(10) {
                0 => {}
                1 | 2 => links.push([next(v as u64) as u32, v]),
                _ => links.push([v - 1, v]),
            }
        }
        for _ in 0..next(4) {
            let (a, b) = (next(n as u64) as u32, next(n as u64) as u32);
            let exists = links
                .iter()
                .any(|&[x, y]| (x, y) == (a, b) || (x, y) == (b, a));
            if a != b && !exists {
                links.push([a, b]);
            }
        }
        let graph = ConductorGraph::new(&losses, &links).unwrap();
        let linked = |a: u32, b: u32| {
            links
                .iter()
                .any(|&[x, y]| (x, y) == (a, b) || (x, y) == (b, a))
        };
        for source in 0..n {
            let expected = reference_costs(&losses, &links, source);
            let routes = graph.routes_from(source as u32).unwrap();
            for target in 0..n as u32 {
                let got = routes.loss_milli_to(&graph, target).unwrap();
                assert_eq!(got, expected[target as usize], "{source} -> {target}");
                let Some(cost) = got else { continue };
                let walked = path(&graph, &routes, target);
                assert_eq!(walked.first(), Some(&target));
                assert_eq!(walked.last(), Some(&(source as u32)));
                assert!(walked.windows(2).all(|pair| linked(pair[0], pair[1])));
                let sum: i64 = walked.iter().map(|&v| losses[v as usize]).sum();
                assert_eq!(sum, cost);
                assert_eq!(
                    routes.vertex_count_to(&graph, target),
                    Ok(walked.len() as u32)
                );
            }
        }
    }
}

// Java: saturatedAdd 的注释：“Overflowing sums saturate; a saturated cost can never be selected
//   as reachable”，搜索里 `costs[local] == Long.MAX_VALUE` 抛 ArithmeticException。
#[test]
fn a_cost_that_does_not_fit_is_an_error() {
    let graph = ConductorGraph::new(&[i64::MAX, 1], &[[0, 1]]).unwrap();
    assert_eq!(graph.routes_from(0).unwrap_err(), GraphError::CostOverflow);
}
