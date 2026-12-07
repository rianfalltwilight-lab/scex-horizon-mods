//! 电力不足时用电器或储能的优先级。
//! Java: core/api/energy/grid/LoadPriority.java
//!
//! 电网先满足重要级，再满足普通级，最后满足可延后级。玩家在能源管理终端设置；默认普通。
//! 存档里存的是 Java 枚举常量的名字（`load_priority` 键），只在不是普通级时才写。

/// Java: `LoadPriority`。判别值就是 Java 的 `ordinal()`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum LoadPriority {
    /// 重要：最先满足（反应堆冷却剂注入器、区块加载器、传送机）。Java: `CRITICAL`
    Critical = 0,
    /// 普通：默认值。Java: `NORMAL`
    #[default]
    Normal = 1,
    /// 可延后：最后满足（物质生成机、充电器、只用于充满的储能）。Java: `DEFERRABLE`
    Deferrable = 2,
}

impl LoadPriority {
    /// 全部三个值，按 Java 的声明顺序。Java: `LoadPriority.values()`
    pub const VALUES: [Self; 3] = [Self::Critical, Self::Normal, Self::Deferrable];

    /// Java 枚举常量的名字，存档里写的就是它。Java: `name()`
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Critical => "CRITICAL",
            Self::Normal => "NORMAL",
            Self::Deferrable => "DEFERRABLE",
        }
    }

    /// 按名字查，区分大小写。不认识的名字是 `None`（Java 的 `valueOf` 抛
    /// `IllegalArgumentException`，读档的地方接住它并保持普通级）。Java: `LoadPriority.valueOf(name)`
    #[inline]
    pub fn by_name(name: &str) -> Option<Self> {
        Self::VALUES
            .into_iter()
            .find(|priority| priority.name() == name)
    }

    /// 循环按钮用的下一个值：重要 → 普通 → 可延后 → 重要。Java: `next()`
    #[inline]
    pub const fn next(self) -> Self {
        match self {
            Self::Critical => Self::Normal,
            Self::Normal => Self::Deferrable,
            Self::Deferrable => Self::Critical,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: LoadPriority 的声明顺序 CRITICAL, NORMAL, DEFERRABLE；默认 NORMAL
    //   （AbstractEnergyBlockEntity 的字段初值）。
    #[test]
    fn ordinals_and_names_match_java() {
        assert_eq!(LoadPriority::Critical as u8, 0);
        assert_eq!(LoadPriority::Normal as u8, 1);
        assert_eq!(LoadPriority::Deferrable as u8, 2);
        assert_eq!(LoadPriority::Critical.name(), "CRITICAL");
        assert_eq!(LoadPriority::Normal.name(), "NORMAL");
        assert_eq!(LoadPriority::Deferrable.name(), "DEFERRABLE");
        assert_eq!(LoadPriority::default(), LoadPriority::Normal);
        assert_eq!(std::mem::size_of::<LoadPriority>(), 1);
    }

    // Java: valueOf 区分大小写，不认识的名字抛异常（这里是 None）。
    #[test]
    fn by_name_is_exact() {
        for priority in LoadPriority::VALUES {
            assert_eq!(LoadPriority::by_name(priority.name()), Some(priority));
        }
        assert_eq!(LoadPriority::by_name("critical"), None);
        assert_eq!(LoadPriority::by_name(""), None);
        assert_eq!(LoadPriority::by_name("HIGH"), None);
    }

    // Java: next() = values()[(ordinal() + 1) % values().length]
    #[test]
    fn next_cycles_through_the_three() {
        assert_eq!(LoadPriority::Critical.next(), LoadPriority::Normal);
        assert_eq!(LoadPriority::Normal.next(), LoadPriority::Deferrable);
        assert_eq!(LoadPriority::Deferrable.next(), LoadPriority::Critical);
    }
}
