//! 电池电量：数据组件 `mio_icif:battery_energy` 的值。
//! Java: core/api/item/BatteryEnergy.java（`record BatteryEnergy(long energy, long maxEnergy)`）
//!
//! 存档里是一个 compound：`{energy: long, maxEnergy: long}`。键名和类型必须和 Java 版相同，
//! 1.21.1 的旧存档里的电池才能原样读出来。

use mod_api::{Compound, Tag};

use crate::core::platform::nbt;

/// 组件里存电量的键。
// Java: core/api/item/BatteryEnergy.java CODEC `Codec.LONG.fieldOf("energy")`
pub const NBT_ENERGY: &str = "energy";

/// 组件里存容量的键（注意是驼峰写法）。
// Java: core/api/item/BatteryEnergy.java CODEC `Codec.LONG.fieldOf("maxEnergy")`
pub const NBT_MAX_ENERGY: &str = "maxEnergy";

/// 一块电池的电量和容量，单位 EU。Java: `BatteryEnergy`
///
/// 和 Java 的 record 一样不检查取值；夹到 `0..=max_energy` 是电池基类
/// （`core/prefab/item`）的事。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BatteryEnergy {
    /// Java: `energy()`
    pub energy: i64,
    /// Java: `maxEnergy()`
    pub max_energy: i64,
}

impl BatteryEnergy {
    /// Java: `new BatteryEnergy(energy, maxEnergy)`
    #[inline]
    pub const fn new(energy: i64, max_energy: i64) -> Self {
        Self { energy, max_energy }
    }

    /// 写成组件的 NBT。Java: `BatteryEnergy.CODEC` 的编码（两个 long）。
    pub fn to_tag(self) -> Tag {
        let mut value = Compound::new();
        value.insert(NBT_ENERGY.into(), Tag::Long(self.energy));
        value.insert(NBT_MAX_ENERGY.into(), Tag::Long(self.max_energy));
        Tag::Compound(value)
    }

    /// 从组件的 NBT 读。不是 compound、缺任何一个键、或者键不是数值标签时为 `None`
    /// （Java 的 `fieldOf` 是必填字段，解码失败时这个组件读不出来）。
    ///
    /// `Codec.LONG` 从 NBT 解码时接受任何数值标签（`NbtOps.getNumberValue`），所以 int 也认。
    /// Java 版自己只写 long。
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(value) = tag else {
            return None;
        };
        let energy = value
            .get(&NBT_ENERGY.into())
            .and_then(nbt::numeric_as_long)?;
        let max_energy = value
            .get(&NBT_MAX_ENERGY.into())
            .and_then(nbt::numeric_as_long)?;
        Some(Self { energy, max_energy })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: BatteryEnergy.CODEC：`energy` 和 `maxEnergy` 两个 long 字段（期望的键名和类型来自这里）。
    // 没有 GameTest 直接断言存档格式；数值借用 Round191GameTests 第 190 行的
    // `new BatteryEnergy(7_000, 10_000)`。
    #[test]
    fn encodes_two_longs_under_the_java_names() {
        let tag = BatteryEnergy::new(7_000, 10_000).to_tag();
        let Tag::Compound(value) = &tag else {
            panic!("not a compound: {tag:?}");
        };
        assert_eq!(value.len(), 2);
        assert_eq!(value.get(&"energy".into()), Some(&Tag::Long(7_000)));
        assert_eq!(value.get(&"maxEnergy".into()), Some(&Tag::Long(10_000)));
        assert_eq!(
            BatteryEnergy::from_tag(&tag),
            Some(BatteryEnergy::new(7_000, 10_000))
        );
    }

    // Java: RecordCodecBuilder 的 `fieldOf` 是必填字段；Codec.LONG 接受任何数值标签。
    #[test]
    fn decoding_needs_both_numeric_fields() {
        let both_ints = Tag::compound([("energy", Tag::Int(5)), ("maxEnergy", Tag::Int(9))]);
        assert_eq!(
            BatteryEnergy::from_tag(&both_ints),
            Some(BatteryEnergy::new(5, 9))
        );
        let no_max = Tag::compound([("energy", Tag::Long(5))]);
        assert_eq!(BatteryEnergy::from_tag(&no_max), None);
        let wrong_case = Tag::compound([("energy", Tag::Long(5)), ("max_energy", Tag::Long(9))]);
        assert_eq!(BatteryEnergy::from_tag(&wrong_case), None);
        let text = Tag::compound([
            ("energy", Tag::String("5".into())),
            ("maxEnergy", Tag::Long(9)),
        ]);
        assert_eq!(BatteryEnergy::from_tag(&text), None);
        assert_eq!(BatteryEnergy::from_tag(&Tag::Long(5)), None);
    }
}
