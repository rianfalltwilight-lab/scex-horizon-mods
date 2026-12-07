//! 用焦耳计量的能量视图在两次输送之间留下的、不足 1 EU 的焦耳（0.1.11.1）。
//! Java: core/runtime/energy/engine/JouleSavings.java
//!
//! SI 的储能按整 EU 进出；焦耳视图每 EU 换 `unit` J。
//! - 放入：焦耳先并进零头；零头里够整 EU 的部分进储能，剩下的（`< unit`）留着。储能收的 EU 比给的少时，
//!   只有它收下的那些 EU 对应的焦耳算被接受。
//! - 取出：先用零头付；不够的从储能按整 EU 取（向上取整），多取出来的焦耳留作零头。
//!
//! 零头恒小于 1 EU（`0 <= saved < unit`）。换算比例变了就丢掉零头（[`JouleSavings::dropped`] 记数）。
//! 不进存档。Java 抛异常的地方返回 [`JouleError`]。

use std::fmt;

/// Java 版抛出的异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JouleError {
    /// Java: `IllegalStateException("Invalid EU transfer receipt")`：`mover` 报的量为负或比请求的多。
    InvalidReceipt,
    /// Java: `ratio` 里 `Math.addExact(dropped, saved)` 的 `ArithmeticException`。
    Overflow,
}

impl fmt::Display for JouleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidReceipt => "Invalid EU transfer receipt",
            Self::Overflow => "long overflow",
        })
    }
}

impl std::error::Error for JouleError {}

/// Java: `JouleSavings`。`mover(amount, simulate)` 把整 EU 放进或取出储能，返回实际移动的 EU（`0..=amount`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JouleSavings {
    unit: i64,
    saved: i64,
    dropped: i64,
}

impl JouleSavings {
    pub const fn new() -> Self {
        Self {
            unit: 0,
            saved: 0,
            dropped: 0,
        }
    }

    /// 留着的焦耳（`0 <= saved < unit`）。Java: `saved()`
    #[inline]
    pub const fn saved(&self) -> i64 {
        self.saved
    }

    /// 零头的换算比例（J / EU）；第一次输送之前是 0。Java: `unit()`
    #[inline]
    pub const fn unit(&self) -> i64 {
        self.unit
    }

    /// 因为比例变化丢掉的焦耳。Java: `dropped()`
    #[inline]
    pub const fn dropped(&self) -> i64 {
        self.dropped
    }

    fn ratio(&mut self, next: i64) -> Result<(), JouleError> {
        if next == self.unit {
            return Ok(());
        }
        self.dropped = self
            .dropped
            .checked_add(self.saved)
            .ok_or(JouleError::Overflow)?;
        self.saved = 0;
        self.unit = next;
        Ok(())
    }

    /// 按每 EU `unit` J 放入最多 `joules` J，返回**没被接受**的焦耳（`0..=joules`）。
    /// Java: `insert(joules, unit, simulate, mover)`
    pub fn insert(
        &mut self,
        joules: i64,
        unit: i64,
        simulate: bool,
        mut mover: impl FnMut(i64, bool) -> i64,
    ) -> Result<i64, JouleError> {
        if joules <= 0 {
            return Ok(0);
        }
        if unit <= 0 {
            return Ok(joules);
        }
        if !simulate {
            self.ratio(unit)?;
        }
        let held = if unit == self.unit { self.saved } else { 0 };
        let offered = joules.min(i64::MAX - held);
        let total = held + offered;
        let (eu, rest) = (total / unit, total % unit);
        let moved = if eu == 0 { 0 } else { mover(eu, simulate) };
        if moved < 0 || moved > eu {
            return Err(JouleError::InvalidReceipt);
        }
        if moved == eu {
            if !simulate {
                self.saved = rest;
            }
            return Ok(joules - offered);
        }
        // 储能满了：只算它收下的 EU 对应的焦耳（零头先进去），不留新的零头。
        let taken = moved * unit;
        let accepted = (taken - held).max(0);
        if !simulate {
            self.saved = (held - taken).max(0);
        }
        Ok(joules - accepted)
    }

