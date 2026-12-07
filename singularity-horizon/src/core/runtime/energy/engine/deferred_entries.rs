//! 观察到的条目晚一帧发布，带上限。发布之前又变回去的改动互相抵消。不访问世界。
//! Java: core/runtime/energy/engine/DeferredEntries.java
//!
//! 引擎用它登记端点和导线：拓扑在第 `ticks` 个 tick 里观察到的条目，在第 `ticks + 1` 帧发布。
//!
//! 和 Java 的差别：`null` 值是 `None`；抛 `IllegalArgumentException` / `IllegalStateException` 的地方
//! 返回 `Err`；`advance` / `forget_if` 把结果写进调用方给的缓冲（Java 每次新建一个 `List`）；
//! 没有线程检查（靠 `&mut`）。

use std::fmt;

use super::hash::FastMap;
use crate::core::runtime::energy::topology::linked_map::LinkedMap;

/// 一条发布出去的改动。`before` / `after` 是 `None` 表示“没有”。Java: `DeferredEntries.Change`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change<K, V> {
    pub key: K,
    pub before: Option<V>,
    pub after: Option<V>,
}

/// Java: `DeferredEntries.Metrics`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    pub published: usize,
    pub pending: usize,
    /// 最后一次 `advance` 的帧号；还没有过是 -1。
    pub advanced_frame: i64,
    pub closed: bool,
    /// 0.1.11.32（线缆审计 E-1）：到上限时被留在外面的新条目数。
    pub dropped: u64,
}

/// Java 版抛出的异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferredError {
    /// "Positive entry limits required"
    InvalidLimits,
    /// "Entry queue closed"
    Closed,
    /// "Observe on the next monotonically increasing frame"
    ObserveOutOfOrder,
    /// "Advance frames once in order"
    AdvanceOutOfOrder,
}

impl fmt::Display for DeferredError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLimits => "Positive entry limits required",
            Self::Closed => "Entry queue closed",
            Self::ObserveOutOfOrder => "Observe on the next monotonically increasing frame",
            Self::AdvanceOutOfOrder => "Advance frames once in order",
        })
    }
}

impl std::error::Error for DeferredError {}

#[derive(Clone, Debug)]
struct Pending<V> {
    value: Option<V>,
    observed_frame: i64,
}

/// Java: `DeferredEntries<K, V>`
#[derive(Debug)]
pub struct DeferredEntries<K, V> {
    maximum_published: usize,
    maximum_pending: usize,
    published: FastMap<K, V>,
    pending: LinkedMap<K, Pending<V>>,
    advanced_frame: i64,
    observed_frame: i64,
    closed: bool,
    dropped: u64,
    /// `advance` 重复使用的缓冲：等着看放不放得下的新条目。
    additions: Vec<K>,
}

impl<K: Copy + Eq + std::hash::Hash, V: Clone + PartialEq> DeferredEntries<K, V> {
    /// Java: 构造函数
    pub fn new(maximum_published: usize, maximum_pending: usize) -> Result<Self, DeferredError> {
        if maximum_published == 0 || maximum_pending == 0 {
            return Err(DeferredError::InvalidLimits);
        }
        Ok(Self {
            maximum_published,
            maximum_pending,
            published: FastMap::default(),
            pending: LinkedMap::new(),
            advanced_frame: -1,
            observed_frame: -1,
            closed: false,
            dropped: 0,
            additions: Vec::new(),
        })
    }

    fn active(&self) -> Result<(), DeferredError> {
        if self.closed {
            Err(DeferredError::Closed)
        } else {
            Ok(())
        }
    }

    /// 已发布的值。
    pub fn published(&self, key: &K) -> Option<&V> {
        self.published.get(key)
    }

