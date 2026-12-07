//! 哪些方块用独立的变压器 / 特殊导线方块实体。
//! Java: core/platform/neoforge/energy/IndependentSubstitutions.java
//!
//! Java 里这张表给 `IndependentChunkMixin` 用：放置或读档时把这些方块的方块实体“换成”独立实现。
//! Horizon 上不需要换（这些方块实体类型本来就是本模组自己声明的），这张表只回答两件事：
//! 一个方块是不是独立变压器（低压侧的包多大）、是不是特殊导线（哪一种）。登记的内容在
//! `src/energy/builtin_independent_substitutions.rs`。

use crate::core::runtime::energy::engine::protection_relay::Kind;

/// 特殊导线的种类。Java: `IndependentSubstitutions.Cable` 的 `detector` 和 `protection` 两个字段
/// （Java 的构造函数拒绝“既是检测线又有保护”，这里用枚举排除）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CableKind {
    /// 检测线：一直导通，有电流过时输出红石信号。
    Detector,
    /// 分流线：有红石信号时断开。
    Splitter,
    /// 断路器线或保险丝线（0.1.10.22，G5）。
    Protective(Kind),
}

/// Java: `IndependentSubstitutions.Transformer`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransformerEntry {
    /// 方块实体类型的 ID（`mio_icif:transformer_lv_mv`）。
    pub entity_type: String,
    /// 低压侧的包大小（EU）。
    pub low_tier: i64,
}

/// Java: `IndependentSubstitutions.Cable`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CableEntry {
    /// 方块实体类型的 ID（`mio_icif:wire_detector`）。
    pub entity_type: String,
    pub kind: CableKind,
}

/// Java 抛 `IllegalArgumentException` 的三种情况。`Display` 是 Java 的异常消息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubstitutionError {
    /// Java: `"block id"`
    BlockId,
    /// Java: `"entity type"`
    EntityType,
    /// Java: `"low tier"`
    LowTier,
}

impl std::fmt::Display for SubstitutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::BlockId => "block id",
            Self::EntityType => "entity type",
            Self::LowTier => "low tier",
        })
    }
}

impl std::error::Error for SubstitutionError {}

