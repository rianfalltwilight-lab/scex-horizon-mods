//! 只读的路由代价表：从一个源入口到每个接收方接触点的损耗。
//! Java: core/runtime/energy/engine/RouteCosts.java
//!
//! Java 接口有 `reaches` 和 `lossMilliTo` 两个方法，后者对不可达的接触点抛异常。这里合成一个返回
//! `Option` 的方法：`None` 就是不可达。公平分配的选路循环对每个（源、接收方）只查一次，
//! 不必像 Java 那样先 `reaches` 再 `lossMilliTo` 解析两遍。

/// Java: `RouteCosts`
pub trait RouteCosts {
    /// 到 `receiver_contact` 的路径损耗（milli-EU / 包）；不可达时为 `None`。
    /// Java: `reaches(receiverContact)` + `lossMilliTo(receiverContact)`
    fn loss_milli_to(&self, receiver_contact: i32) -> Option<i64>;

    /// Java: `reaches(receiverContact)`
    #[inline]
    fn reaches(&self, receiver_contact: i32) -> bool {
        self.loss_milli_to(receiver_contact).is_some()
    }

    /// Java: `wholeLossTo(receiverContact)` = `lossMilliTo / 1000`
    #[inline]
    fn whole_loss_to(&self, receiver_contact: i32) -> Option<i64> {
        self.loss_milli_to(receiver_contact)
            .map(|milli| milli / 1000)
    }
}

impl<T: RouteCosts + ?Sized> RouteCosts for &T {
    #[inline]
    fn loss_milli_to(&self, receiver_contact: i32) -> Option<i64> {
        (**self).loss_milli_to(receiver_contact)
    }
}

/// 一行损耗表：下标是接收方接触点，`-1` 表示不可达。
/// Java: core/runtime/energy/IndependentSiEnergy.java domains 里的匿名 `RouteCosts`
/// （`losses[contact] >= 0` 才可达，`-1` 见 `NativeRoutePlan.record`）。
#[derive(Clone, Copy, Debug)]
pub struct LossRow<'a>(pub &'a [i64]);

impl LossRow<'_> {
    /// 不可达的标记。
    pub const UNREACHABLE: i64 = -1;
}

impl RouteCosts for LossRow<'_> {
    #[inline]
    fn loss_milli_to(&self, receiver_contact: i32) -> Option<i64> {
        let loss = *self.0.get(usize::try_from(receiver_contact).ok()?)?;
        (loss >= 0).then_some(loss)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: IndependentSiEnergy.domains 的匿名 RouteCosts：`reaches` = `losses[contact] >= 0`。
    // Java: RouteCosts.wholeLossTo = `lossMilliTo(contact) / 1000`（整数除法）。
    #[test]
    fn loss_row_follows_the_engine_table() {
        let row = LossRow(&[0, 2400, -1, 999]);
        assert_eq!(row.loss_milli_to(0), Some(0));
        assert_eq!(row.loss_milli_to(1), Some(2400));
        assert!(!row.reaches(2));
        assert_eq!(row.whole_loss_to(1), Some(2));
        assert_eq!(row.whole_loss_to(3), Some(0));
        assert_eq!(row.whole_loss_to(2), None);
        // 越界的接触点：Java 抛 ArrayIndexOutOfBoundsException，这里按不可达处理。
        assert_eq!(row.loss_milli_to(4), None);
        assert_eq!(row.loss_milli_to(-1), None);
    }
}
