//! 电网自己记账的余额，一次事务里要么全部写入、要么都不写。
//! Java: core/runtime/energy/engine/NetworkCell.java
//!
//! Java 版每个 `NetworkCell` 是一个对象，报价（`Quote`）靠对象身份绑定到它和它当时的修订。Rust 里
//! 所有 cell 放在一张表（[`NetworkCells`]）里，用 [`CellId`]（槽位 + 代数）指认；修订是表里单调递增的
//! 序号。规则和 Java 相同：
//! - `quote` 给出当前余额的快照；`replace`（读档、本地消耗、策略变化）和成功的 `commit` 都会让旧报价失效。
//! - `commit` 先检查全部写入（不能重复、差额 + 损耗 = 0），再调一次 world guard，最后核对每个报价仍然
//!   有效，全部通过才赋值。guard 里改动了参与方的话，这次事务作废（返回 `false`）。
//! - `retire`（卸载、拆除）永久吊销这个身份；重新加载要建新的 cell。
//!
//! 和 Java 不同的地方：
//! - 线程约束由 `&mut` 保证，没有运行时检查（Java 的 "Wrong storage thread"）。
//! - `observe` 是同一线程上的只读读数；Java 版给别的线程用的 `volatile` 快照没有搬。退役之后读不到。
//! - `commit` 不分配内存（Java 每次建一个 `IdentityHashMap` 和几个数组）。

use std::fmt;

use super::energy_amount::{EnergyAmount, EnergyAmountError};

/// Java 版抛出的异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CellError {
    /// Java: `IllegalStateException("Retired storage")`
    Retired,
    /// Java: `IllegalArgumentException("Duplicate cell")`
    DuplicateCell,
    /// Java: `IllegalArgumentException("Unbalanced transaction")`
    Unbalanced,
}

impl fmt::Display for CellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Retired => "Retired storage",
            Self::DuplicateCell => "Duplicate cell",
            Self::Unbalanced => "Unbalanced transaction",
        })
    }
}

impl std::error::Error for CellError {}

/// 一个 cell 的身份。槽位会被重复使用，代数不同就是另一个 cell。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellId {
    index: u32,
    generation: u32,
}

/// 绑定到 cell 和它当时修订的余额快照。调用方造不出来，只能从 [`NetworkCells::quote`] 拿。
/// Java: `NetworkCell.Quote`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Quote {
    cell: CellId,
    revision: u64,
    amount: EnergyAmount,
}

impl Quote {
    /// 报价属于哪个 cell。
    #[inline]
    pub const fn cell(&self) -> CellId {
        self.cell
    }

    /// 整数部分。Java: `amount()`
    #[inline]
    pub const fn amount(&self) -> i64 {
        self.amount.whole()
    }

    /// 小数部分。Java: `fraction()`
    #[inline]
    pub const fn fraction(&self) -> i64 {
        self.amount.fraction()
    }

    /// Java: `exactAmount()`
    #[inline]
    pub const fn exact_amount(&self) -> EnergyAmount {
        self.amount
    }
}

/// 一笔写入。余额不变的参与方也要列进来，这样它们的需求快照同样受保护。
/// Java: `NetworkCell.Write`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Write {
    expected: Quote,
    next: EnergyAmount,
}

impl Write {
    /// Java: `new Write(expected, EnergyAmount next)`
    #[inline]
    pub const fn new(expected: Quote, next: EnergyAmount) -> Self {
        Self { expected, next }
    }

    /// 整数输送：保留报价里的小数部分。Java: `new Write(expected, long nextAmount)`
    #[inline]
    pub const fn whole(expected: Quote, next_amount: i64) -> Result<Self, EnergyAmountError> {
        match EnergyAmount::new(next_amount, expected.fraction()) {
            Ok(next) => Ok(Self { expected, next }),
            Err(error) => Err(error),
        }
    }

    #[inline]
    pub const fn expected(&self) -> Quote {
        self.expected
    }

    /// Java: `exactNextAmount()`
    #[inline]
    pub const fn exact_next_amount(&self) -> EnergyAmount {
        self.next
    }
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    amount: EnergyAmount,
    revision: u64,
    generation: u32,
    live: bool,
    /// 最近一次把它列为参与方的事务序号（查重用）。
    stamp: u64,
}

/// 一个电网（一个维度）的全部 cell。Java: 所有 `NetworkCell` 对象 + 静态的 `commit`
#[derive(Clone, Debug, Default)]
pub struct NetworkCells {
    slots: Vec<Slot>,
    free: Vec<u32>,
    revisions: u64,
    commits: u64,
}

