//! 按插入顺序排的接触点表，带一条独立的、每次限量的维护轮转。
//! Java: core/runtime/energy/engine/BoundedContactIndex.java
//!
//! Java 里 `IndependentSiEnergy` 用它记外来 FE 方块（别的模组的能量方块）的接触点；外来 FE 那一块
//! （`EnergyCompatibility`、`grid/FECompatTile`）还没搬，这个容器先搬，到时直接用。
//!
//! 和 Java 的差别：
//! - Java 用“登记对象的身份”区分“删了又加回同一个键”；这里每次登记给一个递增的编号
//!   （[`Contact::id`]），`is_current` 比编号。
//! - Java 的 `maintain` 防重入（`maintaining` 标志）、回调抛异常时那一项留在轮转里。Rust 的回调拿不到
//!   `&mut self`，重入在编译期就不可能；回调 panic 时整个表随之失效，不再模拟“留在轮转里”。
//! - 键要 `Copy`（Java 的键是适配器对象；Rust 这边会是位置之类的小值）。

use crate::core::runtime::energy::topology::linked_map::LinkedMap;

/// 一次登记。快照里的项在这次登记被删掉之前一直算“当前”。Java: `Map.Entry<K, V>`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact<K, V> {
    /// 键。
    pub key: K,
    /// 值。
    pub value: V,
    /// 登记编号：同一个键删了又加回，编号不同。
    pub id: u64,
}

/// Java 抛 `IllegalArgumentException` 的情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactIndexError {
    /// Java: `"Positive contact capacity required"`
    PositiveCapacityRequired,
}

/// Java: `BoundedContactIndex<K, V>`
#[derive(Debug)]
pub struct BoundedContactIndex<K, V> {
    capacity: usize,
    contacts: LinkedMap<K, Contact<K, V>>,
    /// 维护轮转：键 → 登记编号，队首是下一个要检查的。
    maintenance: LinkedMap<K, u64>,
    snapshot: Vec<Contact<K, V>>,
    dirty: bool,
    next_id: u64,
}

impl<K: Copy + Eq + std::hash::Hash, V: Clone> BoundedContactIndex<K, V> {
    /// 最多 `capacity` 个接触点。Java: 构造函数（`capacity <= 0` 抛异常）
    pub fn new(capacity: usize) -> Result<Self, ContactIndexError> {
        if capacity == 0 {
            return Err(ContactIndexError::PositiveCapacityRequired);
        }
        Ok(Self {
            capacity,
            contacts: LinkedMap::new(),
            maintenance: LinkedMap::new(),
            snapshot: Vec::new(),
            dirty: false,
            next_id: 0,
        })
    }

    /// Java: `size()`
    #[inline]
    pub fn len(&self) -> usize {
        self.contacts.len()
    }

