//! 引擎部件拼在一起的开销：增量拓扑、缓存的路由、公平分配、cell 提交。只在测试里编译。
//!
//! **这不是电网引擎**（`IndependentSiEnergy` 还没有移植）。这里的 `Harness` 只按引擎的窗口规则
//! （每个窗口最多 32 个源、128 个接收方）把已经移植的部件串起来，用来量它们在大网络下每 tick 的开销，
//! 并证明稳态的 tick 不分配内存。真正的引擎还要读写方块实体、处理过压和端点登记，那些开销不在这里。
//!
//! - `a_steady_tick_does_not_allocate`：普通测试，用计数分配器断言热身之后一个 tick 的分配次数是 0。
//! - `large_grid_tick_cost`：`#[ignore]` 的基准，1 万根导线、32 个源、300 个接收方。跑法：
//!   `cargo test --release large_grid_tick_cost -- --ignored --nocapture`，结果记在 PORTING.md。

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

use super::conductor_registry::{ConductorRegistry, Position, RouteIndex, SearchBudget};
use super::consts::{
    CONDUCTOR_LIMIT, MAX_PLAN_RECEIVERS, MAX_PLAN_SOURCES, ROUTE_CACHE_SOURCES,
    ROUTE_CACHE_VERTICES, SEARCH_VERTICES_PER_TICK,
};
use super::domain_distributor::Domain;
use super::energy_amount::EnergyAmount;
use super::fair_share::{FairShareDistributor, Receiver, Round, Source};
use super::line_loss::LineLoss;
use super::network_cell::{CellId, NetworkCells, Write};

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

/// 只在测试二进制里：数当前线程在“计数中”时的分配次数（`alloc`、`alloc_zeroed`、`realloc`）。
struct CountingAllocator;

fn note_allocation() {
    let _ = COUNTING.try_with(|counting| {
        if counting.get() {
            let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        }
    });
}

