//! tick 结束时的“发布这一帧的改动，再结算”，和过压效果在引擎这一层的入口。
//! Java: IndependentSiEnergy.java `afterLevel` 的中间一段（`entries.advance` → `effectPause` →
//!       `affectedEndpoints` → `apply` → `settleScoped`）
//!
//! 从 `frame.rs` 拆出来的（每个文件不超过 600 行）；原有的逻辑没有变，多了效果暂停那几行。

use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::hash::FastSet;
use crate::core::runtime::energy::independent_si_energy::{Effect, GridError};

use super::{GridWorld, IndependentSiEnergy, affected_endpoints};

impl<L: Copy + Eq + std::hash::Hash> IndependentSiEnergy<L> {
    pub(super) fn publish_and_settle<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
    ) -> Result<(), GridError> {
        let now = self.ticks;
        let Some(grid) = self.worlds.get_mut(&level) else {
            return Ok(());
        };
        let mut changes = std::mem::take(&mut grid.work.changes);
        let advanced = grid.entries.advance(now + 1, &mut changes);
        if let Err(error) = advanced {
            grid.work.changes = changes;
            return Err(GridError::of(error));
        }
        grid.special.advance(now + 1, &mut changes);
        // 上一帧的世界效果（熔线、爆炸）把这一帧定成了它的暂停帧：只用一次。
        // Java: `boolean effectPause = grid.effectPauseFrame == ticks + 1`
        let effect_pause = grid.effects.pause_frame == now + 1;
        if effect_pause {
            grid.effects.pause_frame = -1;
        }
        if changes.is_empty() && !effect_pause {
            grid.work.changes = changes;
            return self.settle(world, level, now, None, None);
        }
        let mut changed = FastSet::default();
        for change in &changes {
            changed.insert(change.key);
        }
        // 旧拓扑里靠近改动的端点（它们失去一条连接）……
        let mut affected = affected_endpoints(grid, &changed)?;
        if effect_pause {
            affected.extend(grid.effects.endpoints.drain());
        }
        let applied = grid.apply(&changes);
        changes.clear();
        grid.work.changes = changes;
        applied?;
        // ……和新拓扑里靠近改动的端点（它们得到一条连接）。
        affected.extend(affected_endpoints(grid, &changed)?);
        // 改动附近的端点这次 END 暂停，下一次 START 补上；互不相干的回路既不暂停，也不多送一次。
        for &at in &affected {
            grid.catch_up_endpoints.insert(at);
            grid.mark_chunk(at);
        }
        grid.catch_up = !grid.catch_up_endpoints.is_empty();
        grid.catch_up_frame = now;
        self.settle(world, level, now, None, Some(&affected))
    }

    /// 这个维度有没有等世界去做的过压效果。
    pub fn has_effects(&self, level: L) -> bool {
        self.worlds
            .get(&level)
            .is_some_and(|grid| grid.has_effects())
    }

    /// 取走一个维度等世界去做的过压效果。见 [`WorldGrid::drain_effects`](super::WorldGrid::drain_effects)。
    pub fn drain_effects(&mut self, level: L, sink: impl FnMut(Effect)) {
        if let Some(grid) = self.worlds.get_mut(&level) {
            grid.drain_effects(sink);
        }
    }

    /// 世界做完效果之后：这些位置的方块没了（爆炸波及的邻居）。出错时重建这个维度。
    /// 见 [`WorldGrid::forget_positions`](super::WorldGrid::forget_positions)。
    pub fn effects_removed<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
        gone: &[Position],
    ) {
        let forgotten = match self.worlds.get_mut(&level) {
            Some(grid) => grid.forget_positions(gone),
            None => Ok(()),
        };
        if let Err(error) = forgotten {
            self.fail(world, level, error);
        }
    }
}