    /// 按每 EU `unit` J 取出最多 `joules` J，返回**给出**的焦耳（`0..=joules`）。
    /// Java: `extract(joules, unit, simulate, mover)`
    pub fn extract(
        &mut self,
        joules: i64,
        unit: i64,
        simulate: bool,
        mut mover: impl FnMut(i64, bool) -> i64,
    ) -> Result<i64, JouleError> {
        if joules <= 0 || unit <= 0 {
            return Ok(0);
        }
        if !simulate {
            self.ratio(unit)?;
        }
        let held = if unit == self.unit { self.saved } else { 0 };
        let from_saved = held.min(joules);
        let need = joules - from_saved;
        let eu = need / unit + if need % unit == 0 { 0 } else { 1 };
        let moved = if eu == 0 { 0 } else { mover(eu, simulate) };
        if moved < 0 || moved > eu {
            return Err(JouleError::InvalidReceipt);
        }
        let moved_j = if moved > i64::MAX / unit {
            i64::MAX
        } else {
            moved * unit
        };
        let from_storage = need.min(moved_j);
        if !simulate {
            self.saved = held - from_saved + (moved_j - from_storage);
        }
        Ok(from_saved + from_storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一份整 EU 的储能，容量有限。
    struct Tank {
        stored: i64,
        capacity: i64,
    }

    impl Tank {
        fn fill(&mut self) -> impl FnMut(i64, bool) -> i64 + '_ {
            move |amount, simulate| {
                let moved = amount.min(self.capacity - self.stored);
                if !simulate {
                    self.stored += moved;
                }
                moved
            }
        }

        fn drain(&mut self) -> impl FnMut(i64, bool) -> i64 + '_ {
            move |amount, simulate| {
                let moved = amount.min(self.stored);
                if !simulate {
                    self.stored -= moved;
                }
                moved
            }
        }
    }

    // 这个类没有直接的 GameTest。期望值按 Java 源码（JouleSavings.insert / extract）和类注释手算，
    // 换算比例用 10 J / EU。

    // Java: 类注释“Until 0.1.11.0 ... an insert of less than one EU was refused ... Now: the Joules join the
    //   savings; every whole EU of the savings goes into the storage, the rest (< unit) stays saved.”
    //   每次放 4 J：4 → 存 4；8 → 存 8；12 → 进 1 EU，存 2。全部被接受（返回 0）。
    #[test]
    fn a_small_steady_flow_arrives() {
        let mut tank = Tank {
            stored: 0,
            capacity: 100,
        };
        let mut savings = JouleSavings::new();
        assert_eq!(savings.insert(4, 10, false, tank.fill()), Ok(0));
        assert_eq!((savings.saved(), tank.stored), (4, 0));
        assert_eq!(savings.insert(4, 10, false, tank.fill()), Ok(0));
        assert_eq!((savings.saved(), tank.stored), (8, 0));
        assert_eq!(savings.insert(4, 10, false, tank.fill()), Ok(0));
        assert_eq!((savings.saved(), tank.stored), (2, 1));
        assert_eq!(savings.unit(), 10);
    }

    // Java: insert 的 `moved < eu` 分支：`taken = moved * unit; accepted = max(0, taken - held);
    //   saved = max(0, held - taken)`。储能只剩 1 EU 的空间、零头 2 J、放 35 J：
    //   total 37 → 3 EU，收 1 EU = 10 J，其中 2 J 是零头 → 接受 8 J，退回 27 J，零头清零。
    #[test]
    fn a_full_storage_accepts_only_the_joules_of_the_eu_it_took() {
        let mut tank = Tank {
            stored: 99,
            capacity: 100,
        };
        let mut savings = JouleSavings::new();
        assert_eq!(savings.insert(2, 10, false, tank.fill()), Ok(0));
        assert_eq!(savings.insert(35, 10, false, tank.fill()), Ok(27));
        assert_eq!((savings.saved(), tank.stored), (0, 100));
        // 满了以后：35 J → 3 EU，收 0 → 全部退回。
        assert_eq!(savings.insert(35, 10, false, tank.fill()), Ok(35));
        // 不足 1 EU 的仍然能进零头（eu == 0，不问储能）。
        assert_eq!(savings.insert(9, 10, false, tank.fill()), Ok(0));
        assert_eq!(savings.saved(), 9);
    }

