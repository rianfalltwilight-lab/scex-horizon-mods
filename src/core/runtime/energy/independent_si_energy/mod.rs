//! 电网引擎本体：每个维度一张电网，每个 tick 把 EU 从源经导线送到汇。
//! Java: core/runtime/energy/IndependentSiEnergy.java（5333 行）。**这里只移植了主干**，见下面的清单。
//!
//! # 结构
//!
//! - [`WorldGrid`]（这个文件）：一个维度的全部电网状态。观察到的条目先进 `entries`（晚一帧发布），
//!   `apply` 把发布的改动写进路由用的索引（导线登记表 `conductors`、端点表 `machines`）。
//! - `settle.rs`：一次结算。端口快照 → 窗口（最多 32 个源 × 128 个汇）→ 路由表 → 公平分配 → 提交。
//! - `frame.rs`：[`IndependentSiEnergy`]，每 tick 的编排（tick 开始补结算、tick 结束发布并结算）
//!   和拓扑观察者那一半。
//! - `special.rs`：特殊导线（检测、分流、断路器、保险丝）的发布队列和每 tick 的驱动；它们的状态对象
//!   和变压器的状态在 `core/platform/energy/independent/`。变压器在引擎里只是一个带路由签名的端点
//!   （[`PortSpec::routing`]、[`Element::routing`]）。
//! - `effects.rs` + `settle/effects.rs`：过压效果（熔线、绝缘、电击、爆炸）。引擎只改自己的索引，
//!   世界那一半排成 [`Effect`] 交给适配层。
//!
//! # 余额放在哪（PORTING.md “储能状态放在哪” 的结论）
//!
//! Java 的引擎直接拿着方块实体对象，读写它的 `CustomEUEnergyStorage`（归电网管的储能把余额镜像在
//! `NetworkCell` 里）。Horizon 的方块实体是数据，引擎在 `level_tick_post` 里既不能便宜地读它
//! （`BlockEntityRef::data` 克隆整份数据），也不能安静地写它（`merge_data` 每次都通知客户端）。所以：
//!
//! - **方块实体的存档数据是唯一持久的真相**（Java 键名），只由方块实体自己的 tick 写。
//! - **引擎记一本账**：每个端点一个 [`NetworkCells`] 里的 cell，放它上次对账时的余额加上之后结算的
//!   进出。结算只改 cell，不碰方块实体。
//! - **方块实体的 tick 是对账点**：先 [`WorldGrid::take_delta`] 拿到上次对账以来电网给它的进出，记进
//!   自己的储能；干完自己的活之后 [`WorldGrid::publish`] 报上现在的余额和端口参数。
//! - 引擎之外的写入（对外能量端口、`/data`、终端）只改存档数据，走 Horizon 自己的事务日志；机器下一个
//!   tick 读到（`adopt_saved`）再报给引擎。引擎的账不在任何事务里被外部改动，所以没有回滚问题。
//!
//! 代价：存档数据比 Java 晚一个 tick 看到结算结果；区块停止 tick / 卸载 / 服务器停止时，最后一次结算的
//! 进出要由适配层用 [`WorldGrid::drain_deltas`] 取出来写回方块实体，否则会丢。Horizon 没有方块实体的
//! 存档钩子（`saveAdditional`），这是登记在 PORTING.md 的 API 缺口。
//!
//! # 没移植的部分（都在 PORTING.md “引擎本体” 一节）
//!
//! 外来 FE 方块、
//! 发电机按需取燃料（`DemandEnergySource`）、FE 账本的输入 / 输出额度、计量采样和告警、路由计划的
//! 跨 tick 续算与缓存（这里每个 tick 重新建窗口，路由搜索靠登记表的 LRU 缓存）、稳态重放、
//! 区块可用性的 40 tick 回滞、多方块源的多个发射位置、双接触发电机的分开入口。

use crate::core::api::energy::EnergyPacketPolicy;
use crate::core::platform::energy::independent::Report;
use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::conductor_registry::{
    ConductorRegistry, Position, RegistryError, SearchBudget,
};
use crate::core::runtime::energy::engine::consts::{
    CONDUCTOR_LIMIT, ENDPOINT_LIMIT, ROUTE_CACHE_SOURCES, ROUTE_CACHE_VERTICES,
    SEARCH_VERTICES_PER_TICK,
};
use crate::core::runtime::energy::engine::deferred_entries::{Change, DeferredEntries};
use crate::core::runtime::energy::engine::hash::{FastMap, FastSet};
use crate::core::runtime::energy::engine::network_cell::{CellId, NetworkCells};
use crate::core::runtime::energy::topology::Chunk;
use crate::core::runtime::energy::topology::linked_map::LinkedMap;

