//! 本模组自己的配方类型：先登记成“原样保留 JSON、由模组自己读”的类型，让配方能加载。
//!
//! Horizon 遇到没登记的配方序列化器会让整个游戏崩溃（2026-12-05 第一次进游戏时撞上的：
//! `unregistered recipe serializer mio_icif:blast_furnace`）。这些类型的配方逻辑（机器怎么查配方、
//! 合成台里的充电合成怎么做）是阶段 3.3 的事；这里只登记类型和原样序列化器
//! （`register_recipe_type` + `register_raw_recipe_serializer`，SDK 的说法是
//! “object-preserving JSON serializer for a mod-read machine recipe type”）。
//!
//! 名单来自 `data/mio_icif/recipe/` 下所有配方文件的 `type`（2026-12-05 统计，共 21 种、约 430 个
//! 配方）。Java 里它们由 `mio_icif_recipe_serializers` 一类的注册表登记，名字相同。
//!
//! 已知差别：`charge_carrying`、`charge_carrying_shapeless`、`condensator_repair`、
//! `legacy_armor_conversion`、`dynamic_canning` 在 Java 里是**合成台**能用的配方；登记成原样类型后
//! 它们能加载，但合成台里还做不出来，要等 3.3 用 `register_crafting_recipe_serializer` 重写。

use mod_api::Registrar;

/// 本模组配方里出现过的全部配方类型。
pub const RECIPE_TYPES: &[&str] = &[
    "mio_icif:blast_furnace",
    "mio_icif:block_cutter",
    "mio_icif:canning",
    "mio_icif:centrifuge",
    "mio_icif:charge_carrying",
    "mio_icif:charge_carrying_shapeless",
    "mio_icif:compressor",
    "mio_icif:condensator_repair",
    "mio_icif:dynamic_canning",
    "mio_icif:extractor",
    "mio_icif:fermenter",
    "mio_icif:fluid_refining",
    "mio_icif:legacy_armor_conversion",
    "mio_icif:metal_former_cutting",
    "mio_icif:metal_former_extruding",
    "mio_icif:metal_former_rolling",
    "mio_icif:mix",
    "mio_icif:molecular_transformer",
    "mio_icif:neutron_polymerizer",
    "mio_icif:powder",
    "mio_icif:washer",
];

/// 登记全部配方类型和它们的原样序列化器。
pub fn register(r: &mut dyn Registrar) {
    for id in RECIPE_TYPES {
        r.register_recipe_type(id);
        r.register_raw_recipe_serializer(id, id);
    }
}
