//! 特殊导线在引擎里的那一半：观察到的导通状态晚一帧发布，以及每个 tick 开始 / 结束时驱动它们。
//! Java: IndependentSiEnergy.java 的 `WorldGrid.observeSpecial` / `advanceSpecial` / `forget`、
//!       `beforeLevel` 里刷新特殊导线输入的循环、`afterLevel` 里轮询检测线和评估保护线的两个循环
//!
//! 特殊导线的状态对象（Java 的 `IndependentSpecialCableBlockEntity`）不在引擎里：引擎通过
//! [`GridWorld::special`] 向世界要，世界那边同时负责把它存进方块实体的存档数据。
//!
//! 和普通条目不一样的地方：普通条目同一帧里“加了又拆”会抵消；特殊导线量到的每一次通 / 断都要
//! 依次在连续的帧里发布（分流线的脉冲）。

use std::collections::BTreeMap;

use crate::core::platform::energy::independent::Report;
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::deferred_entries::Change;
use crate::core::runtime::energy::engine::hash::FastMap;
use crate::core::runtime::energy::topology::Chunk;

use super::consts::{SPECIAL_OBSERVED_LIMIT, SPECIAL_PENDING_FRAMES};
use super::frame::GridWorld;
use super::{Element, GridError, IndependentSiEnergy, WorldGrid};

/// 一帧里观察到的特殊导线改动，按第一次观察的顺序（Java 的 `LinkedHashMap`）。
type Batch = Vec<(Position, Option<Element>)>;

/// Java: `WorldGrid.specialObserved` / `specialPublished` / `specialPending`
#[derive(Debug, Default)]
pub(super) struct SpecialQueue {
    pub(super) observed: FastMap<Position, Element>,
    published: FastMap<Position, Element>,
    pending: BTreeMap<i64, Batch>,
    /// 用过的批次，留着容量。
    spare: Vec<Batch>,
}

impl SpecialQueue {
    /// 把一次观察排到第 `frame + 1` 帧发布；和上一次观察相同的不排。`value` 是 `None` 表示这根
    /// 特殊导线不在了。Java: `observeSpecial(frame, at, value)`
    pub(super) fn observe(
        &mut self,
        frame: i64,
        at: Position,
        value: Option<Element>,
    ) -> Result<(), GridError> {
        if self.observed.get(&at).copied() == value {
            return Ok(());
        }
        match value {
            Some(element) => self.observed.insert(at, element),
            None => self.observed.remove(&at),
        };
        if self.observed.len() > SPECIAL_OBSERVED_LIMIT
            || self.pending.len() > SPECIAL_PENDING_FRAMES
        {
            return Err(GridError("Special cable queue limit reached".into()));
        }
        let spare = &mut self.spare;
        let batch = self
            .pending
            .entry(frame + 1)
            .or_insert_with(|| spare.pop().unwrap_or_default());
        match batch.iter_mut().find(|(known, _)| *known == at) {
            Some(slot) => slot.1 = value,
            None => batch.push((at, value)),
        }
        Ok(())
    }

    /// 发布到第 `frame` 帧为止的改动，追加到 `out`。一次“变成导通”只有在它现在还导通时才发布
    /// （发布之前就结束了的脉冲不能给补结算留下一条导通的条目）。Java: `advanceSpecial(frame)`
    pub(super) fn advance(&mut self, frame: i64, out: &mut Vec<Change<Position, Element>>) {
        while let Some(entry) = self.pending.first_entry() {
            if *entry.key() > frame {
                break;
            }
            let mut batch = entry.remove();
            for (at, after) in batch.drain(..) {
                if let Some(next) = after
                    && next.is_conductor()
                {
                    let current = self.observed.get(&at);
                    let live =
                        current.is_some_and(|now| now.tile == next.tile && now.is_conductor());
                    if !live {
                        continue;
                    }
                }
                let before = match after {
                    Some(next) => self.published.insert(at, next),
                    None => self.published.remove(&at),
                };
                if before != after {
                    out.push(Change {
                        key: at,
                        before,
                        after,
                    });
                }
            }
            self.spare.push(batch);
        }
    }