pub mod consts;
mod effects;
mod frame;
mod settle;
mod special;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_effects;
#[cfg(test)]
mod tests_independent;
mod window;

pub use effects::{ConductorLimits, Effect, EffectCounters, Insulation};
pub use frame::{GridWorld, IndependentSiEnergy, Metrics};
pub use settle::Totals;

/// 拓扑观察到的一个条目。Java: `IndependentSiEnergy.Element`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Element {
    /// 方块种类的编号（适配层给；Java 是方块的注册 ID）。
    pub block: u32,
    /// 导线每格的损耗（毫 EU，>= 0）；端点是 [`consts::ENDPOINT_LOSS`]。
    pub conductor_loss: i64,
    /// 方块实体的身份：同一个位置换了一个方块实体就是另一个条目。
    pub tile: u64,
    /// 电气上开着的面。Java: `conductorFaces(tile)`
    pub faces: u8,
    /// 既是导线又是端点。Java: `tile instanceof IEnergyConductiveEndpoint`
    pub conductive_endpoint: bool,
    /// 变压器的路由签名；别的条目是 0。Java: `Element.routing`
    pub routing: i32,
    /// 特殊导线（检测、分流、断路器、保险丝）。它现在不导通时 `conductor_loss` 是
    /// [`consts::SPECIAL_OPEN_LOSS`]。Java: `tile instanceof IndependentSpecialCableBlockEntity`
    pub special: bool,
}

impl Element {
    /// 这个条目是导线。
    #[inline]
    pub const fn is_conductor(&self) -> bool {
        self.conductor_loss >= 0
    }
}

/// 一个端点在一次对账时报上来的端口参数。Java: `ports()` 每次结算从方块实体读出来的那些量
/// （Java 是引擎去读，这里是端点在自己的 tick 里报）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortSpec {
    /// 容量（EU）。Java: `ownedCapacity(tile)`
    pub capacity: i64,
    /// 每 tick 的额定输入；<= 0 表示没有额定限制。Java: `quote.maxReceive()`
    pub max_receive: i64,
    /// 能输入 / 输出的面，已经算上机器自己关掉的面、输出开关和远程开关。
    /// Java: `ports()` 里 `inputs` / `outputs` 在 `&= electricalFaces` 之前的值
    pub inputs: u8,
    pub outputs: u8,
    /// 发包策略。Java: `packetPolicy(tile, type, quote)`
    pub policy: EnergyPacketPolicy,
    /// 储能方块。Java: `isStorage(port)`
    pub storage: bool,
    /// 可调度的（烧燃料的）发电机。Java: `IGridDispatch.dispatchClass() == DISPATCHABLE`
    pub dispatchable: bool,
    /// 负荷优先级：0 重要、1 普通、2 可延后。Java: `ILoadPriority.loadPriority().ordinal()`
    pub tier: u8,
    /// 变压器现在的路由签名；别的端点是 0。和已发布条目的 [`Element::routing`] 不一样时这个端点
    /// 不参加结算：新的模式要和别的拓扑改动一样晚一帧发布之后才生效。
    /// Java: `ports()` 里 `transformer.routingSignature()` 和 `grid.transformerRouting.get(at)` 的比较
    pub routing: i32,
    /// 受电端一个包的上限（EU）：包大于它、路径上又没有更弱的导线时，这个端点爆炸。<= 0 表示没有
    /// 上限（不会被炸）。Java: `receiverLimit(sink)`：等级的额定电压（`tierReceiverLimit`）、登记的
    /// 储能包（`storagePacket`）、变压器的 `limits().inputLimit()`、标准加工机的 `quote.maxReceive()`
    pub packet_limit: i64,
    /// 这个源发的包不引起任何过压效果（创造发电机）。
    /// Java: `IOverloadFreeEnergySource.ignoresOverload()`
    pub overload_free: bool,
}

/// 上次对账以来电网给一个端点的进出。两项不会同时非零。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Delta {
    pub credit: EnergyAmount,
    pub debit: EnergyAmount,
}

impl Delta {
    /// 没有任何进出。
    #[inline]
    pub fn is_zero(&self) -> bool {
        self.credit.is_zero() && self.debit.is_zero()
    }
}

