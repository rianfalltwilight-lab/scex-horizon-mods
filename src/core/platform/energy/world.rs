//! 胶水从世界读什么、往世界写什么，以及引擎看到的世界（[`GridWorld`] 的两个实现）。
//! Java: IndependentSiEnergy.java 里直接读 `ServerLevel` / `LevelChunk` / `BlockEntity` 的那些地方
//!       （`position`、`controls`、`getChunkNow`、`shouldTickBlocksAt`、`getGameTime`）
//!
//! [`WorldReads`] / [`WorldWrites`] 把胶水用到的 Horizon 调用收成十来个方法，每个方法在
//! [`HostReads`] / [`HostWrites`] 里是一两行 Horizon API。这样分是因为 `testing::FakeHost` 对其中
//! 大部分调用（`LevelRef::block_entities`、`should_tick_blocks_at`、`game_time`、
//! `BlockEntityRef::data` / `merge_data`）会 panic：测试用自己的替身实现这两个 trait，胶水的逻辑
//! （`glue.rs`）才测得到。`HostReads` / `HostWrites` 本身只过了编译，要进游戏验证。

use std::hash::Hasher;

use mod_api::{Compound, EntityRef, Host, LevelRef, ServerHost, Tag};

use crate::core::platform::nbt;
use crate::core::prefab::blockentity::wire::{blocked_mask, conductor_faces, energy_color_of};
use crate::core::runtime::energy::consts::{NBT_ENERGY, NBT_ENERGY_FRACTION};
use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::consts::ALL_FACES;
use crate::core::runtime::energy::engine::hash::{FastHasher, FastMap};
use crate::core::runtime::energy::independent_si_energy::{
    ConductorLimits, Delta, Element, GridWorld,
};
use crate::core::runtime::energy::topology::{Chunk, ChunkToken, TopologyError};

use super::independent::{IndependentSpecialCable, IndependentTiles, lowest_cable_limit};
use super::levels::{LevelId, Levels};
use super::node_registry::{NodeRegistry, NodeRole};

/// 胶水从世界读的东西。实现不能加载区块。
pub trait WorldReads {
    /// 维度名对应的句柄。Horizon: `host.level(name)`
    fn level(&mut self, name: &str) -> Option<LevelRef>;

    /// 句柄的维度名（只在第一次见到一个自定义维度时问）。Horizon: `level.dimension().id(host)`
    fn dimension_name(&mut self, level: LevelRef) -> Option<String>;

    /// 建筑高度：（最低的 y，高度）。Horizon: `level.height(host)`
    fn height(&mut self, level: LevelRef) -> Option<(i32, i32)>;

    /// 世界时间。Java: `level.getGameTime()`；Horizon: `level.game_time(host)`
    fn game_time(&mut self, level: LevelRef) -> i64;

    /// `at` 所在的区块现在 tick 方块。Java: `level.shouldTickBlocksAt(chunk)`；
    /// Horizon: `level.should_tick_blocks_at(host, at)`
    fn ticks_blocks(&mut self, level: LevelRef, at: [i32; 3]) -> bool;

    /// 把盒子（上界不含）里所有方块实体的位置追加到 `out`。Java: `chunk.getBlockEntitiesPos()`；
    /// Horizon: `level.block_entities(host, min, max)`
    fn block_entities(
        &mut self,
        level: LevelRef,
        min: [i32; 3],
        max: [i32; 3],
        out: &mut Vec<Position>,
    );

    /// `at` 的方块在登记表里的登记号；没登记或者没加载是 `None`。
    /// Java: `EnergyNodeRegistry` 按 `BuiltInRegistries.BLOCK.getKey(state.getBlock())` 查；
    /// Horizon: `level.block(host, at)`
    fn node_block(
        &mut self,
        level: LevelRef,
        at: [i32; 3],
        nodes: &mut NodeRegistry,
    ) -> Option<u32>;

    /// `at` 的方块实体的身份；没有方块实体是 `None`。同一个位置换了一个方块实体得到另一个值。
    /// Java: 方块实体对象本身；Horizon: `host.block_entity(level, at)`（句柄带着生命周期代数）
    fn tile(&mut self, level: LevelRef, at: [i32; 3]) -> Option<u64>;

