//! 引擎：每个服务器一个，管着拓扑队列和每个维度的电网，按 tick 编排发布和结算。
//! Java: IndependentSiEnergy.java 的实例部分：`PlatformTopology.Observer` 的实现（`blockChanged`、
//!       `position`、`chunkRemoved`、`interested`、`levelRemoved`、`cleared`）、`beforeLevel`、
//!       `afterLevel`、`tick`、`affectedEndpoints`、`settleScoped`、`fail`
//!
//! 一个 tick 的顺序（适配层照这个顺序调用）：
//! 1. [`IndependentSiEnergy::before_level`]（`level_tick_pre`）：补结算上一个 tick 结束时被暂停的端点。
//! 2. 方块实体 tick：端点对账（`take_delta` → 记进自己的储能 → `publish`）。
//! 3. [`IndependentSiEnergy::after_level`]（`level_tick_post`，监听优先级最低）：排一遍拓扑队列，发布
//!    这一帧的改动；没有改动就结算整张电网，有改动就暂停改动附近的端点、结算其余的。
//! 4. [`IndependentSiEnergy::server_tick`]（`server_tick` 的 Post）：再排一遍队列，帧号加一。

use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::engine::energy_mode::EnergyMode;
use crate::core::runtime::energy::engine::hash::{FastMap, FastSet};
use crate::core::runtime::energy::topology::consts::{
    ENGINE_MAXIMUM_NODES, ENGINE_MAXIMUM_QUEUED, ENGINE_MAXIMUM_SOURCES, ENGINE_WORK_PER_TICK,
};
use crate::core::runtime::energy::topology::{
    Chunk, ChunkToken, PlatformTopology, Sampled, TopologyError, TopologyHost,
};

use crate::core::platform::energy::independent::IndependentSpecialCable;

use super::consts::SPECIAL_OPEN_LOSS;
use super::settle::{Pass, Totals};
use super::{ConductorLimits, Delta, Element, GridError, PortSpec, WorldGrid};

/// 引擎要从世界读的东西。所有方法都在服务器线程上调用；实现不能加载区块。
pub trait GridWorld<L: Copy> {
    /// 区块现在可用就给它这次加载的身份。Java: `level.getChunkSource().getChunkNow(x, z)`
    fn chunk(&mut self, level: L, chunk: Chunk) -> Option<ChunkToken>;

    /// 区块里所有方块实体的位置。Java: `chunk.getBlockEntitiesPos()`
    fn block_entity_positions(&mut self, level: L, chunk: Chunk, out: &mut Vec<Position>);

    /// 这个位置现在是电网的什么节点；不是节点给 `None`。受控方块没有该有的方块实体时报错
    /// （拓扑会隔离这个区块）。Java: `position()` 里读方块状态和方块实体、建 `Element` 的部分
    fn node(&mut self, level: L, at: Position) -> Result<Option<Element>, TopologyError>;

    /// 这个位置的方块归引擎管（只看方块种类，不读方块实体）。方块更新和邻居更新的入口只问这个，
    /// 所以只读得到方块状态的适配层（Horizon 的 `block_changed` / `neighbor_notify`）也能答。
    /// Java: `IndependentSiEnergy.controls(state)` = `EnergyNodeRegistry.admits(state)`
    fn controls(&mut self, level: L, at: Position) -> bool {
        self.node(level, at).ok().flatten().is_some()
    }

    /// 这个区块现在 tick 方块。Java: `level.shouldTickBlocksAt(chunk)`
    fn ticks_blocks(&mut self, level: L, chunk: Chunk) -> bool;

    /// 世界时间。Java: `level.getGameTime()`
    fn game_time(&mut self, level: L) -> i64;

    /// `at` 的特殊导线的状态对象；那里没有（方块实体不在了）给 `None`。没有特殊导线的世界不用实现。
    /// Java: `chunk.getBlockEntity(at)` 得到的 `IndependentSpecialCableBlockEntity`
    fn special(&mut self, _level: L, _at: Position) -> Option<&mut IndependentSpecialCable> {
        None
    }

    /// 有没有邻居给 `at` 红石信号。Java: `level.hasNeighborSignal(at)`
    fn neighbor_signal(&mut self, _level: L, _at: Position) -> bool {
        false
    }

    /// `at` 旁边六格里普通线缆（不算特殊导线）最低的包上限；一根都没有给 `i64::MAX`。
    /// Java: `IndependentSpecialCableBlockEntity.refreshLineVoltage()` 里的循环
    fn line_limit(&mut self, _level: L, _at: Position) -> i64 {
        i64::MAX
    }