/// 一个端点在引擎这边的状态：它的 cell、上次对账时的余额、上次报的端口参数。
#[derive(Clone, Copy, Debug)]
pub(super) struct PortState {
    pub(super) cell: CellId,
    pub(super) synced: EnergyAmount,
    pub(super) spec: PortSpec,
}

/// 引擎报出来的错误：部件的错误原样带着，适配层按 Java 的 `fail(level, grid, error)` 处理（重建这个维度）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridError(pub String);

impl std::fmt::Display for GridError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GridError {}

impl GridError {
    pub(super) fn of(error: impl std::fmt::Display) -> Self {
        Self(error.to_string())
    }
}

/// 一个维度的全部电网状态。一张电网可以有很多互不相连的回路。Java: `IndependentSiEnergy.WorldGrid`
#[derive(Debug)]
pub struct WorldGrid {
    /// 观察到的条目，晚一帧发布。
    pub(super) entries: DeferredEntries<Position, Element>,
    pub(super) conductors: ConductorRegistry,
    pub(super) cells: NetworkCells,
    /// 每个世界 tick 的路由搜索额度。Java: `nativeSearch`
    pub(super) search: SearchBudget,
    /// 已发布的端点，按发布顺序。Java: `machines`
    pub(super) machines: LinkedMap<Position, Element>,
    /// 特殊导线观察到的导通状态，晚一帧发布。Java: `specialObserved` / `specialPublished` / `specialPending`
    special: special::SpecialQueue,
    /// 已发布的特殊导线（导通的和断开的），按发布顺序。Java: `specialCables`
    pub(super) special_cables: LinkedMap<Position, Element>,
    /// 保护线动作的记录，等适配层取走。
    pub(super) reports: Vec<(Position, Report)>,
    /// 因为保护线断开而整个没提交的窗口数。Java: `protectionHolds`
    pub(super) protection_holds: u64,
    /// 端点报上来的状态（Java 里是活着的方块实体对象）。
    pub(super) ports: FastMap<Position, PortState>,
    /// 每个区块里已发布的导线数。Java: `conductorChunks`
    pub(super) conductor_chunks: FastMap<Chunk, u32>,
    /// 有过任何条目的区块。Java: `knownChunks`
    pub(super) known_chunks: FastSet<Chunk>,
    /// 下一个窗口的第一个源。Java: `nativeCursor`
    pub(super) native_cursor: usize,
    /// 每个窗口的第一个源 → 下一个窗口的第一个汇。Java: `receiverCursors`
    pub(super) receiver_cursors: FastMap<Position, u32>,
    /// 上一次 tick 结束时被暂停的端点；下一次 tick 开始时补结算。Java: `catchUpEndpoints`
    pub(super) catch_up_endpoints: FastSet<Position>,
    pub(super) catch_up: bool,
    pub(super) catch_up_frame: i64,
    /// 每个汇在 `sample_tick` 这个 tick 里已经收到的量。Java: `receivedThisTick`
    pub(super) received_this_tick: FastMap<Position, EnergyAmount>,
    pub(super) sample_tick: i64,
    pub(super) endpoint_limit_drops: u64,
    pub(super) conductor_limit_drops: u64,
    /// 端点 / 导线集合每变一次加一。Java: `endpointEdits`
    pub(super) endpoint_edits: u64,
    pub(super) closed: bool,
    /// 过压效果的状态。
    effects: effects::EffectState,
    work: settle::Workspace,
}

impl WorldGrid {
    /// Java: `new WorldGrid()`：`DeferredEntries(104_096, 65_536)`、
    /// `ConductorRegistry(CONDUCTOR_LIMIT, 4096, 3_200_000)`、`SearchBudget(200_000)`
    pub fn new() -> Result<Self, GridError> {
        Ok(Self {
            entries: DeferredEntries::new(consts::ENTRIES_PUBLISHED, consts::ENTRIES_PENDING)
                .map_err(GridError::of)?,
            conductors: ConductorRegistry::with_limits(
                CONDUCTOR_LIMIT,
                ROUTE_CACHE_SOURCES,
                ROUTE_CACHE_VERTICES,
                i32::MAX as u32,
            )
            .map_err(GridError::of)?,
            cells: NetworkCells::new(),
            search: SearchBudget::new(SEARCH_VERTICES_PER_TICK).map_err(GridError::of)?,
            machines: LinkedMap::new(),
            special: special::SpecialQueue::default(),
            special_cables: LinkedMap::new(),
            reports: Vec::new(),
            protection_holds: 0,
            ports: FastMap::default(),
            conductor_chunks: FastMap::default(),
            known_chunks: FastSet::default(),
            native_cursor: 0,
            receiver_cursors: FastMap::default(),
            catch_up_endpoints: FastSet::default(),
            catch_up: false,
            catch_up_frame: i64::MIN,
            received_this_tick: FastMap::default(),
            sample_tick: i64::MIN,
            endpoint_limit_drops: 0,
            conductor_limit_drops: 0,
            endpoint_edits: 0,
            closed: false,
            effects: effects::EffectState::new(),
            work: settle::Workspace::default(),
        })
    }