    /// 有没有邻居给 `at` 红石信号。Java: `level.hasNeighborSignal(at)`；
    /// Horizon: `level.has_neighbor_signal(host, at)`
    fn neighbor_signal(&mut self, level: LevelRef, at: [i32; 3]) -> bool;

    /// `at` 的方块实体的存档数据（一份拷贝）；没有方块实体是 `None`。只在第一次用到一个变压器 /
    /// 特殊导线时读。Java: `chunk.getBlockEntity(at, IMMEDIATE)`；Horizon: `BlockEntityRef::data`
    fn saved(&mut self, level: LevelRef, at: [i32; 3]) -> Option<Compound>;

    /// 盒子里活着的、不是旁观者的活物，追加到 `out`（电击要找导线旁边的活物）。
    /// Java: `level.getEntitiesOfClass(LivingEntity.class, box, e -> e.isAlive() && !e.isSpectator())`；
    /// Horizon: `level.entities_in(host, min, max)` + `host.living(entity)` + `LivingRef::alive` +
    /// `EntityRef::spectator`
    fn living_in(
        &mut self,
        level: LevelRef,
        min: [f64; 3],
        max: [f64; 3],
        out: &mut Vec<EntityRef>,
    );
}

/// 胶水往世界写的东西：只有“把没对账的进出写回方块实体的存档数据”这一件事。
pub trait WorldWrites {
    /// 方块实体的存档数据（一份拷贝）。Horizon: `BlockEntityRef::data`
    fn saved_data(&mut self, level: LevelRef, at: [i32; 3]) -> Option<Compound>;

    /// 把 `patch` 并进方块实体的存档数据。写进去了返回 `true`。Horizon: `BlockEntityRef::merge_data`
    fn merge_saved(&mut self, level: LevelRef, at: [i32; 3], patch: Compound) -> bool;
}

/// [`WorldReads`] 在游戏里的实现。
pub struct HostReads<'a>(pub &'a dyn Host);

impl WorldReads for HostReads<'_> {
    fn level(&mut self, name: &str) -> Option<LevelRef> {
        self.0.level(name)
    }

    fn dimension_name(&mut self, level: LevelRef) -> Option<String> {
        level.dimension().id(self.0)
    }

    fn height(&mut self, level: LevelRef) -> Option<(i32, i32)> {
        level.height(self.0)
    }

    fn game_time(&mut self, level: LevelRef) -> i64 {
        level.game_time(self.0).unwrap_or(0)
    }

    fn ticks_blocks(&mut self, level: LevelRef, at: [i32; 3]) -> bool {
        level.should_tick_blocks_at(self.0, at).unwrap_or(false)
    }

    fn block_entities(
        &mut self,
        level: LevelRef,
        min: [i32; 3],
        max: [i32; 3],
        out: &mut Vec<Position>,
    ) {
        if let Some(found) = level.block_entities(self.0, min, max) {
            out.extend(
                found
                    .iter()
                    .map(|entity| Position::new(entity.pos[0], entity.pos[1], entity.pos[2])),
            );
        }
    }

    fn node_block(
        &mut self,
        level: LevelRef,
        at: [i32; 3],
        nodes: &mut NodeRegistry,
    ) -> Option<u32> {
        let key = level.block(self.0, at)?;
        nodes.by_key(key, || Some(key.id(self.0)))
    }

    fn tile(&mut self, level: LevelRef, at: [i32; 3]) -> Option<u64> {
        // 句柄里的代数是私有的；把整个句柄（世界、位置、代数）哈希成身份。两个不同的句柄撞成同一个
        // 值的概率是 2^-64，撞了的后果是“换了方块实体但引擎当成没换”（种类和损耗相同时跳过一次重登记）。
        let entity = self.0.block_entity(level, at)?;
        let mut hasher = FastHasher::default();
        std::hash::Hash::hash(&entity, &mut hasher);
        Some(hasher.finish())
    }

    fn neighbor_signal(&mut self, level: LevelRef, at: [i32; 3]) -> bool {
        level.has_neighbor_signal(self.0, at)
    }

    fn saved(&mut self, level: LevelRef, at: [i32; 3]) -> Option<Compound> {
        self.0.block_entity(level, at)?.data(self.0)
    }

    fn living_in(
        &mut self,
        level: LevelRef,
        min: [f64; 3],
        max: [f64; 3],
        out: &mut Vec<EntityRef>,
    ) {
        let Some(found) = level.entities_in(self.0, min, max) else {
            return;
        };
        for entity in found {
            let alive = self
                .0
                .living(entity)
                .is_some_and(|living| living.alive(self.0) == Some(true));
            if alive && entity.spectator(self.0) != Some(true) {
                out.push(entity);
            }
        }
    }
}