    /// 登记号是 `block` 的那种导线的过压上限。没有过压效果的世界不用实现。
    /// Java: `tierFuseLimit(type)` / `EnergyNodeRegistry.fuseLimit(type)` 和 `IEnergyConductor` 的读数
    fn conductor_limits(&mut self, _level: L, _block: u32) -> ConductorLimits {
        ConductorLimits::NONE
    }

    /// 盒子里活着的、不是旁观者的活物；每个给一个句柄（同一个实体每次给同一个），追加到 `out`。
    /// 引擎在 [`Effect::Shock`](super::Effect) 里把句柄还回来。
    /// Java: `level.getEntitiesOfClass(LivingEntity.class, box, e -> e.isAlive() && !e.isSpectator())`
    fn living_in(&mut self, _level: L, _min: [f64; 3], _max: [f64; 3], _out: &mut Vec<u64>) {}
}

/// 引擎的计数。Java: `IndependentSiEnergy.Metrics`（只有已经移植的那些）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    pub ticks: i64,
    pub commits: u64,
    pub rejected: u64,
    pub debited: EnergyAmount,
    pub credited: EnergyAmount,
    pub dissipated: EnergyAmount,
    pub worlds: usize,
    pub endpoints: usize,
    pub closed: bool,
}

/// 一个服务器的电网引擎。Java: `IndependentSiEnergy`
#[derive(Debug)]
pub struct IndependentSiEnergy<L> {
    topology: PlatformTopology<L>,
    pub(super) worlds: FastMap<L, WorldGrid>,
    /// 驱动特殊导线时用的位置缓冲，跨 tick 重复使用。
    pub(super) scratch: Vec<Position>,
    /// 发布帧的计数：第 `ticks` 个 tick 里观察到的拓扑改动在第 `ticks + 1` 帧发布。
    ticks: i64,
    mode: EnergyMode,
    totals: Totals,
    closed: bool,
}

/// 拓扑回调时用的视图：世界的读数转给 [`GridWorld`]，观察者那一半改 `worlds`。
struct Bridge<'a, L, W: ?Sized> {
    world: &'a mut W,
    worlds: &'a mut FastMap<L, WorldGrid>,
    ticks: i64,
}