    /// 已发布的端点数。
    pub fn endpoints(&self) -> usize {
        self.machines.len()
    }

    /// 已发布的导线数。
    pub fn conductors(&self) -> usize {
        self.conductors.size()
    }

    /// `at` 已发布的路由签名；这个位置没有已发布的端点时是 `None`。变压器现在的签名和它不一样时
    /// 要让拓扑重新观察。Java: `grid.transformerRouting.get(at)`
    pub fn published_routing(&self, at: Position) -> Option<i32> {
        self.machines.get(&at).map(|element| element.routing)
    }

    /// 导线登记表（只读的成员查询）。
    pub fn conductor_index(&self) -> &ConductorRegistry {
        &self.conductors
    }

    /// 因为上限被留在外面的端点和导线数。Java: `endpointLimitDrops`、`conductorLimitDrops`
    pub fn limit_drops(&self) -> (u64, u64) {
        (self.endpoint_limit_drops, self.conductor_limit_drops)
    }

    pub(super) fn mark_chunk(&mut self, at: Position) {
        self.known_chunks.insert(at.chunk());
    }

    /// 上次对账以来电网给 `at` 的进出。端点在自己的 tick 开始时调用，把结果记进自己的储能，
    /// 然后 [`Self::publish`]。还没报过状态的位置没有进出。
    pub fn take_delta(&self, at: Position) -> Delta {
        let Some(state) = self.ports.get(&at) else {
            return Delta::default();
        };
        delta(state.synced, self.cells.observe(state.cell))
    }

    /// 端点报上现在的余额和端口参数（对账）。在它自己的 tick 里、记完 [`Self::take_delta`] 之后调用。
    /// 第一次报的时候给它开一个 cell。
    pub fn publish(&mut self, at: Position, spec: PortSpec, balance: EnergyAmount) {
        match self.ports.get_mut(&at) {
            Some(state) => {
                if self.cells.observe(state.cell) != Some(balance) {
                    // cell 还活着（退役只在 `forget_port` 里，同时删掉这一项），替换不会失败。
                    let _ = self.cells.replace(state.cell, balance);
                }
                state.synced = balance;
                state.spec = spec;
            }
            None => {
                let cell = self.cells.create(balance);
                self.ports.insert(
                    at,
                    PortState {
                        cell,
                        synced: balance,
                        spec,
                    },
                );
            }
        }
    }

    /// 端点不在了（方块被拆、区块卸载）：返回还没对账的进出，并丢掉它的状态。
    pub fn forget_port(&mut self, at: Position) -> Delta {
        let Some(state) = self.ports.remove(&at) else {
            return Delta::default();
        };
        let pending = delta(state.synced, self.cells.observe(state.cell));
        self.cells.retire(state.cell);
        pending
    }

    /// 把还没对账的进出交给 `sink` 并当作已经对账（`chunk` 给了就只取这个区块里的端点）。
    /// 区块停止 tick、服务器停止之前由适配层调用，把结果写回方块实体的存档数据。
    pub fn drain_deltas(&mut self, chunk: Option<Chunk>, mut sink: impl FnMut(Position, Delta)) {
        for (at, state) in self.ports.iter_mut() {
            if chunk.is_some_and(|chunk| at.chunk() != chunk) {
                continue;
            }
            let now = self.cells.observe(state.cell);
            let pending = delta(state.synced, now);
            if !pending.is_zero() {
                state.synced = now.unwrap_or(state.synced);
                sink(*at, pending);
            }
        }
    }