/// Java 的 `String.isBlank()`。
fn blank(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

/// 登记表。Java 是两张全局的 `LinkedHashMap`；这里是一个值，由胶水持有。
/// 同一个方块登记第二次换掉原来的条目、位置不变（`LinkedHashMap.put`）。
#[derive(Clone, Debug, Default)]
pub struct IndependentSubstitutions {
    transformers: Vec<(String, TransformerEntry)>,
    cables: Vec<(String, CableEntry)>,
}

fn put<T>(table: &mut Vec<(String, T)>, block_id: &str, entry: T) {
    match table.iter_mut().find(|(id, _)| id == block_id) {
        Some(slot) => slot.1 = entry,
        None => table.push((block_id.to_owned(), entry)),
    }
}

impl IndependentSubstitutions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Java: `registerTransformer(blockId, entityTypeId, lowTier)`
    pub fn register_transformer(
        &mut self,
        block_id: &str,
        entity_type: &str,
        low_tier: i64,
    ) -> Result<(), SubstitutionError> {
        if blank(block_id) {
            return Err(SubstitutionError::BlockId);
        }
        if blank(entity_type) {
            return Err(SubstitutionError::EntityType);
        }
        if low_tier <= 0 {
            return Err(SubstitutionError::LowTier);
        }
        let entry = TransformerEntry {
            entity_type: entity_type.to_owned(),
            low_tier,
        };
        put(&mut self.transformers, block_id, entry);
        Ok(())
    }

    /// Java: `registerCable(blockId, entityTypeId, detector)` 和
    /// `registerProtectiveCable(blockId, entityTypeId, kind)`
    pub fn register_cable(
        &mut self,
        block_id: &str,
        entity_type: &str,
        kind: CableKind,
    ) -> Result<(), SubstitutionError> {
        if blank(block_id) {
            return Err(SubstitutionError::BlockId);
        }
        if blank(entity_type) {
            return Err(SubstitutionError::EntityType);
        }
        let entry = CableEntry {
            entity_type: entity_type.to_owned(),
            kind,
        };
        put(&mut self.cables, block_id, entry);
        Ok(())
    }

    /// Java: `transformerFor(state)`（按方块 ID 查）
    pub fn transformer_for(&self, block_id: &str) -> Option<&TransformerEntry> {
        let found = self.transformers.iter().find(|(id, _)| id == block_id);
        found.map(|(_, entry)| entry)
    }

    /// Java: `cableFor(state)`
    pub fn cable_for(&self, block_id: &str) -> Option<&CableEntry> {
        let found = self.cables.iter().find(|(id, _)| id == block_id);
        found.map(|(_, entry)| entry)
    }

    /// 这个方块登记成了特殊导线。Java: `controlsCable(state)`
    pub fn controls_cable(&self, block_id: &str) -> bool {
        self.cable_for(block_id).is_some()
    }

    /// 这个方块是检测线（只有检测线是红石信号源）。Java: `detectorCable(state)`
    pub fn detector_cable(&self, block_id: &str) -> bool {
        self.cable_for(block_id)
            .is_some_and(|entry| entry.kind == CableKind::Detector)
    }

    /// 登记的变压器，按登记顺序。
    pub fn transformers(&self) -> impl Iterator<Item = (&str, &TransformerEntry)> {
        self.transformers.iter().map(|(id, entry)| (&**id, entry))
    }

    /// 登记的特殊导线，按登记顺序。
    pub fn cables(&self) -> impl Iterator<Item = (&str, &CableEntry)> {
        self.cables.iter().map(|(id, entry)| (&**id, entry))
    }

    /// （变压器数，特殊导线数）。Java: `metrics()`
    pub fn metrics(&self) -> (usize, usize) {
        (self.transformers.len(), self.cables.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: IndependentSubstitutions 的三个 register 方法和两个 record 的构造函数检查：
    //   空白的方块 ID 抛 "block id"，空白的实体类型抛 "entity type"，`lowTier <= 0` 抛 "low tier"；
    //   表是 LinkedHashMap（同一个键再登记换掉旧值）；`detectorCable` 只对检测线为真。
    #[test]
    fn registration_follows_the_java_table() {
        let mut table = IndependentSubstitutions::new();
        assert_eq!(
            table.register_transformer(" ", "mio_icif:t", 32),
            Err(SubstitutionError::BlockId)
        );
        assert_eq!(
            table.register_transformer("mio_icif:b", "", 32),
            Err(SubstitutionError::EntityType)
        );
        let zero = table.register_transformer("mio_icif:b", "mio_icif:t", 0);
        assert_eq!(zero.unwrap_err().to_string(), "low tier");
        table
            .register_transformer("mio_icif:b", "mio_icif:t", 32)
            .unwrap();
        table
            .register_transformer("mio_icif:b", "mio_icif:t", 128)
            .unwrap();
        assert_eq!(table.transformer_for("mio_icif:b").unwrap().low_tier, 128);
        assert!(table.transformer_for("mio_icif:other").is_none());

        table
            .register_cable("mio_icif:d", "mio_icif:wire_detector", CableKind::Detector)
            .unwrap();
        let fuse = CableKind::Protective(Kind::Fuse);
        table
            .register_cable("mio_icif:f", "mio_icif:wire_fuse", fuse)
            .unwrap();
        assert!(table.controls_cable("mio_icif:d") && table.detector_cable("mio_icif:d"));
        assert!(table.controls_cable("mio_icif:f") && !table.detector_cable("mio_icif:f"));
        assert!(!table.controls_cable("mio_icif:b"));
        assert_eq!(table.metrics(), (1, 2));
    }
}
