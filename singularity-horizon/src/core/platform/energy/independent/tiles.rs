//! 活着的独立变压器和特殊导线（Java 的方块实体对象），以及它们的方块实体 tick 做的事。
//! Java: IndependentTransformerFactory.java / IndependentCableFactory.java 的 `create`（按方块建对象）、
//!       IndependentSiEnergy.java `beforeLevel` 里刷新变压器模式的循环、`interact`
//!
//! 状态放在哪（和别的端点一样，PORTING.md “余额放在哪”）：方块实体的存档数据是持久的真相；这里的
//! 对象是它在内存里的那一份，引擎在结算时直接读写（特殊导线的继电器、检测线的电流记录）。方块实体
//! 的 tick（[`EnergyGlue::transformer_tick`]、[`EnergyGlue::cable_tick`]）把两边对齐：别的代码改了
//! 存档数据（`/data`、右键换模式）就读进来；对象变了就告诉 Part 要写哪些键。没变的 tick 不写。
//!
//! 对象在第一次用到时从存档数据建出来：方块实体自己 tick 时，或者拓扑观察这个位置时（区块刚加载、
//! 方块刚放下，这时它可能还没 tick 过；Java 是 `chunk.getBlockEntity(at, IMMEDIATE)`）。方块没了以后
//! 的下一次观察把它丢掉；区块卸载、维度关闭、服务器停止时成批丢掉。

use std::collections::hash_map::Entry;

use mod_api::{Compound, LevelRef};

use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::hash::FastMap;
use crate::core::runtime::energy::independent_si_energy::PortSpec;
use crate::core::runtime::energy::topology::Chunk;

use super::consts::INITIAL_MODE;
use super::{CableKind, IndependentSpecialCable, IndependentTransformer};
use crate::core::platform::energy::glue::EnergyGlue;
use crate::core::platform::energy::levels::LevelId;
use crate::core::platform::energy::world::WorldReads;

/// 一个活着的对象和它属于哪个方块实体（`None`：还没有从世界里看到过它的身份）。
#[derive(Clone, Debug)]
struct Live<T> {
    tile: Option<u64>,
    state: T,
}

/// 同一个位置换了一个方块实体：旧对象不能接着用。
fn stale<T>(live: &Live<T>, tile: Option<u64>) -> bool {
    matches!((live.tile, tile), (Some(known), Some(seen)) if known != seen)
}

/// Java 的方块实体对象们。
#[derive(Debug, Default)]
pub struct IndependentTiles {
    transformers: FastMap<(LevelId, Position), Live<IndependentTransformer>>,
    cables: FastMap<(LevelId, Position), Live<IndependentSpecialCable>>,
}

impl IndependentTiles {
    pub fn new() -> Self {
        Self::default()
    }

    /// （变压器数，特殊导线数）。
    pub fn counts(&self) -> (usize, usize) {
        (self.transformers.len(), self.cables.len())
    }

    /// 已经建出来的特殊导线。引擎每个 tick 都问，所以这里只查表。
    pub fn cable(&mut self, level: LevelId, at: Position) -> Option<&mut IndependentSpecialCable> {
        self.cables
            .get_mut(&(level, at))
            .map(|live| &mut live.state)
    }

    /// 已经建出来的变压器。
    pub fn transformer(
        &mut self,
        level: LevelId,
        at: Position,
    ) -> Option<&mut IndependentTransformer> {
        let live = self.transformers.get_mut(&(level, at));
        live.map(|live| &mut live.state)
    }

    /// `at` 的特殊导线；没有就从存档数据建一个（`saved` 给不出来，即方块实体不在，就没有）。
    /// `tile` 是它的方块实体的身份（知道的话）。Java: `IndependentCableFactory.create` + `loadAdditional` + `setLevel`
    pub fn cable_or_load(
        &mut self,
        key: (LevelId, Position),
        tile: Option<u64>,
        kind: CableKind,
        now: i64,
        saved: impl FnOnce() -> Option<Compound>,
    ) -> Option<&mut IndependentSpecialCable> {
        if self
            .cables
            .get(&key)
            .is_some_and(|live| stale(live, tile) || live.state.kind() != kind)
        {
            self.cables.remove(&key);
        }
        if let Entry::Vacant(slot) = self.cables.entry(key) {
            let mut state = IndependentSpecialCable::new(kind);
            state.load(&saved()?, None);
            state.set_level(now);
            slot.insert(Live { tile, state });
        }
        let live = self.cables.get_mut(&key)?;
        live.tile = live.tile.or(tile);
        Some(&mut live.state)
    }