    /// 把发布的改动写进路由用的索引。只有这里往路由里加导线和端点。Java: `WorldGrid.apply(changes)`
    pub(super) fn apply(&mut self, changes: &[Change<Position, Element>]) -> Result<(), GridError> {
        if !changes.is_empty() {
            self.endpoint_edits += 1;
            // 被改动碰到的岛结束了：它们的最低上限下次结算前清掉。
            self.effects.facts_stale = true;
        }
        for change in changes {
            let at = change.key;
            let chunk = at.chunk();
            // 快路径：损耗、方块实体、种类都没变的导线只更新面。
            if let (Some(before), Some(next)) = (&change.before, &change.after)
                && before.is_conductor()
                && before.conductor_loss == next.conductor_loss
                && before.tile == next.tile
                && before.block == next.block
                && before.routing == next.routing
            {
                self.put_conductor(at, next)?;
                if next.conductive_endpoint {
                    self.machines.insert(at, *next);
                }
                continue;
            }
            if change.before.is_some_and(|before| before.is_conductor()) {
                self.conductors.remove(at);
                self.effects.kinds.remove(&at);
                if let Some(count) = self.conductor_chunks.get_mut(&chunk) {
                    *count -= 1;
                    if *count == 0 {
                        self.conductor_chunks.remove(&chunk);
                    }
                }
            }
            self.machines.remove(&at);
            self.receiver_cursors.remove(&at);
            self.special_cables.remove(&at);
            let Some(after) = change.after else {
                continue;
            };
            // 特殊导线不管通不通都记着（tick 开始 / 结束时要驱动它）；导通时它另外是一根导线，
            // 断开时既不是导线也不是端点。
            if after.special {
                self.special_cables.insert(at, after);
            }
            if after.is_conductor() {
                // 0.1.11.32（线缆审计 E-1）：到上限时新导线保持断开。
                if !self.conductors.has_room_for(at) {
                    self.conductor_limit_drops += 1;
                    continue;
                }
                self.put_conductor(at, &after)?;
                *self.conductor_chunks.entry(chunk).or_insert(0) += 1;
                if after.conductive_endpoint {
                    self.machines.insert(at, after);
                }
            } else if !after.special {
                if self.machines.len() >= ENDPOINT_LIMIT {
                    self.endpoint_limit_drops += 1;
                    continue;
                }
                // 变压器的路由签名随条目一起记着。Java: `transformerRouting.put(at, after.routing)`
                self.machines.insert(at, after);
            }
        }
        Ok(())
    }

    fn put_conductor(&mut self, at: Position, element: &Element) -> Result<(), GridError> {
        // Java: `conductorTypes.put(at, after.type)`
        self.effects.kinds.insert(at, element.block);
        self.conductors
            .put_with_faces(at, element.conductor_loss, element.faces)
            .map(|_| ())
            .map_err(|error: RegistryError| GridError::of(error))
    }

    /// 撤掉一个区块里所有观察到的和已发布的条目，并从路由里拿掉。Java: `chunkRemoved` 里的
    /// `grid.apply(grid.forget(…))`
    pub(super) fn forget_chunk(&mut self, chunk: Chunk) -> Result<(), GridError> {
        let mut changes = std::mem::take(&mut self.work.changes);
        changes.clear();
        self.special
            .forget_if(|at| at.chunk() == chunk, &mut changes);
        let forgotten = self
            .entries
            .forget_if(|at| at.chunk() == chunk, &mut changes)
            .map_err(GridError::of)
            .and_then(|()| self.apply(&changes));
        self.work.changes = changes;
        self.catch_up_endpoints.retain(|at| at.chunk() != chunk);
        self.catch_up = !self.catch_up_endpoints.is_empty();
        forgotten
    }

    /// Java: `WorldGrid.close()`
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.entries.close();
        self.special.clear();
        self.special_cables.clear();
        self.machines.clear();
        self.conductor_chunks.clear();
        self.receiver_cursors.clear();
        self.catch_up_endpoints.clear();
        self.catch_up = false;
        self.effects.clear();
    }
}

fn delta(synced: EnergyAmount, now: Option<EnergyAmount>) -> Delta {
    match now {
        Some(now) if now > synced => Delta {
            credit: now.try_sub(synced).unwrap_or(EnergyAmount::ZERO),
            debit: EnergyAmount::ZERO,
        },
        Some(now) => Delta {
            credit: EnergyAmount::ZERO,
            debit: synced.try_sub(now).unwrap_or(EnergyAmount::ZERO),
        },
        None => Delta::default(),
    }
}