/// [`WorldWrites`] 在游戏里的实现。
pub struct HostWrites<'a>(pub &'a mut dyn ServerHost);

impl WorldWrites for HostWrites<'_> {
    fn saved_data(&mut self, level: LevelRef, at: [i32; 3]) -> Option<Compound> {
        self.0.block_entity(level, at)?.data(&*self.0)
    }

    fn merge_saved(&mut self, level: LevelRef, at: [i32; 3], patch: Compound) -> bool {
        match self.0.block_entity(level, at) {
            Some(entity) => entity.merge_data(self.0, patch).unwrap_or(false),
            None => false,
        }
    }
}

/// 把一笔没对账的进出记进存档数据里的余额：返回要并回去的两个键，和“扣不动的部分”（存档里的余额
/// 比要扣的少，说明两次对账之间有别的代码把余额改小了；余额停在 0）。进账加到溢出时给 `None`。
///
/// 键和格式和方块实体自己写的一样：`energy`（long）、`scex_energy_fraction`（long）。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
pub fn settle_saved(saved: &Compound, delta: Delta) -> Option<(Compound, EnergyAmount)> {
    let whole = nbt::get_long(saved, NBT_ENERGY).max(0);
    let fraction = nbt::get_long(saved, NBT_ENERGY_FRACTION);
    // 范围外的小数当成 0。Java: `scexLoadFraction`
    let fraction = if (0..EnergyAmount::UNITS).contains(&fraction) {
        fraction
    } else {
        0
    };
    let balance = EnergyAmount::new(whole, fraction).ok()?;
    let credited = balance.try_add(delta.credit).ok()?;
    let paid = delta.debit.min(credited);
    let shortfall = delta.debit.try_sub(paid).ok()?;
    let next = credited.try_sub(paid).ok()?;
    let mut patch = Compound::new();
    patch.insert(NBT_ENERGY.into(), Tag::Long(next.whole()));
    patch.insert(NBT_ENERGY_FRACTION.into(), Tag::Long(next.fraction()));
    Some((patch, shortfall))
}

/// 完整的世界：读得到方块实体。区块事件、tick 事件和方块实体的 tick 里用。
pub(super) struct View<'a> {
    pub(super) reads: &'a mut dyn WorldReads,
    pub(super) levels: &'a mut Levels,
    pub(super) nodes: &'a mut NodeRegistry,
    /// 现在加载着的区块 → 这次加载的令牌。
    pub(super) chunks: &'a FastMap<(LevelId, Chunk), u64>,
    /// 活着的变压器和特殊导线。
    pub(super) tiles: &'a mut IndependentTiles,
    /// 这次引擎调用里给过引擎的实体：引擎拿到的句柄是下标 + 1（`effects.rs` 再换回来）。
    pub(super) entities: &'a mut Vec<EntityRef>,
}