    /// `at` 的变压器；没有就从存档数据建一个。Java: `IndependentTransformerFactory.create`（模式 1）+ `loadAdditional`
    pub fn transformer_or_load(
        &mut self,
        key: (LevelId, Position),
        tile: Option<u64>,
        low_packet: i64,
        saved: impl FnOnce() -> Option<Compound>,
    ) -> Option<&mut IndependentTransformer> {
        let replaced = |live: &Live<IndependentTransformer>| {
            stale(live, tile) || live.state.low_packet() != low_packet
        };
        if self.transformers.get(&key).is_some_and(replaced) {
            self.transformers.remove(&key);
        }
        if let Entry::Vacant(slot) = self.transformers.entry(key) {
            let mut state = IndependentTransformer::new(low_packet, INITIAL_MODE).ok()?;
            state.load(&saved()?);
            slot.insert(Live { tile, state });
        }
        let live = self.transformers.get_mut(&key)?;
        live.tile = live.tile.or(tile);
        Some(&mut live.state)
    }

    /// 这个位置不再是变压器或特殊导线。
    pub fn forget(&mut self, level: LevelId, at: Position) {
        self.transformers.remove(&(level, at));
        self.cables.remove(&(level, at));
    }

    /// 区块卸载了（`chunk` 是 `None`：整个维度关了）。
    pub fn forget_chunk(&mut self, level: LevelId, chunk: Option<Chunk>) {
        let gone = |key: &(LevelId, Position)| {
            key.0 == level && chunk.is_none_or(|chunk| key.1.chunk() == chunk)
        };
        self.transformers.retain(|key, _| !gone(key));
        self.cables.retain(|key, _| !gone(key));
    }

    pub fn clear(&mut self) {
        self.transformers.clear();
        self.cables.clear();
    }
}

/// 变压器的方块实体 tick 从世界读到的东西。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransformerInput {
    /// 低压侧的包大小（EU），来自这种方块的登记。
    pub low_packet: i64,
    /// 方块朝向的面序号；读不出来给 `None`，这个 tick 它就不参加结算。
    pub facing: Option<u8>,
    /// 有没有邻居给它红石信号。
    pub signal: bool,
}

/// 变压器的一个方块实体 tick 之后，Part 要做的事。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransformerTick {
    /// 现在的状态；`write` 为真时 Part 用 [`IndependentTransformer::write`] 把它写进存档数据。
    pub state: IndependentTransformer,
    pub write: bool,
    /// 升降压方向变了：方块状态的 `active` 属性要改成这个值，并且同步方块实体。
    /// Java: `refreshMode()` 里的 `sendBlockUpdated` + `applyActiveProperty()`
    pub active: Option<bool>,
}

/// 特殊导线的一个方块实体 tick 之后，Part 要做的事。
#[derive(Clone, Debug, PartialEq)]
pub struct CableTick {
    /// 要写进存档数据的状态（[`IndependentSpecialCable::write`]）；没变是 `None`。
    pub state: Option<IndependentSpecialCable>,
    /// 写的时候用的轮询相位。
    pub poll_age: i32,
    /// 开关状态变了：方块状态的 `active` 属性要改成这个值。Java: `syncBlockState()`
    pub active: Option<bool>,
    /// 检测线的输出变了：通知邻居。Java: `level.updateNeighborsAt(worldPosition, block)`
    pub notify_neighbors: bool,
}

