//! 内置方块接入独立能源平台的登记清单；机制本身在 `core/platform/energy/independent`。
//! Java: common/energy/BuiltinIndependentSubstitutions.java
//!
//! 现在只有清单和把它装进一张 [`IndependentSubstitutions`] 的函数。阶段 3.1 声明这些方块和方块实体
//! 类型时照这张清单登记：方块实体类型挂 `independent::parts` 的 Part，方块用
//! [`node_profile`] 登记进电网的方块登记表。

use crate::core::platform::energy::NodeProfile;
use crate::core::platform::energy::independent::{
    CableKind, IndependentSubstitutions, SubstitutionError,
};
use crate::core::runtime::energy::engine::protection_relay::Kind;

/// （方块 ID，方块实体类型 ID，低压侧的包）。
// Java: BuiltinIndependentSubstitutions.install 的 6 条 `registerTransformer`
pub const TRANSFORMERS: [(&str, &str, i64); 6] = [
    (
        "mio_icif:wiring/transformer_lv_mv",
        "mio_icif:transformer_lv_mv",
        32,
    ),
    (
        "mio_icif:wiring/transformer_mv_hv",
        "mio_icif:transformer_mv_hv",
        128,
    ),
    (
        "mio_icif:wiring/transformer_hv_ev",
        "mio_icif:transformer_hv_ev",
        512,
    ),
    (
        "mio_icif:wiring/transformer_ev_sc",
        "mio_icif:transformer_ev_sc",
        2048,
    ),
    (
        "mio_icif:wiring/transformer_iv_luv",
        "mio_icif:transformer_iv_luv",
        8192,
    ),
    (
        "mio_icif:wiring/transformer_luv_zpmv",
        "mio_icif:transformer_luv_zpmv",
        32768,
    ),
];

/// （方块 ID，方块实体类型 ID，种类）。
// Java: BuiltinIndependentSubstitutions.install 的 `registerCable`（检测线 true、分流线 false）和
//       两条 `registerProtectiveCable`（0.1.10.22，G5）
pub const CABLES: [(&str, &str, CableKind); 4] = [
    (
        "mio_icif:wiring/block_eu_detector_cable",
        "mio_icif:wire_detector",
        CableKind::Detector,
    ),
    (
        "mio_icif:wiring/block_eu_splitter_cable",
        "mio_icif:wire_splitter",
        CableKind::Splitter,
    ),
    (
        "mio_icif:wiring/block_eu_breaker_cable",
        "mio_icif:wire_breaker",
        CableKind::Protective(Kind::Breaker),
    ),
    (
        "mio_icif:wiring/block_eu_fuse_cable",
        "mio_icif:wire_fuse",
        CableKind::Protective(Kind::Fuse),
    ),
];

/// Java: `BuiltinIndependentSubstitutions.install()`
pub fn install(table: &mut IndependentSubstitutions) -> Result<(), SubstitutionError> {
    for (block, entity_type, low_tier) in TRANSFORMERS {
        table.register_transformer(block, entity_type, low_tier)?;
    }
    for (block, entity_type, kind) in CABLES {
        table.register_cable(block, entity_type, kind)?;
    }
    Ok(())
}

/// 清单里的一个方块在电网的方块登记表里是什么；不在清单里是 `None`。
pub fn node_profile(table: &IndependentSubstitutions, block_id: &str) -> Option<NodeProfile> {
    if let Some(entry) = table.transformer_for(block_id) {
        return Some(NodeProfile::transformer(entry.low_tier));
    }
    let cable = table.cable_for(block_id)?;
    Some(NodeProfile::special_cable(cable.kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::platform::energy::NodeRole;
    use crate::core::platform::energy::independent::IndependentTransformer;

    // Java: BuiltinIndependentSubstitutions.install：6 个变压器（低压侧 32 → 32768，每级 4 倍）、
    //   4 种特殊导线，只有检测线是 detector。
    // Java GameTest: Round25GameTests.everyEnergyBlockIsRecognisedByTheTerminal 断言“变压器等级 ≥ 6
    //   （到 LuV→ZPMV）”（按 docs/gametests.md 的摘要，原文这次没读）。
    // 特殊导线每格 500 毫 EU：BuiltinEnergyProfiles.CONDUCTORS。
    #[test]
    fn the_builtin_list_matches_the_java_registrations() {
        let mut table = IndependentSubstitutions::new();
        install(&mut table).unwrap();
        assert_eq!(table.metrics(), (6, 4));
        let lows: Vec<i64> = table
            .transformers()
            .map(|(_, entry)| entry.low_tier)
            .collect();
        assert_eq!(lows, [32, 128, 512, 2048, 8192, 32768]);
        for (_, entry) in table.transformers() {
            // 每一档都是引擎认的等级（Java: 构造函数里的 `new Configuration(lowPacket, false)`）。
            assert!(IndependentTransformer::new(entry.low_tier, 1).is_ok());
        }
        let detectors = table.cables().filter(|(id, _)| table.detector_cable(id));
        assert_eq!(detectors.count(), 1);
        let hv = node_profile(&table, "mio_icif:wiring/transformer_hv_ev").unwrap();
        assert_eq!(hv.role, NodeRole::Transformer { low_packet: 512 });
        assert_eq!(hv.conductor_loss, -1);
        let fuse = node_profile(&table, "mio_icif:wiring/block_eu_fuse_cable").unwrap();
        assert_eq!(
            fuse.role,
            NodeRole::Cable(CableKind::Protective(Kind::Fuse))
        );
        assert_eq!(fuse.conductor_loss, 500);
        assert!(node_profile(&table, "mio_icif:wiring/block_bat_box").is_none());
    }
}