impl View<'_> {
    /// `at` 是特殊导线的话给它的状态对象（没建过就从存档数据建）。
    fn load_special(
        &mut self,
        level: LevelId,
        at: Position,
    ) -> Option<&mut IndependentSpecialCable> {
        let handle = self.levels.handle(level)?;
        let pos = [at.x, at.y, at.z];
        let block = self.reads.node_block(handle, pos, self.nodes)?;
        let NodeRole::Cable(kind) = self.nodes.profile(block)?.role else {
            return None;
        };
        let tile = self.reads.tile(handle, pos);
        let now = self.reads.game_time(handle);
        let reads = &mut *self.reads;
        self.tiles
            .cable_or_load((level, at), tile, kind, now, || reads.saved(handle, pos))
    }

    /// 一根普通线缆的面掩码：读它自己的存档数据（挡住的方向、颜色）；有颜色时再读每个已加载的邻居
    /// 是不是普通线缆、什么颜色。读不到存档数据时六面全开（Java: `tile == null` 时 `ALL_FACES`）。
    ///
    /// 每次观察这根线都要拷贝一份它的存档数据（有颜色时再加邻居的），会分配内存。观察只在拓扑变化时
    /// 发生，不在稳定的 tick 里。
    /// Java: `IndependentSiEnergy.conductorFaces(tile)`；邻居的颜色只看 `mio_icif_wire`
    /// （唯一实现 `IColoredEnergyTile` 的类），这里认的是“登记成普通线缆的方块”
    fn wire_faces(&mut self, level: LevelId, handle: LevelRef, at: Position) -> u8 {
        let Some(saved) = self.reads.saved(handle, [at.x, at.y, at.z]) else {
            return ALL_FACES;
        };
        let (reads, nodes, chunks) = (&mut *self.reads, &mut *self.nodes, self.chunks);
        conductor_faces(blocked_mask(&saved), energy_color_of(&saved), |face| {
            let next = at.adjacent(face)?;
            // 没加载的邻居不关面（不加载区块）。Java: `getChunkNow(…) != null`
            chunks.get(&(level, (next.x >> 4, next.z >> 4)))?;
            let pos = [next.x, next.y, next.z];
            let wire = reads
                .node_block(handle, pos, nodes)
                .and_then(|block| nodes.profile(block))
                .is_some_and(|profile| profile.role == NodeRole::Plain && profile.cable_rating > 0);
            if !wire {
                return Some(None);
            }
            Some(
                reads
                    .saved(handle, pos)
                    .and_then(|saved| energy_color_of(&saved)),
            )
        })
    }

    /// 区块里一个在建筑高度以内的位置（Horizon 的读数按方块位置问）。
    fn anchor(&mut self, level: LevelId, handle: LevelRef, chunk: Chunk) -> Option<[i32; 3]> {
        let reads = &mut *self.reads;
        let (min_y, _) = self.levels.height(level, || reads.height(handle))?;
        Some([chunk.0 << 4, min_y, chunk.1 << 4])
    }
}