    /// 观察到 `key` 现在是 `value`；`None` 是观察到它没了。和上次相同的观察不重新计时。
    /// Java: `observe(frame, key, value)`
    pub fn observe(&mut self, frame: i64, key: K, value: Option<V>) -> Result<(), DeferredError> {
        self.active()?;
        if frame <= self.advanced_frame || frame < self.observed_frame || frame < 0 {
            return Err(DeferredError::ObserveOutOfOrder);
        }
        self.observed_frame = frame;
        if self.published.get(&key) == value.as_ref() {
            self.pending.remove(&key);
            return Ok(());
        }
        let queued = match self.pending.get(&key) {
            Some(old) if old.value == value => return Ok(()),
            Some(_) => true,
            None => false,
        };
        // 0.1.11.32：排队到上限时新条目被留在外面（计数）；已发布条目的移除总是收下，
        // 这样已发布的表里不会留着一个已经不在的方块。
        if !queued
            && self.pending.len() >= self.maximum_pending
            && (value.is_some() || !self.published.contains_key(&key))
        {
            self.dropped += 1;
            return Ok(());
        }
        self.pending.insert(
            key,
            Pending {
                value,
                observed_frame: frame,
            },
        );
        Ok(())
    }

    /// 发布所有在 `frame` 之前观察到的条目，改动写进 `changes`（先清空）。先是移除和更新，再是放得下
    /// 的新条目；放不下的留在外面（计数），不让整帧失败。Java: `advance(frame)`
    pub fn advance(
        &mut self,
        frame: i64,
        changes: &mut Vec<Change<K, V>>,
    ) -> Result<(), DeferredError> {
        self.active()?;
        if frame <= self.advanced_frame || frame < self.observed_frame || frame < 0 {
            return Err(DeferredError::AdvanceOutOfOrder);
        }
        changes.clear();
        self.additions.clear();
        let mut next_size = self.published.len();
        for (key, item) in self.pending.iter() {
            if item.observed_frame >= frame {
                continue;
            }
            let before = self.published.get(key);
            match (before, &item.value) {
                (None, Some(_)) => {
                    self.additions.push(*key);
                    continue;
                }
                (Some(_), None) => next_size -= 1,
                _ => {}
            }
            changes.push(Change {
                key: *key,
                before: before.cloned(),
                after: item.value.clone(),
            });
        }
        for at in 0..self.additions.len() {
            let key = self.additions[at];
            if next_size < self.maximum_published {
                let after = self.pending.get(&key).and_then(|item| item.value.clone());
                changes.push(Change {
                    key,
                    before: None,
                    after,
                });
                next_size += 1;
            } else {
                self.pending.remove(&key);
                self.dropped += 1;
            }
        }
        for change in changes.iter() {
            match &change.after {
                Some(after) => {
                    self.published.insert(change.key, after.clone());
                }
                None => {
                    self.published.remove(&change.key);
                }
            }
            self.pending.remove(&change.key);
        }
        self.advanced_frame = frame;
        Ok(())
    }

    /// 立刻撤掉所有键满足 `predicate` 的条目（区块卸载），没发布的也一起取消。已发布的那些作为
    /// “移除”追加到 `changes`。Java: `forgetIf(predicate)`
    pub fn forget_if(
        &mut self,
        mut predicate: impl FnMut(&K) -> bool,
        changes: &mut Vec<Change<K, V>>,
    ) -> Result<(), DeferredError> {
        self.active()?;
        self.published.retain(|key, value| {
            if !predicate(key) {
                return true;
            }
            changes.push(Change {
                key: *key,
                before: Some(value.clone()),
                after: None,
            });
            false
        });
        self.pending.retain(|key, _| !predicate(key));
        Ok(())
    }

    /// Java: `metrics()`
    pub fn metrics(&self) -> Metrics {
        Metrics {
            published: self.published.len(),
            pending: self.pending.len(),
            advanced_frame: self.advanced_frame,
            closed: self.closed,
            dropped: self.dropped,
        }
    }