    /// 撤掉位置符合条件的所有观察和发布；每个已发布的条目往 `out` 里加一条“拿掉”。
    /// Java: `WorldGrid.forget(predicate)` 里特殊导线的那一半
    pub(super) fn forget_if(
        &mut self,
        mut gone: impl FnMut(Position) -> bool,
        out: &mut Vec<Change<Position, Element>>,
    ) {
        self.published.retain(|at, element| {
            let remove = gone(*at);
            if remove {
                out.push(Change {
                    key: *at,
                    before: Some(*element),
                    after: None,
                });
            }
            !remove
        });
        self.observed.retain(|at, _| !gone(*at));
        for batch in self.pending.values_mut() {
            batch.retain(|(at, _)| !gone(*at));
        }
        self.pending.retain(|_, batch| !batch.is_empty());
    }

    pub(super) fn clear(&mut self) {
        self.observed.clear();
        self.published.clear();
        self.pending.clear();
    }
}

impl WorldGrid {
    /// 已发布的特殊导线数（导通的和断开的都算）。Java: `specialCables.size()`
    pub fn special_cables(&self) -> usize {
        self.special_cables.len()
    }

    /// 因为保护线断开而整个没提交的窗口数。Java: `protectionHolds()`
    pub fn protection_holds(&self) -> u64 {
        self.protection_holds
    }

    /// 取走保护线动作的记录（告警、粒子、声音由适配层去做）。
    pub fn drain_reports(&mut self, mut sink: impl FnMut(Position, Report)) {
        for (at, report) in self.reports.drain(..) {
            sink(at, report);
        }
    }

    /// 已发布的特殊导线的位置，追加到 `out`。
    fn specials_in(&self, out: &mut Vec<Position>) {
        out.extend(self.special_cables.keys().copied());
    }
}