    // Java: extract：“the savings pay first; the rest is taken from the storage in whole EU (rounded up), and
    //   the Joules of that EU beyond the request stay saved.”
    //   零头 2 J、储能 5 EU、取 25 J：零头付 2，还差 23 → 3 EU = 30 J，给 23，多出的 7 J 留作零头。
    #[test]
    fn extraction_pays_from_savings_first_and_keeps_the_change() {
        let mut tank = Tank {
            stored: 5,
            capacity: 100,
        };
        let mut savings = JouleSavings::new();
        assert_eq!(savings.insert(2, 10, false, |_, _| 0), Ok(0));
        assert_eq!(savings.extract(25, 10, false, tank.drain()), Ok(25));
        assert_eq!((savings.saved(), tank.stored), (7, 2));
        // 储能不够：零头 7 + 2 EU = 27 J，要 100 J 只给 27。
        assert_eq!(savings.extract(100, 10, false, tank.drain()), Ok(27));
        assert_eq!((savings.saved(), tank.stored), (0, 0));
    }

    // Java: `if (!simulate) ratio(unit)` 和每个 `if (!simulate) saved = …`：模拟不改零头、不改比例，
    //   返回值和真做一样。
    #[test]
    fn simulation_changes_nothing() {
        let mut tank = Tank {
            stored: 5,
            capacity: 100,
        };
        let mut savings = JouleSavings::new();
        assert_eq!(savings.insert(14, 10, true, tank.fill()), Ok(0));
        assert_eq!((savings.saved(), savings.unit(), tank.stored), (0, 0, 5));
        assert_eq!(savings.extract(14, 10, true, tank.drain()), Ok(14));
        assert_eq!((savings.saved(), savings.unit(), tank.stored), (0, 0, 5));
    }

    // Java: ratio()：“A new ratio drops them ... dropped() counts the Joules”。
    //   模拟时比例不同则当零头是 0（`held = unit == this.unit ? saved : 0`）。
    #[test]
    fn a_new_ratio_drops_the_savings() {
        let mut savings = JouleSavings::new();
        assert_eq!(savings.insert(7, 10, false, |_, _| 0), Ok(0));
        // 模拟：按 4 J/EU 放 3 J，零头按 0 算 → 不够 1 EU，全部接受，什么都不变。
        assert_eq!(savings.insert(3, 4, true, |_, _| 0), Ok(0));
        assert_eq!((savings.saved(), savings.dropped()), (7, 0));
        assert_eq!(savings.insert(3, 4, false, |_, _| 0), Ok(0));
        assert_eq!(
            (savings.saved(), savings.unit(), savings.dropped()),
            (3, 4, 7)
        );
    }

    // Java: insert / extract 开头的检查和 "Invalid EU transfer receipt"。
    #[test]
    fn edge_cases_follow_java() {
        let mut savings = JouleSavings::new();
        assert_eq!(savings.insert(0, 10, false, |_, _| 0), Ok(0));
        assert_eq!(savings.insert(-3, 10, false, |_, _| 0), Ok(0));
        assert_eq!(savings.insert(25, 0, false, |_, _| 0), Ok(25));
        assert_eq!(savings.extract(25, 0, false, |_, _| 0), Ok(0));
        assert_eq!(savings.extract(0, 10, false, |_, _| 0), Ok(0));
        assert_eq!(
            savings.insert(25, 10, false, |amount, _| amount + 1),
            Err(JouleError::InvalidReceipt)
        );
        assert_eq!(
            savings.extract(25, 10, false, |_, _| -1),
            Err(JouleError::InvalidReceipt)
        );
        assert_eq!(
            JouleError::InvalidReceipt.to_string(),
            "Invalid EU transfer receipt"
        );
        // Java: extract 的 `moved > Long.MAX_VALUE / unit ? Long.MAX_VALUE : moved * unit`：不溢出。
        let mut big = JouleSavings::new();
        assert_eq!(
            big.extract(i64::MAX, 1 << 40, true, |amount, _| amount),
            Ok(i64::MAX)
        );
    }
}