    /// Java: `close()`
    pub fn close(&mut self) {
        self.published.clear();
        self.pending.clear();
        self.closed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(changes: &[Change<&'static str, i32>]) -> Vec<&'static str> {
        changes.iter().map(|change| change.key).collect()
    }

    // Java GameTest: Round11532GameTests.entryQueueDropsOverItsBounds 的前半：
    //   `new DeferredEntries<String, Integer>(2, 3)`；同一帧观察 a、b、c、d（d 排不进去）；`advance(1)`
    //   发布 2 条，`published == 2`、`dropped == 2`；再观察 a 的移除、b 的更新、新的 e，`advance(3)`
    //   发布 3 条，`published == 2`。
    #[test]
    fn the_entry_queue_drops_over_its_bounds() {
        let mut entries = DeferredEntries::<&str, i32>::new(2, 3).unwrap();
        let mut changes = Vec::new();
        for key in ["a", "b", "c", "d"] {
            entries.observe(0, key, Some(1)).unwrap();
        }
        entries.advance(1, &mut changes).unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(entries.metrics().published, 2);
        assert_eq!(entries.metrics().dropped, 2);

        entries.observe(2, "a", None).unwrap();
        entries.observe(2, "b", Some(2)).unwrap();
        entries.observe(2, "e", Some(1)).unwrap();
        entries.advance(3, &mut changes).unwrap();
        assert_eq!(changes.len(), 3);
        assert_eq!(entries.metrics().published, 2);
        // Java: advance 先放移除和更新，再放新条目。
        assert_eq!(keys(&changes), ["a", "b", "e"]);
        assert_eq!(
            changes[1],
            Change {
                key: "b",
                before: Some(1),
                after: Some(2)
            }
        );
        assert_eq!(entries.published(&"e"), Some(&1));
    }

    // Java: 类注释 “A transient change restored before publication cancels”；`advance` 里
    //   `observedFrame >= frame` 的条目留到下一帧；`observe` 的注释 “Equal observations do not renew the delay”。
    #[test]
    fn entries_publish_one_frame_later_and_restored_changes_cancel() {
        let mut entries = DeferredEntries::<&str, i32>::new(8, 8).unwrap();
        let mut changes = Vec::new();
        entries.observe(5, "wire", Some(7)).unwrap();
        // 同一帧不发布。
        entries.advance(5, &mut changes).unwrap();
        assert!(changes.is_empty());
        // 相同的观察不重新计时：第 6 帧照样发布。
        entries.observe(6, "wire", Some(7)).unwrap();
        entries.advance(6, &mut changes).unwrap();
        assert_eq!(keys(&changes), ["wire"]);

        // 拆掉又放回去：互相抵消，什么都不发布。
        entries.observe(7, "wire", None).unwrap();
        entries.observe(7, "wire", Some(7)).unwrap();
        assert_eq!(entries.metrics().pending, 0);
        entries.advance(8, &mut changes).unwrap();
        assert!(changes.is_empty());
        assert_eq!(entries.metrics().advanced_frame, 8);
    }

    // Java: `forgetIf` 的注释 “Immediate lifecycle revocation also cancels unpublished entries”；
    //   `observe` / `advance` 的帧号检查；`close()` 之后 "Entry queue closed"。
    #[test]
    fn forget_revokes_at_once_and_frames_must_increase() {
        let mut entries = DeferredEntries::<&str, i32>::new(8, 8).unwrap();
        let mut changes = Vec::new();
        entries.observe(0, "a", Some(1)).unwrap();
        entries.advance(1, &mut changes).unwrap();
        entries.observe(2, "b", Some(1)).unwrap();
        changes.clear();
        entries.forget_if(|_| true, &mut changes).unwrap();
        assert_eq!(
            changes,
            [Change {
                key: "a",
                before: Some(1),
                after: None
            }]
        );
        assert_eq!(
            (entries.metrics().published, entries.metrics().pending),
            (0, 0)
        );

        assert_eq!(
            entries.observe(1, "c", Some(1)),
            Err(DeferredError::ObserveOutOfOrder)
        );
        assert_eq!(
            entries.advance(1, &mut changes),
            Err(DeferredError::AdvanceOutOfOrder)
        );
        assert_eq!(
            DeferredEntries::<&str, i32>::new(0, 1).unwrap_err(),
            DeferredError::InvalidLimits
        );
        entries.close();
        assert_eq!(entries.observe(9, "c", Some(1)), Err(DeferredError::Closed));
        assert!(entries.metrics().closed);
    }
}