    /// Java: `isEmpty()`
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.contacts.is_empty()
    }

    /// Java: `containsKey(key)`
    #[inline]
    pub fn contains_key(&self, key: &K) -> bool {
        self.contacts.contains_key(key)
    }

    /// 这个键登记的值。Java: `get(key)`（0.1.10.39 加的）
    #[inline]
    pub fn get(&self, key: &K) -> Option<&V> {
        self.contacts.get(key).map(|contact| &contact.value)
    }

    /// 快照里的这一项还是不是当前的登记（没被删掉、也没被删了再加）。Java: `isCurrent(entry)`
    #[inline]
    pub fn is_current(&self, contact: &Contact<K, V>) -> bool {
        self.contacts
            .get(&contact.key)
            .is_some_and(|current| current.id == contact.id)
    }

    /// 键不在表里、表也没满时登记，返回 true。已有的接触点位置不变；满了不挤掉任何现有的接触点。
    /// Java: `putIfAbsent(key, value)`
    pub fn put_if_absent(&mut self, key: K, value: V) -> bool {
        if self.contacts.contains_key(&key) || self.contacts.len() == self.capacity {
            return false;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.contacts.insert(key, Contact { key, value, id });
        self.maintenance.insert(key, id);
        self.dirty = true;
        true
    }

    /// 删掉 `removed` 答 true 的键。Java: `removeIf(removed)`
    pub fn remove_if(&mut self, mut removed: impl FnMut(&K) -> bool) {
        let maintenance = &mut self.maintenance;
        let mut changed = false;
        self.contacts.retain(|key, _| {
            if removed(key) {
                maintenance.remove(key);
                changed = true;
                false
            } else {
                true
            }
        });
        self.dirty |= changed;
    }

    /// 按插入顺序的快照。表没变时不重建（不分配）。Java: `snapshot()`
    pub fn snapshot(&mut self) -> &[Contact<K, V>] {
        if self.dirty {
            self.snapshot.clear();
            self.snapshot
                .extend(self.contacts.iter().map(|(_, contact)| contact.clone()));
            self.dirty = false;
        }
        &self.snapshot
    }

    /// 按轮转顺序最多检查 `limit` 个接触点：`keep` 答 true 的排回队尾，答 false 的删掉。
    /// 返回检查了几个。Java: `maintain(limit, keep)`（`limit < 0` 抛异常；`usize` 不会是负数）
    pub fn maintain(&mut self, limit: usize, mut keep: impl FnMut(&K, &V) -> bool) -> usize {
        let count = limit.min(self.maintenance.len());
        let mut checked = 0;
        while checked < count {
            let mut polled = None;
            self.maintenance
                .take_in_order(1, |_, _| true, |key, id| polled = Some((key, id)));
            let Some((key, id)) = polled else {
                break;
            };
            checked += 1;
            let Some(contact) = self.contacts.get(&key) else {
                continue;
            };
            if contact.id != id {
                continue;
            }
            if keep(&key, &contact.value) {
                self.maintenance.insert(key, id);
            } else {
                self.contacts.remove(&key);
                self.dirty = true;
            }
        }
        checked
    }

    /// Java: `clear()`
    pub fn clear(&mut self) {
        self.contacts.clear();
        self.maintenance.clear();
        self.snapshot.clear();
        self.dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 没有直接调用这个类的 GameTest；期望值按 Java 源码和类注释手算。

    fn keys(index: &mut BoundedContactIndex<u32, &'static str>) -> Vec<u32> {
        index.snapshot().iter().map(|contact| contact.key).collect()
    }

    // Java: 构造函数 "Positive contact capacity required"；putIfAbsent："Existing contacts retain their
    //   position; capacity pressure never evicts a live contact."
    #[test]
    fn a_full_index_refuses_new_contacts_and_keeps_the_old_ones() {
        assert_eq!(
            BoundedContactIndex::<u32, ()>::new(0).err(),
            Some(ContactIndexError::PositiveCapacityRequired)
        );
        let mut index = BoundedContactIndex::new(2).unwrap();
        assert!(index.put_if_absent(5, "a"));
        assert!(!index.put_if_absent(5, "b"));
        assert!(index.put_if_absent(3, "c"));
        assert!(!index.put_if_absent(9, "d"));
        assert_eq!(keys(&mut index), [5, 3]);
        assert_eq!(index.get(&5), Some(&"a"));
        assert_eq!(index.len(), 2);
        assert!(index.contains_key(&3));
        assert!(!index.contains_key(&9));
    }

    // Java: isCurrent："A snapshot entry is current only until that exact registration is removed."；
    //   putIfAbsent："Every admission has its own identity, even for the same key/value."
    #[test]
    fn a_re_added_contact_is_a_new_registration() {
        let mut index = BoundedContactIndex::new(4).unwrap();
        index.put_if_absent(1, "x");
        let old = index.snapshot()[0].clone();
        assert!(index.is_current(&old));
        index.remove_if(|key| *key == 1);
        assert!(!index.is_current(&old));
        index.put_if_absent(1, "x");
        assert!(!index.is_current(&old));
        let new = index.snapshot()[0].clone();
        assert!(index.is_current(&new));
        assert_eq!((new.key, new.value), (old.key, old.value));
    }

    // Java: removeIf 不改剩下的顺序；snapshot 只在变了以后重建。
    #[test]
    fn remove_if_keeps_the_order_of_the_rest() {
        let mut index = BoundedContactIndex::new(8).unwrap();
        for key in [4u32, 7, 2, 9] {
            index.put_if_absent(key, "v");
        }
        let before = index.snapshot().as_ptr();
        assert_eq!(index.snapshot().as_ptr(), before);
        index.remove_if(|key| key % 2 == 0);
        assert_eq!(keys(&mut index), [7, 9]);
        index.remove_if(|_| false);
        assert_eq!(keys(&mut index), [7, 9]);
    }

    // Java: maintain："Check at most limit contacts in rotation"；留下的排回队尾，答 false 的删掉；
    //   `count = min(limit, maintenance.size())`。
    #[test]
    fn maintenance_rotates_and_drops_what_is_not_kept() {
        let mut index = BoundedContactIndex::new(8).unwrap();
        for key in [1u32, 2, 3, 4] {
            index.put_if_absent(key, "v");
        }
        let mut seen = Vec::new();
        assert_eq!(
            index.maintain(2, |key, _| {
                seen.push(*key);
                true
            }),
            2
        );
        assert_eq!(seen, [1, 2]);
        // 轮转接着从 3 开始；4 被删掉。
        seen.clear();
        assert_eq!(
            index.maintain(3, |key, _| {
                seen.push(*key);
                *key != 4
            }),
            3
        );
        assert_eq!(seen, [3, 4, 1]);
        assert_eq!(keys(&mut index), [1, 2, 3]);
        // limit 超过表的大小时每个只查一次。
        seen.clear();
        assert_eq!(
            index.maintain(10, |key, _| {
                seen.push(*key);
                true
            }),
            3
        );
        assert_eq!(seen, [2, 3, 1]);
        assert_eq!(index.maintain(0, |_, _| true), 0);
    }

    // Java: removeIf 也把键从维护轮转里拿掉；clear 清空一切。
    #[test]
    fn removed_contacts_leave_the_rotation_and_clear_empties_everything() {
        let mut index = BoundedContactIndex::new(8).unwrap();
        for key in [1u32, 2, 3] {
            index.put_if_absent(key, "v");
        }
        index.remove_if(|key| *key == 1);
        let mut seen = Vec::new();
        index.maintain(10, |key, _| {
            seen.push(*key);
            true
        });
        assert_eq!(seen, [2, 3]);
        index.clear();
        assert!(index.is_empty());
        assert!(index.snapshot().is_empty());
        assert_eq!(index.maintain(10, |_, _| true), 0);
        assert!(index.put_if_absent(1, "again"));
    }
}