impl EnergyGlue {
    /// 变压器的方块实体 tick。`saved` 是方块实体现在的存档数据。
    ///
    /// 顺序：存档数据被别的代码改过就读进来 → 把电网上次对账以来的进出记进缓冲 → 看红石输入
    /// （Java 在 `beforeLevel` 里做，早半个 tick；发布的帧相同）→ 报端口参数 → 路由签名和已发布的
    /// 不一样就让拓扑重新观察。
    pub fn transformer_tick(
        &mut self,
        reads: &mut dyn WorldReads,
        handle: LevelRef,
        pos: [i32; 3],
        input: TransformerInput,
        saved: &Compound,
    ) -> Option<TransformerTick> {
        let TransformerInput {
            low_packet,
            facing,
            signal,
        } = input;
        let level = self.level_of(reads, handle)?;
        let at = Position::new(pos[0], pos[1], pos[2]);
        let load = || Some(saved.clone());
        let state = self
            .tiles
            .transformer_or_load((level, at), None, low_packet, load)?;
        if state.differs_from(saved) {
            state.load(saved);
        }
        let engine = self.engine.as_mut()?;
        let delta = engine.take_delta(level, at);
        let shortfall = state.apply_delta(delta.credit, delta.debit);
        if !shortfall.is_zero() {
            self.lost.add_debit(shortfall);
        }
        let balance = state.materialize();
        let changed = state.refresh_mode(signal);
        let routing = state.routing_signature(signal);
        let spec = facing.and_then(|facing| state.port_spec(facing, signal));
        if let Some(held) = balance {
            // 现在没有端口（模式不合法、读不到朝向）：留着它的账，但哪一面都不开。
            let closed = |spec: PortSpec| PortSpec {
                inputs: 0,
                outputs: 0,
                ..spec
            };
            let spec = spec.or_else(|| state.port_spec(0, signal).map(closed));
            if let Some(spec) = spec {
                engine.publish(level, at, spec, held);
            }
        }
        let outcome = TransformerTick {
            state: *state,
            write: state.differs_from(saved),
            active: changed.then(|| state.step_up_now(signal)),
        };
        let published = engine
            .grid(level)
            .and_then(|grid| grid.published_routing(at));
        // Java: `if (changed || !routingSignature.equals(grid.transformerRouting.get(at))) topology.changed(level, at)`
        if changed || published != Some(routing) {
            self.changed(reads, handle, pos);
        }
        Some(outcome)
    }

    /// 特殊导线的方块实体 tick。`now` 是世界时间，`saved` 是方块实体现在的存档数据。
    ///
    /// 引擎在 tick 开始和结束时改这个对象（红石输入、检测线轮询、继电器）；这里只负责存：对象变了
    /// 就把它交给 Part 去写。对象没变而存档数据和它不一样，说明别的代码改了存档数据，读进来。
    /// 轮询相位只在写别的键时顺带更新（Java 在存档那一刻算它；Horizon 没有存档钩子，每个 tick 都写
    /// 会让区块一直是脏的），所以读档后检测线的轮询时刻可能和 Java 差最多 31 tick。
    pub fn cable_tick(
        &mut self,
        reads: &mut dyn WorldReads,
        handle: LevelRef,
        pos: [i32; 3],
        kind: CableKind,
        now: i64,
        saved: &Compound,
    ) -> Option<CableTick> {
        let level = self.level_of(reads, handle)?;
        let at = Position::new(pos[0], pos[1], pos[2]);
        let load = || Some(saved.clone());
        let state = self
            .tiles
            .cable_or_load((level, at), None, kind, now, load)?;
        if !state.dirty() && state.differs_from(saved) {
            state.load(saved, Some(now));
        }
        let stale = state.take_state_stale();
        let write = state.dirty() || state.differs_from(saved);
        state.mark_saved();
        Some(CableTick {
            state: write.then(|| state.clone()),
            poll_age: state.poll_age(now),
            active: stale.then(|| state.active()),
            notify_neighbors: stale && state.detector(),
        })
    }

    /// 潜行空手右键变压器：换到下一个模式，让拓扑重新观察。返回新的模式（这个位置没有活着的
    /// 变压器是 `None`）。调用方放开锁之后把 `mode` 写进方块实体的存档数据并提示玩家。
    /// Java: `IndependentSiEnergy.interact`（`setSavedMode(next); topology.changed(level, at)`）
    pub fn cycle_transformer(
        &mut self,
        reads: &mut dyn WorldReads,
        handle: LevelRef,
        pos: [i32; 3],
    ) -> Option<i32> {
        let level = self.level_of(reads, handle)?;
        let at = Position::new(pos[0], pos[1], pos[2]);
        let next = self.tiles.transformer(level, at)?.cycle_mode();
        self.changed(reads, handle, pos);
        Some(next)
    }

    /// 玩家在保护线的设置界面里改设置 / 复位（服务端，调用方已经检查过权限）。下一个方块实体 tick
    /// 写进存档数据。Java: `IndependentSpecialCableBlockEntity.configure` / `resetProtection`
    pub fn with_cable<T>(
        &mut self,
        reads: &mut dyn WorldReads,
        handle: LevelRef,
        pos: [i32; 3],
        act: impl FnOnce(&mut IndependentSpecialCable) -> T,
    ) -> Option<T> {
        let level = self.level_of(reads, handle)?;
        let at = Position::new(pos[0], pos[1], pos[2]);
        self.tiles.cable(level, at).map(act)
    }
}
