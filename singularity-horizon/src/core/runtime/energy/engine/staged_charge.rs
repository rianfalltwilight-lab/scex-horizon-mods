//! 给物品充电的“先在副本上试”：在脱离原物品的副本上充，算出要扣来源多少；
//! 真正扣来源、换槽位由调用方在服务端线程上重新核对后再做。
//! Java: core/runtime/energy/engine/StagedCharge.java
//!
//! 调用方（Java）：`SolarItemCharging`（太阳能头盔等给物品充电），属于物品充电，跟对应物品走。
//!
//! 和 Java 的差别：Java 要求 `copy` 返回一个不同的对象（`null` 或同一个对象时抛
//! `IllegalArgumentException("A detached item copy is required")`）。Rust 的 `copy` 按值返回，
//! 总是脱离原物品的，所以没有这个错误。

/// 电池物品的适配器。Java: `StagedCharge.Battery<T>`
pub trait Battery {
    /// 物品（例如物品堆）。
    type Item;
    /// 脱离原物品的副本。
    fn copy(&self, item: &Self::Item) -> Self::Item;
    /// 现有电量。
    fn stored(&self, item: &Self::Item) -> i64;
    /// 容量。
    fn capacity(&self, item: &Self::Item) -> i64;
    /// 每次最多充多少。
    fn rate(&self, item: &Self::Item) -> i64;
    /// 充进 `offer`，返回实际收下的量。
    fn charge(&self, item: &mut Self::Item, offer: i64) -> i64;
}

/// 充好电的副本和要从来源扣的量。Java: `StagedCharge.Prepared<T>`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared<T> {
    /// 充过电的副本。
    pub item: T,
    /// 要从来源扣的能量。
    pub debit: i64,
}

/// 在副本上试充。来源没电、物品满了、适配器给出前后矛盾的数（多收、电量没按收下的量变、容量变了）
/// 时返回 `None`，这时什么都不扣、什么都不换。
/// Java: `StagedCharge.prepare(original, available, sourceLimit, api)`
pub fn prepare<B: Battery>(
    original: &B::Item,
    available: i64,
    source_limit: i64,
    api: &B,
) -> Option<Prepared<B::Item>> {
    if available <= 0 || source_limit <= 0 {
        return None;
    }
    let mut copy = api.copy(original);
    let before = api.stored(&copy);
    let capacity = api.capacity(&copy);
    let rate = api.rate(&copy);
    if before < 0 || capacity <= before || rate <= 0 {
        return None;
    }
    let offer = available.min(source_limit).min(rate.min(capacity - before));
    let accepted = api.charge(&mut copy, offer);
    let after = api.stored(&copy);
    // Java 注释：拒绝说谎或前后矛盾的适配器，不扣、不发布任何东西。
    if accepted <= 0
        || accepted > offer
        || after < before
        || after > capacity
        || after - before != accepted
        || api.capacity(&copy) != capacity
    {
        return None;
    }
    Some(Prepared {
        item: copy,
        debit: accepted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // 没有直接调用这个类的 GameTest；期望值按 Java 源码手算。

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Cell {
        stored: i64,
        capacity: i64,
    }

    /// 正常的电池：每次最多充 `rate`。`lie` 改变 `charge` 的行为来模拟坏适配器。
    struct Api {
        rate: i64,
        lie: Lie,
    }

    #[derive(Clone, Copy)]
    enum Lie {
        None,
        /// 说收下了 offer + 1
        OverReport,
        /// 说收下了，但电量没变
        NoChange,
        /// 充电时容量变了
        Grow,
    }

    impl Battery for Api {
        type Item = Cell;
        fn copy(&self, item: &Cell) -> Cell {
            item.clone()
        }
        fn stored(&self, item: &Cell) -> i64 {
            item.stored
        }
        fn capacity(&self, item: &Cell) -> i64 {
            item.capacity
        }
        fn rate(&self, _: &Cell) -> i64 {
            self.rate
        }
        fn charge(&self, item: &mut Cell, offer: i64) -> i64 {
            let accepted = offer.min(item.capacity - item.stored);
            match self.lie {
                Lie::None => {
                    item.stored += accepted;
                    accepted
                }
                Lie::OverReport => {
                    item.stored += accepted;
                    accepted + 1
                }
                Lie::NoChange => accepted,
                Lie::Grow => {
                    item.stored += accepted;
                    item.capacity += 1;
                    accepted
                }
            }
        }
    }

    fn api(rate: i64) -> Api {
        Api {
            rate,
            lie: Lie::None,
        }
    }

    // Java: offer = min(min(available, sourceLimit), min(rate, capacity − before))；原物品不变。
    #[test]
    fn the_copy_takes_the_smallest_offer_and_the_original_is_untouched() {
        let original = Cell {
            stored: 100,
            capacity: 1000,
        };
        let prepared = prepare(&original, 500, 300, &api(128)).unwrap();
        assert_eq!(prepared.debit, 128);
        assert_eq!(prepared.item.stored, 228);
        assert_eq!(original.stored, 100);
        assert_eq!(prepare(&original, 50, 300, &api(128)).unwrap().debit, 50);
        assert_eq!(prepare(&original, 500, 20, &api(128)).unwrap().debit, 20);
        let nearly_full = Cell {
            stored: 990,
            capacity: 1000,
        };
        assert_eq!(
            prepare(&nearly_full, 500, 300, &api(128)).unwrap().debit,
            10
        );
    }

    // Java: available ≤ 0、sourceLimit ≤ 0、before < 0、已满、rate ≤ 0 时 `Optional.empty()`。
    #[test]
    fn nothing_is_prepared_without_source_room_or_rate() {
        let cell = Cell {
            stored: 0,
            capacity: 10,
        };
        assert_eq!(prepare(&cell, 0, 5, &api(5)), None);
        assert_eq!(prepare(&cell, 5, 0, &api(5)), None);
        assert_eq!(prepare(&cell, 5, 5, &api(0)), None);
        let full = Cell {
            stored: 10,
            capacity: 10,
        };
        assert_eq!(prepare(&full, 5, 5, &api(5)), None);
        let negative = Cell {
            stored: -1,
            capacity: 10,
        };
        assert_eq!(prepare(&negative, 5, 5, &api(5)), None);
    }

    // Java: "Reject lying or inconsistent adapters without debiting/publishing anything."
    #[test]
    fn a_lying_adapter_is_rejected() {
        let cell = Cell {
            stored: 0,
            capacity: 100,
        };
        for lie in [Lie::OverReport, Lie::NoChange, Lie::Grow] {
            assert_eq!(prepare(&cell, 50, 50, &Api { rate: 50, lie }), None);
        }
    }
}