impl GridWorld<LevelId> for View<'_> {
    fn chunk(&mut self, level: LevelId, chunk: Chunk) -> Option<ChunkToken> {
        self.chunks.get(&(level, chunk)).copied().map(ChunkToken)
    }

    fn block_entity_positions(&mut self, level: LevelId, chunk: Chunk, out: &mut Vec<Position>) {
        let Some(handle) = self.levels.handle(level) else {
            return;
        };
        let reads = &mut *self.reads;
        let Some((min_y, height)) = self.levels.height(level, || reads.height(handle)) else {
            return;
        };
        let (x, z) = (chunk.0 << 4, chunk.1 << 4);
        let top = min_y.saturating_add(height);
        self.reads
            .block_entities(handle, [x, min_y, z], [x + 16, top, z + 16], out);
    }

    /// Java: `position()` 里建 `Element` 的部分。受控方块没有方块实体时不是节点
    /// （Java: `if (tile == null …) observe(frame, at, null)`）。
    ///
    /// 面掩码：普通线缆按 [`View::wire_faces`] 读挡住的方向和颜色；别的方块六面全开（Java 的
    /// `conductorFaces(tile)` 对不是 `ICableEnergyNode` / `IColoredEnergyTile` 的方块实体就是这样）。
    fn node(&mut self, level: LevelId, at: Position) -> Result<Option<Element>, TopologyError> {
        let Some(handle) = self.levels.handle(level) else {
            return Ok(None);
        };
        let pos = [at.x, at.y, at.z];
        let Some(block) = self.reads.node_block(handle, pos, self.nodes) else {
            self.tiles.forget(level, at);
            return Ok(None);
        };
        let (Some(profile), Some(tile)) = (self.nodes.profile(block), self.reads.tile(handle, pos))
        else {
            // 方块不在了，或者换成了别的：它的状态对象（如果有）不能接着用。
            self.tiles.forget(level, at);
            return Ok(None);
        };
        let faces = if profile.role == NodeRole::Plain && profile.cable_rating > 0 {
            self.wire_faces(level, handle, at)
        } else {
            ALL_FACES
        };
        let reads = &mut *self.reads;
        let (mut routing, mut special) = (0, false);
        match profile.role {
            NodeRole::Plain => self.tiles.forget(level, at),
            // 变压器的路由签名随条目发布。Java: `routing = transformer.routingSignature()`
            NodeRole::Transformer { low_packet } => {
                let signal = reads.neighbor_signal(handle, pos);
                let load = || reads.saved(handle, pos);
                let key = (level, at);
                let state = self
                    .tiles
                    .transformer_or_load(key, Some(tile), low_packet, load);
                routing = state.map_or(0, |state| state.routing_signature(signal));
            }
            NodeRole::Cable(kind) => {
                special = true;
                let now = reads.game_time(handle);
                let load = || reads.saved(handle, pos);
                self.tiles
                    .cable_or_load((level, at), Some(tile), kind, now, load);
            }
        }
        Ok(Some(Element {
            block,
            conductor_loss: profile.conductor_loss,
            tile,
            faces,
            conductive_endpoint: profile.conductive_endpoint,
            routing,
            special,
        }))
    }

    fn special(&mut self, level: LevelId, at: Position) -> Option<&mut IndependentSpecialCable> {
        // 引擎每个 tick 对每根已发布的特殊导线问几次：建过的只查表。
        if self.tiles.cable(level, at).is_some() {
            return self.tiles.cable(level, at);
        }
        self.load_special(level, at)
    }

    fn neighbor_signal(&mut self, level: LevelId, at: Position) -> bool {
        match self.levels.handle(level) {
            Some(handle) => self.reads.neighbor_signal(handle, [at.x, at.y, at.z]),
            None => false,
        }
    }

    /// Java: `refreshLineVoltage()`：六个邻居里是线缆方块（`ICableBlock`）、又不是特殊导线的，取它们
    /// 等级的额定电压里最低的。没加载的位置读不到方块，自然跳过。
    fn line_limit(&mut self, level: LevelId, at: Position) -> i64 {
        let Some(handle) = self.levels.handle(level) else {
            return i64::MAX;
        };
        let (reads, nodes) = (&mut *self.reads, &mut *self.nodes);
        lowest_cable_limit((0..6u8).filter_map(|face| {
            let next = at.adjacent(face)?;
            let block = reads.node_block(handle, [next.x, next.y, next.z], nodes)?;
            let profile = nodes.profile(block)?;
            (profile.role == NodeRole::Plain && profile.cable_rating > 0)
                .then_some(profile.cable_rating)
        }))
    }

    fn controls(&mut self, level: LevelId, at: Position) -> bool {
        let Some(handle) = self.levels.handle(level) else {
            return false;
        };
        self.reads
            .node_block(handle, [at.x, at.y, at.z], self.nodes)
            .is_some()
    }

    fn conductor_limits(&mut self, _: LevelId, block: u32) -> ConductorLimits {
        self.nodes
            .profile(block)
            .map_or(ConductorLimits::NONE, |profile| profile.limits)
    }

    fn living_in(&mut self, level: LevelId, min: [f64; 3], max: [f64; 3], out: &mut Vec<u64>) {
        let Some(handle) = self.levels.handle(level) else {
            return;
        };
        let known = self.entities.len();
        self.reads.living_in(handle, min, max, self.entities);
        // 新找到的排在 `known` 之后；以前给过的实体用它原来的句柄，表里不留重复的。
        let mut next = known;
        for index in known..self.entities.len() {
            let entity = self.entities[index];
            match self.entities[..known]
                .iter()
                .position(|&seen| seen == entity)
            {
                Some(seen) => out.push(seen as u64 + 1),
                None => {
                    self.entities[next] = entity;
                    next += 1;
                    out.push(next as u64);
                }
            }
        }
        self.entities.truncate(next);
    }

    fn ticks_blocks(&mut self, level: LevelId, chunk: Chunk) -> bool {
        let Some(handle) = self.levels.handle(level) else {
            return false;
        };
        match self.anchor(level, handle, chunk) {
            Some(at) => self.reads.ticks_blocks(handle, at),
            None => false,
        }
    }

    fn game_time(&mut self, level: LevelId) -> i64 {
        match self.levels.handle(level) {
            Some(handle) => self.reads.game_time(handle),
            None => 0,
        }
    }
}

