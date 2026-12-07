//! 按第一次插入的顺序遍历的哈希表，对应 Java 的 `LinkedHashMap` / `LinkedHashSet`。
//!
//! `PlatformTopology` 的改动队列靠两条规则合并改动：同一个键再放一次只换值、不换位置；
//! 删掉再放才排到队尾。标准库没有这样的容器，这里用“哈希表 + 序号的有序表”拼一个。
//! 查找 O(1)，插入和删除 O(log n)。

use std::collections::BTreeMap;

use crate::core::runtime::energy::engine::hash::FastMap;

/// Java: `java.util.LinkedHashMap`（插入顺序）
#[derive(Clone, Debug)]
pub struct LinkedMap<K, V> {
    entries: FastMap<K, (u64, V)>,
    order: BTreeMap<u64, K>,
    next: u64,
}

impl<K, V> Default for LinkedMap<K, V> {
    fn default() -> Self {
        Self {
            entries: FastMap::default(),
            order: BTreeMap::new(),
            next: 0,
        }
    }
}

// 不写 `use std::hash::Hash;`：`cargo horizon-mod check` 看到它会把整个模组的 `#[derive(Hash)]`
// 当成可能不是标准库的 derive（见 PORTING.md）。
impl<K: Copy + Eq + std::hash::Hash, V> LinkedMap<K, V> {
    /// 空表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 项数。
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 没有任何项。
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Java: `containsKey`
    #[inline]
    pub fn contains_key(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// Java: `get`
    #[inline]
    pub fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|(_, value)| value)
    }

    /// 放入一项，返回原来的值。键已经在表里时只换值，位置不变。Java: `put`
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some(slot) = self.entries.get_mut(&key) {
            return Some(std::mem::replace(&mut slot.1, value));
        }
        let sequence = self.next;
        self.next += 1;
        self.entries.insert(key, (sequence, value));
        self.order.insert(sequence, key);
        None
    }

    /// Java: `get`，拿到可以改的值；位置不变。
    #[inline]
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.entries.get_mut(key).map(|(_, value)| value)
    }

    /// 按插入顺序走一遍，把 `take` 答 true 的项取出来交给 `sink`，最多取 `limit` 项；别的项原样留着。
    /// 不分配。Java: `PlatformTopology.drain` 里那段带 `iterator.remove()` 的循环
    pub fn take_in_order(
        &mut self,
        limit: usize,
        mut take: impl FnMut(&K, &V) -> bool,
        mut sink: impl FnMut(K, V),
    ) -> usize {
        let mut cursor = 0u64;
        let mut taken = 0;
        while taken < limit {
            let Some((&sequence, &key)) = self.order.range(cursor..).next() else {
                break;
            };
            cursor = sequence + 1;
            if !self
                .entries
                .get(&key)
                .is_some_and(|(_, value)| take(&key, value))
            {
                continue;
            }
            if let Some((_, value)) = self.entries.remove(&key) {
                self.order.remove(&sequence);
                sink(key, value);
                taken += 1;
            }
        }
        taken
    }

    /// Java: `remove`
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let (sequence, value) = self.entries.remove(key)?;
        self.order.remove(&sequence);
        Some(value)
    }

    /// Java: `clear`
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    /// 按插入顺序遍历键。
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.order.values()
    }

    /// 按插入顺序遍历。
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.order.values().map(|key| {
            let (_, value) = &self.entries[key];
            (key, value)
        })
    }

    /// 只留下 `keep` 答 true 的项，其余的顺序不变。Java: `entrySet().removeIf(…)`（条件取反）
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let order = &mut self.order;
        self.entries.retain(|key, (sequence, value)| {
            let kept = keep(key, value);
            if !kept {
                order.remove(sequence);
            }
            kept
        });
    }

    /// 按插入顺序取走所有项。
    pub fn drain_in_order(&mut self) -> impl Iterator<Item = (K, V)> + '_ {
        let entries = &mut self.entries;
        std::mem::take(&mut self.order)
            .into_values()
            .filter_map(move |key| entries.remove(&key).map(|(_, value)| (key, value)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(map: &LinkedMap<u32, &'static str>) -> Vec<u32> {
        map.keys().copied().collect()
    }

    // Java: java.util.LinkedHashMap 的文档：“insertion order is not affected if a key is re-inserted”。
    //   PlatformTopology 类注释依赖它：“A new change for the same key replaces the queued change and
    //   keeps its place in the queue order.”
    #[test]
    fn a_replaced_entry_keeps_its_place() {
        let mut map = LinkedMap::new();
        assert_eq!(map.insert(3, "a"), None);
        assert_eq!(map.insert(1, "b"), None);
        assert_eq!(map.insert(2, "c"), None);
        assert_eq!(map.insert(1, "d"), Some("b"));
        assert_eq!(keys(&map), [3, 1, 2]);
        assert_eq!(map.get(&1), Some(&"d"));
        assert_eq!(map.len(), 3);
    }

    // Java: LinkedHashMap：删掉再放的键排到最后。
    #[test]
    fn a_removed_entry_goes_to_the_end_when_put_again() {
        let mut map = LinkedMap::new();
        map.insert(3, "a");
        map.insert(1, "b");
        map.insert(2, "c");
        assert_eq!(map.remove(&3), Some("a"));
        assert_eq!(map.remove(&3), None);
        map.insert(3, "e");
        assert_eq!(keys(&map), [1, 2, 3]);
        assert!(map.contains_key(&3));
    }

    // Java: PlatformTopology.drain：按队列顺序取，取够额度就停；没被选中的（别的维度的改动）留在原位。
    #[test]
    fn take_in_order_stops_at_the_limit_and_skips_the_rest() {
        let mut map = LinkedMap::new();
        for key in [7u32, 2, 9, 4, 6] {
            map.insert(key, "x");
        }
        let mut taken = Vec::new();
        let count = map.take_in_order(2, |key, _| key % 2 == 0, |key, _| taken.push(key));
        assert_eq!((count, taken.as_slice()), (2, &[2u32, 4][..]));
        assert_eq!(keys(&map), [7, 9, 6]);
        *map.get_mut(&9).unwrap() = "y";
        assert_eq!(map.get(&9), Some(&"y"));
        assert_eq!(map.take_in_order(8, |_, _| true, |_, _| {}), 3);
        assert!(map.is_empty());
    }

    // Java: `entrySet().removeIf` 不改变剩下的项的顺序。
    #[test]
    fn retain_and_drain_keep_the_order() {
        let mut map = LinkedMap::new();
        for key in [5u32, 4, 3, 2, 1] {
            map.insert(key, "x");
        }
        map.retain(|key, _| key % 2 == 1);
        assert_eq!(keys(&map), [5, 3, 1]);
        let pairs: Vec<(u32, &str)> = map.iter().map(|(key, value)| (*key, *value)).collect();
        assert_eq!(pairs, [(5, "x"), (3, "x"), (1, "x")]);
        let drained: Vec<u32> = map.drain_in_order().map(|(key, _)| key).collect();
        assert_eq!(drained, [5, 3, 1]);
        assert!(map.is_empty());
        map.clear();
        assert_eq!(map.len(), 0);
    }
}