impl<L: Copy + Eq + std::hash::Hash, W: GridWorld<L> + ?Sized> TopologyHost<L>
    for Bridge<'_, L, W>
{
    fn chunk(&mut self, level: L, chunk: Chunk) -> Option<ChunkToken> {
        self.world.chunk(level, chunk)
    }

    fn block_entity_positions(&mut self, level: L, chunk: Chunk, out: &mut Vec<Position>) {
        self.world.block_entity_positions(level, chunk, out);
    }

    fn sample(&mut self, level: L, at: Position) -> Sampled {
        // 读不出来的节点在这里当成“不是导线”；紧接着的 `position` 会再读一次并把错误报出去。
        let node = self.world.node(level, at).ok().flatten();
        Sampled {
            loss: node
                .filter(Element::is_conductor)
                .map(|element| element.conductor_loss),
            has_block_entity: node.is_some(),
        }
    }

    /// Java: `position(level, chunk, at)`
    fn position(&mut self, level: L, at: Position) -> Result<(), TopologyError> {
        let mut element = self.world.node(level, at)?;
        // 特殊导线现在不导通时记成“断开”。读一个拓扑条目是只读的：看得见的状态在 tick 开始时更新。
        // Java: `if (!cable.conductsNow()) loss = -2L;`
        if let Some(node) = element.as_mut().filter(|node| node.special) {
            let signal = self.world.neighbor_signal(level, at);
            let Some(cable) = self.world.special(level, at) else {
                return Err(TopologyError::new(format!(
                    "Special conductor lacks independent entity at {at:?}"
                )));
            };
            if !cable.conducts_now(signal) {
                node.conductor_loss = SPECIAL_OPEN_LOSS;
            }
        }
        // 电网在维度里第一个受控方块出现时才建。
        if element.is_some() && !self.worlds.contains_key(&level) {
            let grid = WorldGrid::new().map_err(|error| TopologyError::new(error.0))?;
            self.worlds.insert(level, grid);
        }
        let Some(grid) = self.worlds.get_mut(&level) else {
            return Ok(());
        };
        // 这个 tick 的 END 已经做过决定之后才来的观察，归到下一个发布帧。
        let frame = (self.ticks + 1).max(grid.entries.metrics().advanced_frame + 1);
        grid.mark_chunk(at);
        // 特殊导线走它自己的队列；这个位置以前是特殊导线、现在不是了，也要在那个队列里撤掉。
        let special = element.filter(|node| node.special);
        if special.is_some() || grid.special.observed.contains_key(&at) {
            grid.special
                .observe(frame, at, special)
                .map_err(|error| TopologyError::new(error.0))?;
            if special.is_some() {
                return Ok(());
            }
        }
        grid.entries
            .observe(frame, at, element)
            .map_err(|error| TopologyError::new(error.to_string()))
    }

    /// Java: `conductorFaces(level, chunk, at)`
    fn conductor_faces(&mut self, level: L, at: Position) -> Result<u8, TopologyError> {
        let node = self.world.node(level, at)?;
        Ok(node.map_or(ALL_FACES, |element| element.faces))
    }

    /// Java: `blockChanged`（给外来 FE 方块排探测的那一半没搬）
    fn block_changed(&mut self, level: L, at: Position) -> Result<(), TopologyError> {
        // Java: `boolean recognized = controls(after)`：只看方块种类。
        if !self.worlds.contains_key(&level) && self.world.controls(level, at) {
            let grid = WorldGrid::new().map_err(|error| TopologyError::new(error.0))?;
            self.worlds.insert(level, grid);
        }
        Ok(())
    }

    /// Java: `chunkRemoved(level, chunkX, chunkZ)`
    fn chunk_removed(&mut self, level: L, chunk: Chunk) -> Result<(), TopologyError> {
        let Some(grid) = self.worlds.get_mut(&level) else {
            return Ok(());
        };
        if !grid.known_chunks.remove(&chunk) {
            return Ok(());
        }
        // 这个区块里的端点状态一起丢掉（Java 里方块实体对象随区块走）。还没对账的进出要在这之前
        // 由适配层用 `drain_deltas` 取走。
        let cells = &mut grid.cells;
        grid.ports.retain(|at, state| {
            let gone = at.chunk() == chunk;
            if gone {
                cells.retire(state.cell);
            }
            !gone
        });
        grid.forget_chunk(chunk)
            .map_err(|error| TopologyError::new(error.0))
    }

    fn level_removed(&mut self, level: L) {
        if let Some(mut grid) = self.worlds.remove(&level) {
            grid.close();
        }
    }

    fn cleared(&mut self) {
        for grid in self.worlds.values_mut() {
            grid.close();
        }
        self.worlds.clear();
    }

    /// 0.1.11.23：方块是引擎管的，或者它周围 3 × 3 个区块里有电网的东西，邻居事件才和电网有关。
    /// Java: `interested(level, at)`（Java 查的是有导线或端点的区块；这里查“有过电网条目的区块”，
    /// 范围只大不小）
    fn interested(&mut self, level: L, at: Position) -> bool {
        let Some(grid) = self.worlds.get(&level) else {
            return true;
        };
        // Java: `if (controls(level.getBlockState(at))) return true;`
        if self.world.controls(level, at) {
            return true;
        }
        let (x, z) = at.chunk();
        (-1..=1).any(|dx| (-1..=1).any(|dz| grid.known_chunks.contains(&(x + dx, z + dz))))
    }
}

impl<L: Copy + Eq + std::hash::Hash> IndependentSiEnergy<L> {
    /// Java: 构造函数 `new PlatformTopology(server, EnergyNodeRegistry.conductors(), 100_000, 32, 65_536, 4096, this)`
    pub fn new(mode: EnergyMode) -> Result<Self, TopologyError> {
        Ok(Self {
            topology: PlatformTopology::new(
                ENGINE_MAXIMUM_NODES,
                ENGINE_MAXIMUM_SOURCES,
                ENGINE_MAXIMUM_QUEUED,
                ENGINE_WORK_PER_TICK,
                true,
            )?,
            worlds: FastMap::default(),
            scratch: Vec::new(),
            ticks: 0,
            mode,
            totals: Totals::default(),
            closed: false,
        })
    }

    /// 配置重新加载之后换开关。Java: `IndependentEnergyMode` 的缓存失效
    pub fn set_mode(&mut self, mode: EnergyMode) {
        self.mode = mode;
    }

    pub fn ticks(&self) -> i64 {
        self.ticks
    }

    pub fn topology(&self) -> &PlatformTopology<L> {
        &self.topology
    }

    pub fn grid(&self, level: L) -> Option<&WorldGrid> {
        self.worlds.get(&level)
    }

    pub fn grid_mut(&mut self, level: L) -> Option<&mut WorldGrid> {
        self.worlds.get_mut(&level)
    }

    /// Java: `metrics()`
    pub fn metrics(&self) -> Metrics {
        Metrics {
            ticks: self.ticks,
            commits: self.totals.commits,
            rejected: self.totals.rejected,
            debited: self.totals.debit,
            credited: self.totals.credit,
            dissipated: self.totals.loss,
            worlds: self.worlds.len(),
            endpoints: self.worlds.values().map(WorldGrid::endpoints).sum(),
            closed: self.closed,
        }
    }