impl NetworkCells {
    pub fn new() -> Self {
        Self::default()
    }

    /// 还没退役的 cell 个数。
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    fn next_revision(&mut self) -> u64 {
        self.revisions += 1;
        self.revisions
    }

    #[inline]
    fn slot(&self, id: CellId) -> Option<&Slot> {
        self.slots
            .get(id.index as usize)
            .filter(|slot| slot.live && slot.generation == id.generation)
    }

    /// Java: `new NetworkCell(initialAmount)`
    pub fn create(&mut self, initial: EnergyAmount) -> CellId {
        let revision = self.next_revision();
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.amount = initial;
            slot.revision = revision;
            slot.live = true;
            return CellId {
                index,
                generation: slot.generation,
            };
        }
        let index = self.slots.len() as u32;
        self.slots.push(Slot {
            amount: initial,
            revision,
            generation: 0,
            live: true,
            stamp: 0,
        });
        CellId {
            index,
            generation: 0,
        }
    }

    /// 只读的余额，不能用来构造写入。退役之后是 `None`。Java: `observe()`
    #[inline]
    pub fn observe(&self, id: CellId) -> Option<EnergyAmount> {
        self.slot(id).map(|slot| slot.amount)
    }

    /// Java: `quote()`（退役后抛 "Retired storage"）
    #[inline]
    pub fn quote(&self, id: CellId) -> Result<Quote, CellError> {
        let slot = self.slot(id).ok_or(CellError::Retired)?;
        Ok(Quote {
            cell: id,
            revision: slot.revision,
            amount: slot.amount,
        })
    }

    /// `quote` 仍然是这个 cell 当前的报价。
    #[inline]
    pub fn is_current(&self, quote: &Quote) -> bool {
        self.slot(quote.cell)
            .is_some_and(|slot| slot.revision == quote.revision)
    }

    /// 读档、本地消耗和策略变化：直接换余额，之前的报价全部失效。Java: `replace(nextAmount)`
    pub fn replace(&mut self, id: CellId, next: EnergyAmount) -> Result<(), CellError> {
        if self.slot(id).is_none() {
            return Err(CellError::Retired);
        }
        let revision = self.next_revision();
        let slot = &mut self.slots[id.index as usize];
        slot.amount = next;
        slot.revision = revision;
        Ok(())
    }

    /// 卸载或拆除：永久吊销这个身份。已经退役的再退役一次没有效果。Java: `retire()`
    pub fn retire(&mut self, id: CellId) {
        if self.slot(id).is_none() {
            return;
        }
        let slot = &mut self.slots[id.index as usize];
        slot.live = false;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(id.index);
    }

    /// 提交一组写入。先检查全部写入再赋值；`world_guard` 在最后的报价核对之前调一次，
    /// 所以 guard 里改了参与方的事务不会被放行。容量和发包策略归规划方管，这里不查
    /// （观察到的超容量余额是可以表示的）。
    ///
    /// 返回 `Ok(false)`：guard 拒绝，或者某个报价已经过期 / cell 已退役；什么都没写。
    /// Java: `NetworkCell.commit(requested, dissipated, worldGuard)`
    pub fn commit(
        &mut self,
        writes: &[Write],
        dissipated: EnergyAmount,
        world_guard: impl FnOnce(&mut Self) -> bool,
    ) -> Result<bool, CellError> {
        self.commits += 1;
        let stamp = self.commits;
        // 进账（写入后的余额 + 损耗）和出账（报价时的余额）分开累加，最后比较。
        // 每一项小于 2^115，u128 能放下 8192 项；放不下时当作不平衡。
        let mut after = dissipated.units();
        let mut before = 0u128;
        for (at, write) in writes.iter().enumerate() {
            let id = write.expected.cell;
            let live = self
                .slots
                .get_mut(id.index as usize)
                .filter(|slot| slot.live && slot.generation == id.generation);
            match live {
                Some(slot) => {
                    if slot.stamp == stamp {
                        return Err(CellError::DuplicateCell);
                    }
                    slot.stamp = stamp;
                }
                // 已退役的 cell 不占槽位的标记；和前面的写入逐个比（少见的路径）。
                None => {
                    if writes[..at].iter().any(|other| other.expected.cell == id) {
                        return Err(CellError::DuplicateCell);
                    }
                }
            }
            after = after
                .checked_add(write.next.units())
                .ok_or(CellError::Unbalanced)?;
            before = before
                .checked_add(write.expected.amount.units())
                .ok_or(CellError::Unbalanced)?;
        }
        if after != before {
            return Err(CellError::Unbalanced);
        }
        if !world_guard(self) {
            return Ok(false);
        }
        if !writes.iter().all(|write| self.is_current(&write.expected)) {
            return Ok(false);
        }
        for write in writes {
            let revision = self.next_revision();
            let slot = &mut self.slots[write.expected.cell.index as usize];
            slot.amount = write.next;
            slot.revision = revision;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eu(whole: i64) -> EnergyAmount {
        EnergyAmount::of(whole).unwrap()
    }

    // Java GameTest: EnergyEngineRegressionGameTests.transformerOffThreadSaveAndReadMatchActiveCellBalance
    //   变压器余额 123.75，托管 cell 50.5：
    //   `commit(List.of(new Write(escrow.quote(), ZERO), new Write(snap.energy(), initial.add(delta))), ZERO, () -> true)`
    //   成功（“Expected transformer cell commit to succeed”），变压器的余额变成 174.25。
    #[test]
    fn an_escrow_moves_into_a_transformer_cell() {
        let mut cells = NetworkCells::new();
        let initial = EnergyAmount::from_double(123.75).unwrap();
        let delta = EnergyAmount::from_double(50.5).unwrap();
        let expected = initial.try_add(delta).unwrap();
        let transformer = cells.create(initial);
        let escrow = cells.create(delta);
        let writes = [
            Write::new(cells.quote(escrow).unwrap(), EnergyAmount::ZERO),
            Write::new(cells.quote(transformer).unwrap(), expected),
        ];
        assert_eq!(
            cells.commit(&writes, EnergyAmount::ZERO, |_| true),
            Ok(true)
        );
        assert_eq!(cells.observe(transformer), Some(expected));
        assert_eq!(cells.observe(transformer).unwrap().to_double(), 174.25);
        assert_eq!(cells.observe(escrow), Some(EnergyAmount::ZERO));
    }

    // 下面几条没有 GameTest，按 Java 源码的规则写；每条注明是哪一处。

    // Java: commit：`balance = dissipated + Σ(next − expected)`，不为 0 抛 "Unbalanced transaction"；
    //   同一个 cell 出现两次抛 "Duplicate cell"。损耗算在进账一侧：源 −32、汇 +30、损耗 2 是平衡的。
    #[test]
    fn a_commit_must_balance_and_name_each_cell_once() {
        let mut cells = NetworkCells::new();
        let source = cells.create(eu(100));
        let sink = cells.create(eu(0));
        let (from, to) = (cells.quote(source).unwrap(), cells.quote(sink).unwrap());
        let lossy = [Write::new(from, eu(68)), Write::new(to, eu(30))];
        assert_eq!(
            cells.commit(&lossy, EnergyAmount::ZERO, |_| true),
            Err(CellError::Unbalanced)
        );
        assert_eq!(cells.observe(source), Some(eu(100)));
        let twice = [Write::new(from, eu(68)), Write::new(from, eu(68))];
        assert_eq!(
            cells.commit(&twice, eu(64), |_| true),
            Err(CellError::DuplicateCell)
        );
        assert_eq!(cells.commit(&lossy, eu(2), |_| true), Ok(true));
        assert_eq!(
            (cells.observe(source), cells.observe(sink)),
            (Some(eu(68)), Some(eu(30)))
        );
        assert_eq!(CellError::Unbalanced.to_string(), "Unbalanced transaction");
    }

    // Java: commit 成功后每个参与的 cell 换新修订（`revision = revisions[i]`），旧报价作废：
    //   用同一组写入再提交一次返回 false，余额不变。余额没变的参与方（“zero-delta participants”）也一样。
    #[test]
    fn a_committed_quote_cannot_be_used_again() {
        let mut cells = NetworkCells::new();
        let source = cells.create(eu(100));
        let sink = cells.create(eu(0));
        let bystander = cells.create(eu(7));
        let writes = [
            Write::new(cells.quote(source).unwrap(), eu(68)),
            Write::new(cells.quote(sink).unwrap(), eu(32)),
            Write::new(cells.quote(bystander).unwrap(), eu(7)),
        ];
        let stale_bystander = cells.quote(bystander).unwrap();
        assert_eq!(
            cells.commit(&writes, EnergyAmount::ZERO, |_| true),
            Ok(true)
        );
        assert!(!cells.is_current(&stale_bystander));
        assert_eq!(
            cells.commit(&writes, EnergyAmount::ZERO, |_| true),
            Ok(false)
        );
        assert_eq!(cells.observe(source), Some(eu(68)));
    }

    // Java: commit 的注释“The world guard runs once, before the final snapshot checks, so a guard which changes a
    //   participant cannot authorize a stale transaction”；guard 返回 false 时什么都不写。
    // Java: replace：“Loading, local consumption and policy changes invalidate prior quotes.”
    #[test]
    fn the_world_guard_can_veto_and_cannot_authorise_a_stale_write() {
        let mut cells = NetworkCells::new();
        let source = cells.create(eu(100));
        let sink = cells.create(eu(0));
        let writes = [
            Write::new(cells.quote(source).unwrap(), eu(68)),
            Write::new(cells.quote(sink).unwrap(), eu(32)),
        ];
        assert_eq!(
            cells.commit(&writes, EnergyAmount::ZERO, |_| false),
            Ok(false)
        );
        assert_eq!(cells.observe(source), Some(eu(100)));
        // guard 里机器自己用掉了 1 EU：事务作废，guard 的改动保留。
        let spent = cells.commit(&writes, EnergyAmount::ZERO, |cells| {
            cells.replace(source, eu(99)).unwrap();
            true
        });
        assert_eq!(spent, Ok(false));
        assert_eq!(
            (cells.observe(source), cells.observe(sink)),
            (Some(eu(99)), Some(eu(0)))
        );
        // 没被 guard 动过的旧报价（sink）仍然有效，重新报价 source 后可以提交。
        let retry = [
            Write::new(cells.quote(source).unwrap(), eu(67)),
            Write::new(writes[1].expected(), eu(32)),
        ];
        assert_eq!(cells.commit(&retry, EnergyAmount::ZERO, |_| true), Ok(true));
    }

    // Java: retire：“Unload/removal permanently revokes this identity; reload creates a new cell.”
    //   退役后 quote / replace 抛 "Retired storage"；commit 里遇到退役的 cell 返回 false。
    #[test]
    fn a_retired_cell_is_gone_for_good() {
        let mut cells = NetworkCells::new();
        let source = cells.create(eu(100));
        let sink = cells.create(eu(0));
        let writes = [
            Write::new(cells.quote(source).unwrap(), eu(68)),
            Write::new(cells.quote(sink).unwrap(), eu(32)),
        ];
        cells.retire(sink);
        cells.retire(sink);
        assert_eq!(cells.len(), 1);
        assert_eq!(cells.quote(sink), Err(CellError::Retired));
        assert_eq!(cells.replace(sink, eu(1)), Err(CellError::Retired));
        assert_eq!(cells.observe(sink), None);
        assert_eq!(
            cells.commit(&writes, EnergyAmount::ZERO, |_| true),
            Ok(false)
        );
        assert_eq!(cells.observe(source), Some(eu(100)));
        // 同一个槽位上重新建的 cell 是另一个身份：旧报价对它无效。
        let reloaded = cells.create(eu(0));
        assert_ne!(reloaded, sink);
        assert_eq!(
            cells.commit(&writes, EnergyAmount::ZERO, |_| true),
            Ok(false)
        );
        assert_eq!(cells.observe(reloaded), Some(eu(0)));
        // 退役的 cell 在一次事务里出现两次，和 Java 一样先报重复。
        let twice = [writes[1], writes[1]];
        assert_eq!(
            cells.commit(&twice, EnergyAmount::ZERO, |_| true),
            Err(CellError::DuplicateCell)
        );
    }

    // Java: `new Write(expected, long nextAmount)`：“An integer transfer preserves the quoted fractional remainder.”
    // Java: Write 的紧凑构造函数用 `new EnergyAmount(nextAmount, nextFraction)` 校验，负数抛 "Invalid EU balance"。
    #[test]
    fn a_whole_eu_write_keeps_the_fraction() {
        let mut cells = NetworkCells::new();
        let cell = cells.create(EnergyAmount::from_double(10.25).unwrap());
        let quote = cells.quote(cell).unwrap();
        assert_eq!((quote.amount(), quote.fraction()), (10, 1 << 50));
        let write = Write::whole(quote, 4).unwrap();
        assert_eq!(
            write.exact_next_amount(),
            EnergyAmount::from_double(4.25).unwrap()
        );
        assert_eq!(cells.commit(&[write], eu(6), |_| true), Ok(true));
        assert_eq!(
            Write::whole(quote, -1),
            Err(EnergyAmountError::InvalidBalance)
        );
    }
}