// SAFETY: 全部转给 `System`，只多记一个线程本地的计数（常量初始化、没有析构，不会反过来分配）。
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_allocation();
        unsafe { System.realloc(pointer, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// 跑 `work`，返回它在当前线程上的分配次数。
pub(crate) fn count_allocations(work: impl FnOnce()) -> u64 {
    ALLOCATIONS.with(|count| count.set(0));
    COUNTING.with(|counting| counting.set(true));
    work();
    COUNTING.with(|counting| counting.set(false));
    ALLOCATIONS.with(|count| count.get())
}

/// 一台机器：它接触的那根导线和它的余额。
struct Endpoint {
    contact: Position,
    cell: CellId,
}

const PACKET: i64 = 32;
/// 每格导线的损耗：玻璃纤维线，0.025 EU。
// Java: core/api/energy/storage/CableTier.java 的 conductionLoss；GameTest 给玻璃纤维线登记的是 25L
//       （EnergyEngineRegressionGameTests.positionFloodCompactsIntoChunksAndForgetsRemovedWires）
const LOSS: i64 = 25;

struct Harness {
    registry: ConductorRegistry,
    cells: NetworkCells,
    sources: Vec<Endpoint>,
    receivers: Vec<Endpoint>,
    budget: SearchBudget,
    planner: FairShareDistributor,
    round: Round,
    planned_revision: u64,
    // 缓存的拓扑：只在登记表的版本号变了以后重算
    receiver_contacts: Vec<i32>,
    // 每个窗口重复使用的缓冲
    routes: Vec<RouteIndex>,
    route_sources: Vec<u32>,
    window_sources: Vec<Source>,
    window_receivers: Vec<Receiver>,
    writes: Vec<Write>,
    moved: EnergyAmount,
}

impl Harness {
    fn new(registry: ConductorRegistry) -> Self {
        Self {
            registry,
            cells: NetworkCells::new(),
            sources: Vec::new(),
            receivers: Vec::new(),
            budget: SearchBudget::new(SEARCH_VERTICES_PER_TICK).unwrap(),
            planner: FairShareDistributor::new(),
            round: Round::new(),
            planned_revision: u64::MAX,
            receiver_contacts: Vec::new(),
            routes: Vec::new(),
            route_sources: Vec::new(),
            window_sources: Vec::new(),
            window_receivers: Vec::new(),
            writes: Vec::new(),
            moved: EnergyAmount::ZERO,
        }
    }

    fn add_source(&mut self, contact: Position) {
        let cell = self.cells.create(EnergyAmount::of(PACKET).unwrap());
        self.sources.push(Endpoint { contact, cell });
    }

    fn add_receiver(&mut self, contact: Position) {
        let cell = self.cells.create(EnergyAmount::ZERO);
        self.receivers.push(Endpoint { contact, cell });
    }

    /// 拓扑变了：重新查每个接收方接触点的顶点 ID。
    fn replan(&mut self) {
        let snapshot = self.registry.snapshot().unwrap();
        self.receiver_contacts.clear();
        for receiver in &self.receivers {
            // 没接上导线的机器用 -1（代价表里查不到，等于不可达）。
            let vertex = snapshot.vertex(receiver.contact).map_or(-1, |v| v as i32);
            self.receiver_contacts.push(vertex);
        }
        self.planned_revision = snapshot.revision();
    }

    /// 一个 tick：每个窗口取路由（命中缓存）、公平分配、提交；然后每个源发 32 EU。
    fn tick(&mut self, now: i64, loss: LineLoss) {
        if self.registry.revision() != self.planned_revision {
            self.replan();
        }
        self.budget.reset(now);
        self.moved = EnergyAmount::ZERO;
        let mut first = 0;
        while first < self.receivers.len() {
            let last = (first + MAX_PLAN_RECEIVERS).min(self.receivers.len());
            self.routes.clear();
            self.route_sources.clear();
            self.window_sources.clear();
            let mut snapshot = self.registry.snapshot().unwrap();
            for (id, source) in self.sources.iter().take(MAX_PLAN_SOURCES).enumerate() {
                let stored = self.cells.observe(source.cell).unwrap();
                self.window_sources
                    .push(Source::of_class(stored, PACKET, 0).unwrap());
                let found = snapshot.routes_from_within(source.contact, &mut self.budget);
                if let Some(index) = found.unwrap() {
                    self.routes.push(index);
                    self.route_sources.push(id as u32);
                }
            }
            self.window_receivers.clear();
            for _ in first..last {
                let room = EnergyAmount::of(1_000_000).unwrap();
                let rated = Some(EnergyAmount::of(PACKET).unwrap());
                self.window_receivers
                    .push(Receiver::of_class(room, rated, 0).unwrap());
            }
            let domains = [Domain::new(&self.route_sources, &self.routes).unwrap()];
            self.planner
                .allocate(
                    &self.window_sources,
                    &domains,
                    &self.receiver_contacts[first..last],
                    &self.window_receivers,
                    &[],
                    loss,
                    now,
                    &mut self.round,
                )
                .unwrap();
            self.writes.clear();
            for (id, source) in self.sources.iter().take(MAX_PLAN_SOURCES).enumerate() {
                let quote = self.cells.quote(source.cell).unwrap();
                let next = quote.exact_amount().try_sub(self.round.debit(id)).unwrap();
                self.writes.push(Write::new(quote, next));
            }
            for (at, receiver) in self.receivers[first..last].iter().enumerate() {
                let quote = self.cells.quote(receiver.cell).unwrap();
                let credit = self.round.credit(at);
                self.moved = self.moved.try_add(credit).unwrap();
                let next = quote.exact_amount().try_add(credit).unwrap();
                self.writes.push(Write::new(quote, next));
            }
            let committed = self
                .cells
                .commit(&self.writes, self.round.dissipated(), |_| true);
            assert_eq!(committed, Ok(true));
            first = last;
        }
        for source in &self.sources {
            self.cells
                .replace(source.cell, EnergyAmount::of(PACKET).unwrap())
                .unwrap();
        }
    }
}

/// 梳子形的网络：一条沿 X 的主干，每隔 `spacing` 格向 +Z 伸出一条支线。
fn comb(backbone: i32, spacing: i32, branch: i32, sources: usize, per_branch: &[i32]) -> Harness {
    let registry = ConductorRegistry::with_limits(
        CONDUCTOR_LIMIT,
        ROUTE_CACHE_SOURCES,
        ROUTE_CACHE_VERTICES,
        i32::MAX as u32,
    )
    .unwrap();
    let mut harness = Harness::new(registry);
    for x in 0..backbone {
        harness.registry.put(Position::new(x, 0, 0), LOSS).unwrap();
    }
    let mut x = spacing / 2;
    while x < backbone {
        for z in 1..=branch {
            harness.registry.put(Position::new(x, 0, z), LOSS).unwrap();
        }
        for &z in per_branch {
            harness.add_receiver(Position::new(x, 0, z));
        }
        x += spacing;
    }
    let step = (backbone as usize / sources).max(1) as i32;
    for id in 0..sources as i32 {
        harness.add_source(Position::new(id * step, 0, 0));
    }
    harness
}

// 性能目标（AGENTS.md）：“每 tick 不分配内存”。热身一个 tick 之后（工作区长到位、路由进缓存），
// 稳态的 tick 一次分配都没有：快照不重建、路由命中缓存（只复制 Arc）、分配器复用工作区、提交不分配。
// 能量也确实在动：4 个源各 32 EU，比例线损下接收方合计拿到的略少于 128 EU。
#[test]
fn a_steady_tick_does_not_allocate() {
    let mut harness = comb(120, 20, 15, 4, &[5, 15]);
    assert_eq!(harness.registry.size(), 120 + 6 * 15);
    assert_eq!(harness.receivers.len(), 12);
    harness.tick(0, LineLoss::Proportional);
    harness.tick(1, LineLoss::Proportional);
    let mut allocations = 0;
    for now in 2..12 {
        allocations += count_allocations(|| harness.tick(now, LineLoss::Proportional));
    }
    assert_eq!(allocations, 0);
    let moved = harness.moved.to_double();
    assert!(moved > 64.0 && moved < 128.0, "{moved}");
    // 拓扑变了的那个 tick 要重建和重新搜索，会分配；之后又回到 0。
    harness
        .registry
        .put(Position::new(120, 0, 0), LOSS)
        .unwrap();
    assert!(count_allocations(|| harness.tick(12, LineLoss::Proportional)) > 0);
    // 无损模式走另一条均分路径（它的排序缓冲第一次用到时才长出来），同样热身一个 tick。
    harness.tick(13, LineLoss::Lossless);
    assert_eq!(
        count_allocations(|| harness.tick(14, LineLoss::Lossless)),
        0
    );
    assert_eq!(harness.moved, EnergyAmount::of(4 * PACKET).unwrap());
}

fn micros(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e6
}

/// 1 万根导线（主干 2000 + 100 条 80 格的支线）、32 个源、300 个接收方（3 个窗口）。
#[test]
#[ignore = "基准：cargo test --release large_grid_tick_cost -- --ignored --nocapture"]
fn large_grid_tick_cost() {
    let start = Instant::now();
    let mut harness = comb(2000, 20, 80, 32, &[20, 50, 80]);
    let build = micros(start);
    let conductors = harness.registry.size();
    assert_eq!(conductors, 10_000);
    assert_eq!(harness.receivers.len(), 300);

    let start = Instant::now();
    let weight = {
        let snapshot = harness.registry.snapshot().unwrap();
        snapshot.search_weight(Position::new(0, 0, 0)).unwrap()
    };
    let first_snapshot = micros(start);

    let start = Instant::now();
    harness.tick(0, LineLoss::Proportional);
    let first_tick = micros(start);
    harness.tick(1, LineLoss::Proportional);

    const TICKS: i64 = 2000;
    let mut allocations = 0;
    let start = Instant::now();
    for now in 2..2 + TICKS {
        allocations += count_allocations(|| harness.tick(now, LineLoss::Proportional));
    }
    let steady = micros(start) / TICKS as f64;
    let moved = harness.moved.to_double();

    // 在大岛上接一格导线：整个岛重建，32 个源重新搜索。
    harness
        .registry
        .put(Position::new(2000, 0, 0), LOSS)
        .unwrap();
    let start = Instant::now();
    harness.tick(5000, LineLoss::Proportional);
    let edit_big = micros(start);

    // 在远处另一个小岛上放一格：大岛原样保留，路由还在缓存里。
    harness
        .registry
        .put(Position::new(0, 0, -500), LOSS)
        .unwrap();
    let start = Instant::now();
    harness.tick(5001, LineLoss::Proportional);
    let edit_small = micros(start);
    let kept = harness.registry.last_kept_components();

    println!("[bench] conductors={conductors} sources=32 receivers=300 key_vertices={weight}");
    println!(
        "[bench] register 10000 conductors: {build:.0} us; first snapshot: {first_snapshot:.0} us"
    );
    println!("[bench] first tick (32 route searches): {first_tick:.0} us");
    println!(
        "[bench] steady tick: {steady:.1} us, {allocations} allocations in {TICKS} ticks, {moved:.2} EU moved per tick"
    );
    println!("[bench] tick after an edit of the 10000-conductor island: {edit_big:.0} us");
    println!(
        "[bench] tick after an edit of another island: {edit_small:.0} us (kept {kept} components)"
    );
    assert_eq!(allocations, 0);
    assert_eq!(kept, 1);
}