    /// 借出拓扑和回调用的视图。
    fn parts<'a, W: GridWorld<L> + ?Sized>(
        &'a mut self,
        world: &'a mut W,
    ) -> (&'a mut PlatformTopology<L>, Bridge<'a, L, W>) {
        let bridge = Bridge {
            world,
            worlds: &mut self.worlds,
            ticks: self.ticks,
        };
        (&mut self.topology, bridge)
    }

    /// 一次方块状态写入（Horizon 的 `block_changed`）。Java: `PlatformTopology.physicalBlockChanged`
    pub fn block_changed<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
        at: Position,
    ) {
        let now = self.ticks;
        let (topology, mut bridge) = self.parts(world);
        topology.physical_block_changed(&mut bridge, level, at, now);
    }

    /// 邻居更新（Horizon 的 `neighbor_notify`）。Java: `PlatformTopology.onNeighbours`
    pub fn neighbours<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
        at: Position,
        skipped_side: Option<u8>,
    ) {
        let (topology, mut bridge) = self.parts(world);
        topology.on_neighbours(&mut bridge, level, at, skipped_side);
    }

    /// 端点的面、角色或者身份变了（余额变化不用调）。Java: `IndependentSiEnergy.changed(tile)`
    pub fn changed<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W, level: L, at: Position) {
        let (topology, mut bridge) = self.parts(world);
        topology.changed(&mut bridge, level, at);
    }

    /// Java: `PlatformTopology.onChunkLoad`
    pub fn chunk_load<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W, level: L, chunk: Chunk) {
        let (topology, mut bridge) = self.parts(world);
        topology.on_chunk_load(&mut bridge, level, chunk);
    }

    /// Java: `PlatformTopology.onChunkUnload`
    pub fn chunk_unload<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
        chunk: Chunk,
    ) {
        let (topology, mut bridge) = self.parts(world);
        topology.on_chunk_unload(&mut bridge, level, chunk);
    }

    /// Java: `PlatformTopology.onTicketLevel`
    pub fn ticket_level<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
        chunk: Chunk,
        old_level: Option<u8>,
        new_level: Option<u8>,
    ) {
        let (topology, mut bridge) = self.parts(world);
        topology.on_ticket_level(&mut bridge, level, chunk, old_level, new_level);
    }

    /// Java: `PlatformTopology.onLevelUnload`
    pub fn level_unload<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W, level: L) {
        let (topology, mut bridge) = self.parts(world);
        topology.on_level_unload(&mut bridge, level);
    }

    /// 服务器停止。Java: `PlatformTopology.close()` + 引擎的 `closed`
    pub fn close<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W) {
        self.closed = true;
        let (topology, mut bridge) = self.parts(world);
        topology.close(&mut bridge);
    }

    /// 上次对账以来电网给 `at` 的进出。见 [`WorldGrid::take_delta`]。
    pub fn take_delta(&self, level: L, at: Position) -> Delta {
        self.worlds
            .get(&level)
            .map_or_else(Delta::default, |grid| grid.take_delta(at))
    }

    /// 端点报上余额和端口参数。见 [`WorldGrid::publish`]。维度还没有电网时现在建。
    pub fn publish(&mut self, level: L, at: Position, spec: PortSpec, balance: EnergyAmount) {
        if self.closed {
            return;
        }
        let grid = match self.worlds.entry(level) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let Ok(grid) = WorldGrid::new() else {
                    return;
                };
                entry.insert(grid)
            }
        };
        grid.publish(at, spec, balance);
    }

    /// 端点不在了。见 [`WorldGrid::forget_port`]。
    pub fn forget_port(&mut self, level: L, at: Position) -> Delta {
        self.worlds
            .get_mut(&level)
            .map_or_else(Delta::default, |grid| grid.forget_port(at))
    }

    /// 把一个维度（`chunk` 给了就只是这个区块）里还没对账的进出交给 `sink` 并当作已经对账。
    /// 见 [`WorldGrid::drain_deltas`]。
    pub fn drain_deltas(
        &mut self,
        level: L,
        chunk: Option<Chunk>,
        sink: impl FnMut(Position, Delta),
    ) {
        if let Some(grid) = self.worlds.get_mut(&level) {
            grid.drain_deltas(chunk, sink);
        }
    }

    /// 这个区块里有过电网的条目（导线或端点）。区块事件用它先筛一遍，没有电网的区块不做任何事。
    pub fn touches_chunk(&self, level: L, chunk: Chunk) -> bool {
        self.worlds
            .get(&level)
            .is_some_and(|grid| grid.known_chunks.contains(&chunk))
    }

    /// 引擎已经关了（服务器停止）。
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// 一次结算失败：只重建这个维度的拓扑，别的维度照常。Java: `fail(level, grid, error)`
    fn fail<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W, level: L, error: GridError) {
        if let Some(grid) = self.worlds.get_mut(&level) {
            grid.catch_up = false;
        }
        let now = self.ticks;
        let (topology, mut bridge) = self.parts(world);
        topology.rebuild(&mut bridge, level, &error.0, now);
    }

    /// 结算一个维度的电网（整张，或者一个范围）。
    fn settle<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
        frame: i64,
        included: Option<&FastSet<Position>>,
        excluded: Option<&FastSet<Position>>,
    ) -> Result<(), GridError> {
        // Java: `accessible`：拓扑不在工作状态（重建中、挂着重建、排着维度卸载）时不结算。
        if !self.topology.operational(level) {
            return Ok(());
        }
        let Some(grid) = self.worlds.get_mut(&level) else {
            return Ok(());
        };
        let pass = Pass {
            frame,
            now: self.ticks,
            rotation: world.game_time(level),
            mode: self.mode,
            included,
            excluded,
        };
        let mut access = Access {
            world,
            topology: &self.topology,
            level,
        };
        grid.settle(pass, &mut access, &mut self.totals)
    }

    /// 维度 tick 开始（方块实体 tick 之前）：只结算上一个 tick 结束时被暂停的端点，把它们错过的那次
    /// 输送补上；在那之前先按红石输入刷新特殊导线。Java: `beforeLevel(LevelTickEvent.Pre)`
    /// （刷新变压器模式的那个循环不在这里：变压器在自己的方块实体 tick 里看红石输入、报端口参数，
    /// 见 `platform/energy/independent/tiles.rs`）
    pub fn before_level<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W, level: L) {
        if self.closed || !self.worlds.contains_key(&level) {
            return;
        }
        self.refresh_special_inputs(world, level);
        let now = self.ticks;
        let Some(grid) = self.worlds.get_mut(&level) else {
            return;
        };
        if !grid.catch_up {
            return;
        }
        grid.catch_up = false;
        // 0.1.11.0（C-1）：补结算算在暂停它们的那个 tick 上（用那个 tick 的每 tick 额度）。
        let frame = if grid.catch_up_frame == now - 1 && grid.sample_tick <= grid.catch_up_frame {
            grid.catch_up_frame
        } else {
            now
        };
        let mut included = std::mem::take(&mut grid.catch_up_endpoints);
        let settled = self.settle(world, level, frame, Some(&included), None);
        included.clear();
        if let Some(grid) = self.worlds.get_mut(&level) {
            grid.catch_up_endpoints = included;
        }
        if let Err(error) = settled {
            self.fail(world, level, error);
        }
    }

    /// 维度 tick 结束（方块实体 tick 之后）。Java: `PlatformTopology.onLevelTick` + `afterLevel(LevelTickEvent.Post)`
    pub fn after_level<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W, level: L) {
        if self.closed {
            return;
        }
        let now = self.ticks;
        {
            let (topology, mut bridge) = self.parts(world);
            topology.drain(&mut bridge, now, Some(level));
        }
        if !self.worlds.contains_key(&level) || !self.topology.operational(level) {
            return;
        }
        self.sample_detectors(world, level);
        match self.publish_and_settle(world, level) {
            // 0.1.10.22（G5）：这个 tick 结算之后评估保护线。
            Ok(()) => self.evaluate_protection(world, level),
            Err(error) => self.fail(world, level, error),
        }
    }

    /// 服务器 tick 结束（所有维度都 tick 完之后）：排一遍所有维度的拓扑队列，帧号加一。
    /// Java: `PlatformTopology.onTick(ServerTickEvent.Post)` + `tick(ServerTickEvent.Post)`
    pub fn server_tick<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W) {
        if self.closed {
            return;
        }
        let now = self.ticks;
        let (topology, mut bridge) = self.parts(world);
        topology.drain(&mut bridge, now, None);
        self.ticks += 1;
    }
}

// 结算时引擎看到的世界（`Access`）和“改动影响到哪些端点”（`affected_endpoints`）在 `frame/scope.rs`，
// tick 结束时“发布改动再结算”（`publish_and_settle`）在 `frame/publish.rs`，让每个文件不超过 600 行。
mod publish;
mod scope;

use scope::Access;
pub(super) use scope::affected_endpoints;