impl<L: Copy + Eq + std::hash::Hash> IndependentSiEnergy<L> {
    /// 已发布、所在区块现在加载着并且 tick 方块的特殊导线。Java: 三个循环共同的条件
    /// `getChunkNow(…) != null && !cable.isRemoved() && level.shouldTickBlocksAt(…)`
    /// （“没被移除”由 [`GridWorld::special`] 回答 `None` 表示）
    fn ticking_specials<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
    ) -> Vec<Position> {
        let mut cables = std::mem::take(&mut self.scratch);
        cables.clear();
        if let Some(grid) = self.worlds.get(&level) {
            grid.specials_in(&mut cables);
        }
        let mut known: Option<(Chunk, bool)> = None;
        cables.retain(|at| {
            let chunk = at.chunk();
            match known {
                Some((last, ticking)) if last == chunk => ticking,
                _ => {
                    let ticking =
                        world.chunk(level, chunk).is_some() && world.ticks_blocks(level, chunk);
                    known = Some((chunk, ticking));
                    ticking
                }
            }
        });
        cables
    }

    /// tick 开始：每根特殊导线按红石输入（和继电器）更新导通状态；变了的排一次拓扑观察。
    /// Java: `beforeLevel` 的第一个循环 `if (cable.refreshInput()) topology.changed(level, at)`
    pub(super) fn refresh_special_inputs<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
    ) {
        let mut cables = self.ticking_specials(world, level);
        cables.retain(|&at| {
            let signal = world.neighbor_signal(level, at);
            world
                .special(level, at)
                .is_some_and(|cable| cable.refresh_input(signal))
        });
        for &at in &cables {
            self.changed(world, level, at);
        }
        self.scratch = cables;
    }

    /// tick 结束、结算之前：轮询检测线。Java: `afterLevel` 的第一个循环 `cable.sampleDetector()`
    pub(super) fn sample_detectors<W: GridWorld<L> + ?Sized>(&mut self, world: &mut W, level: L) {
        let cables = self.ticking_specials(world, level);
        if !cables.is_empty() {
            let now = world.game_time(level);
            for &at in &cables {
                if let Some(cable) = world.special(level, at) {
                    cable.sample_detector(now);
                }
            }
        }
        self.scratch = cables;
    }

    /// tick 结束、结算之后：保护线的过载、重合、冷却。导通状态的变化在下一个 tick 开始时
    /// （[`Self::refresh_special_inputs`]）进拓扑，和分流线一样。
    /// Java: `afterLevel` 的最后一个循环 `cable.evaluateProtection()`
    pub(super) fn evaluate_protection<W: GridWorld<L> + ?Sized>(
        &mut self,
        world: &mut W,
        level: L,
    ) {
        let cables = self.ticking_specials(world, level);
        if !cables.is_empty() {
            let now = world.game_time(level);
            for &at in &cables {
                let report = world
                    .special(level, at)
                    .and_then(|cable| cable.evaluate_protection(now));
                if let (Some(report), Some(grid)) = (report, self.worlds.get_mut(&level)) {
                    grid.reports.push((at, report));
                }
            }
        }
        self.scratch = cables;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cable(tile: u64, conducting: bool) -> Element {
        Element {
            block: 7,
            conductor_loss: if conducting { 500 } else { -2 },
            tile,
            faces: 63,
            conductive_endpoint: false,
            routing: 0,
            special: true,
        }
    }

    fn advance(queue: &mut SpecialQueue, frame: i64) -> Vec<Change<Position, Element>> {
        let mut out = Vec::new();
        queue.advance(frame, &mut out);
        out
    }

    // Java: observeSpecial（和上一次观察相同的不排；排到 `frame + 1`）、advanceSpecial（按帧的顺序发布；
    //   “A transient enabling pulse which ended before publication must not create a conducting entry”）、
    //   类注释 “measured splitter pulses preserve the observed off/on transitions in consecutive frames”。
    //   没有直接测这个队列的 GameTest，期望值按这几句手算。
    #[test]
    fn special_observations_publish_in_frame_order() {
        let mut queue = SpecialQueue::default();
        let at = Position::new(1, 2, 3);
        queue.observe(10, at, Some(cable(1, true))).unwrap();
        queue.observe(10, at, Some(cable(1, true))).unwrap();
        assert!(advance(&mut queue, 10).is_empty());
        let published = advance(&mut queue, 11);
        assert_eq!(published.len(), 1);
        assert_eq!(
            (published[0].before, published[0].after),
            (None, Some(cable(1, true)))
        );

        // 断开在第 12 帧发布，重新导通在第 13 帧发布：两次都留着，不抵消。
        queue.observe(11, at, Some(cable(1, false))).unwrap();
        queue.observe(12, at, Some(cable(1, true))).unwrap();
        let off = advance(&mut queue, 12);
        assert_eq!(off[0].after, Some(cable(1, false)));
        let on = advance(&mut queue, 13);
        assert_eq!(on[0].after, Some(cable(1, true)));

        // 发布之前就结束了的导通脉冲不发布；随后的“断开”和已发布的一样，也不产生改动。
        queue.observe(13, at, Some(cable(1, false))).unwrap();
        assert_eq!(advance(&mut queue, 14).len(), 1);
        queue.observe(14, at, Some(cable(1, true))).unwrap();
        queue.observe(15, at, Some(cable(1, false))).unwrap();
        assert!(advance(&mut queue, 15).is_empty());
        assert!(advance(&mut queue, 16).is_empty());

        // 拿掉：已发布的条目给一条改动，之后什么都不剩。
        let mut out = Vec::new();
        queue.forget_if(|gone| gone == at, &mut out);
        assert_eq!((out.len(), out[0].after), (1, None));
        assert!(queue.observed.is_empty() && advance(&mut queue, 99).is_empty());
    }

    // Java: observeSpecial `if (specialObserved.size() > 100_000 || specialPending.size() > 4)
    //   throw new IllegalStateException("Special cable queue limit reached")`：
    //   已经有 5 帧在等的时候，再来一次观察就报错。
    #[test]
    fn too_many_pending_frames_are_an_error() {
        let mut queue = SpecialQueue::default();
        for frame in 0..5 {
            let at = Position::new(frame as i32, 0, 0);
            queue.observe(frame, at, Some(cable(1, true))).unwrap();
        }
        let error = queue.observe(5, Position::new(9, 0, 0), Some(cable(1, true)));
        assert_eq!(error.unwrap_err().0, "Special cable queue limit reached");
    }
}