/// 只知道“一个位置的方块归不归引擎管”的世界。`block_changed` 和 `neighbor_notify` 里用：这两个
/// hook 只给只读的 `LevelHost`（读得到方块状态，读不到方块实体），事件本身带着那个位置的方块状态。
///
/// 引擎在这两个入口只问 `controls`（而且只问事件的那个位置）和 `chunk`；别的方法不会被调用，
/// `node` 被调用时报错（拓扑会把原因记进 `recovery_metrics().last_reason`），不悄悄答“没有节点”。
pub(super) struct StateView<'a> {
    pub(super) chunks: &'a FastMap<(LevelId, Chunk), u64>,
    pub(super) at: Position,
    pub(super) controlled: bool,
}

impl GridWorld<LevelId> for StateView<'_> {
    fn chunk(&mut self, level: LevelId, chunk: Chunk) -> Option<ChunkToken> {
        self.chunks.get(&(level, chunk)).copied().map(ChunkToken)
    }

    fn block_entity_positions(&mut self, _: LevelId, _: Chunk, _: &mut Vec<Position>) {}

    fn node(&mut self, _: LevelId, _: Position) -> Result<Option<Element>, TopologyError> {
        Err(TopologyError::new(
            "Block entity read from a block-state hook",
        ))
    }

    fn controls(&mut self, _: LevelId, at: Position) -> bool {
        at == self.at && self.controlled
    }

    fn ticks_blocks(&mut self, _: LevelId, _: Chunk) -> bool {
        false
    }

    fn game_time(&mut self, _: LevelId) -> i64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eu(whole: i64) -> EnergyAmount {
        EnergyAmount::of(whole).unwrap()
    }

    // 写回的算术。键和格式：Java AbstractEnergyBlockEntity.saveAdditional 的 `energy`（long）和
    //   `scex_energy_fraction`（long，单位 2^-52 EU）。数字是手算的：10.5 + 5.25 − 0.75 = 15；
    //   余额比要扣的少时停在 0，差额报出来（本移植自己的规则，Java 没有“两本账”）。
    #[test]
    fn a_delta_settles_into_the_saved_balance() {
        let half = EnergyAmount::UNITS / 2;
        let amount = |whole: i64, fraction: i64| EnergyAmount::new(whole, fraction).unwrap();
        let mut saved = Compound::new();
        saved.insert("energy".into(), Tag::Long(10));
        saved.insert("scex_energy_fraction".into(), Tag::Long(half));
        saved.insert("progress".into(), Tag::Int(7));
        let delta = Delta {
            credit: amount(5, half / 2),
            debit: amount(0, half + half / 2),
        };
        let (patch, shortfall) = settle_saved(&saved, delta).unwrap();
        assert_eq!(nbt::get_long(&patch, "energy"), 15);
        assert_eq!(nbt::get_long(&patch, "scex_energy_fraction"), 0);
        assert_eq!(patch.len(), 2);
        assert!(shortfall.is_zero());

        let overdrawn = Delta {
            credit: eu(0),
            debit: eu(12),
        };
        let (patch, shortfall) = settle_saved(&saved, overdrawn).unwrap();
        assert_eq!(nbt::get_long(&patch, "energy"), 0);
        assert_eq!(nbt::get_long(&patch, "scex_energy_fraction"), 0);
        assert_eq!(shortfall, amount(1, half));

        // 新放下、还没写过余额的方块实体：当成 0。
        let credit = Delta {
            credit: eu(3),
            debit: eu(0),
        };
        let (patch, _) = settle_saved(&Compound::new(), credit).unwrap();
        assert_eq!(nbt::get_long(&patch, "energy"), 3);
    }

    // 方块事件里的世界只答“事件那个位置的方块归不归引擎管”；读方块实体是错误，不是“没有节点”。
    //   本移植自己的规则（Java 的这两个事件拿得到完整的世界）。
    #[test]
    fn a_block_state_hook_cannot_read_block_entities() {
        let chunks = FastMap::default();
        let at = Position::new(1, 2, 3);
        let mut view = StateView {
            chunks: &chunks,
            at,
            controlled: true,
        };
        assert!(view.controls(LevelId::OVERWORLD, at));
        assert!(!view.controls(LevelId::OVERWORLD, Position::new(1, 2, 4)));
        assert!(view.node(LevelId::OVERWORLD, at).is_err());
        assert_eq!(view.chunk(LevelId::OVERWORLD, (0, 0)), None);
    }
}
