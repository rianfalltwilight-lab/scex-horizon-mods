//! 一次结算的范围：引擎在结算里看到的世界，和一组拓扑改动影响到哪些端点。
//! Java: IndependentSiEnergy.java 的 `affectedEndpoints`、`readyChunk`

use crate::core::platform::energy::independent::IndependentSpecialCable;
use crate::core::runtime::energy::engine::conductor_registry::{IslandRef, Position};
use crate::core::runtime::energy::engine::hash::FastSet;
use crate::core::runtime::energy::independent_si_energy::settle::SettleWorld;
use crate::core::runtime::energy::independent_si_energy::{ConductorLimits, GridError, WorldGrid};
use crate::core::runtime::energy::topology::{Chunk, PlatformTopology};

use super::GridWorld;

/// 一次结算里引擎看到的世界：区块能不能参加，以及路径上的特殊导线。
pub(super) struct Access<'a, L, W: ?Sized> {
    pub(super) world: &'a mut W,
    pub(super) topology: &'a PlatformTopology<L>,
    pub(super) level: L,
}

impl<L: Copy + Eq + std::hash::Hash, W: GridWorld<L> + ?Sized> SettleWorld for Access<'_, L, W> {
    /// Java: `readyChunk(level, at)`：已加载、在 tick 方块、拓扑里就绪。
    fn chunk_ok(&mut self, chunk: Chunk) -> bool {
        self.world.chunk(self.level, chunk).is_some()
            && self.world.ticks_blocks(self.level, chunk)
            && self.topology.chunk_ready(self.level, chunk)
    }

    fn special(&mut self, at: Position) -> Option<&mut IndependentSpecialCable> {
        self.world.special(self.level, at)
    }

    fn line_limit(&mut self, at: Position) -> i64 {
        self.world.line_limit(self.level, at)
    }

    fn limits(&mut self, block: u32) -> ConductorLimits {
        self.world.conductor_limits(self.level, block)
    }

    fn living_in(&mut self, min: [f64; 3], max: [f64; 3], out: &mut Vec<u64>) {
        self.world.living_in(self.level, min, max, out);
    }
}

/// 一组改动的位置可能影响到的端点：每个改动的位置和它的六个邻居，以及有一面贴着“含有改动位置或其
/// 邻居的导线分量”的端点。用现在已发布的导线快照；`apply` 前后各调一次，盖住旧拓扑和新拓扑。
/// Java: `affectedEndpoints(grid, changes)`（0.1.11.0 之前的写法：逐个端点看；按岛找邻居的优化没搬）
pub(in crate::core::runtime::energy::independent_si_energy) fn affected_endpoints(
    grid: &mut WorldGrid,
    changes: &FastSet<Position>,
) -> Result<FastSet<Position>, GridError> {
    let mut result = changes.clone();
    let snapshot = grid.conductors.snapshot().map_err(GridError::of)?;
    let mut islands: Vec<IslandRef> = Vec::new();
    let mut note = |at: Position| {
        if let Some(island) = snapshot.island(at)
            && !islands.contains(&island)
        {
            islands.push(island);
        }
    };
    for &at in changes {
        note(at);
        for face in 0..6u8 {
            if let Some(next) = at.adjacent(face) {
                result.insert(next);
                note(next);
            }
        }
    }
    if islands.is_empty() {
        return Ok(result);
    }
    for (at, _) in grid.machines.iter() {
        let touches = (0..6u8).any(|face| {
            at.adjacent(face)
                .and_then(|next| snapshot.island(next))
                .is_some_and(|island| islands.contains(&island))
        });
        if touches {
            result.insert(*at);
        }
    }
    Ok(result)
}
