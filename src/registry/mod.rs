//! 注册：方块的声明、方块实体类型、Part、能量 capability、电网的方块登记表。
//! Java: common/registry/mio_icif_blocks.java、mio_icif_block_entities.java、
//!       common/energy/BuiltinEnergyProfiles.java（`EnergyNodeRegistry.register` 的那几行）、
//!       core/platform/neoforge/CoreCapabilityRegistration.java
//!
//! 这是第一批用代码注册的方块（3.1 第一步：锡线、绝缘锡线、BatBox），也是以后每种方块的样板
//! （PORTING.md“方块注册的写法”）：
//! 1. `lib.rs` 的 `blocks` hook → [`blocks`]：往 `event.blocks` 里放 `mod_api::Block` 声明（id 带命名
//!    空间、模板、属性、自己的状态属性和默认值）。声明在 `src/block/` 里，一种方块一个函数。
//! 2. `lib.rs` 的 `register` hook → [`register`]：
//!    - `r.block_entity_type(类型 id).blocks(&[方块 id]).build()` 声明方块实体类型（id 和 Java 的
//!      `BLOCK_ENTITIES.register` 逐字相同，存档里的方块实体靠它认）；
//!    - `r.block_entity_part(&类型, Part)` 挂 Part（同一个 Part 的 `BlockPart` 方法按方块生效）；
//!    - 有对外能量端口的再注册 capability（`storage_port::register_storage_ports`）；
//!    - `hooks::register_node` 把方块登记进电网（要在第一个服务器启动之前，`register` 正好是）；
//!    - 本模组的配方类型（`recipe_types`），没登记的话 Horizon 读到这些配方会整个崩溃。
//!
//! 注册失败（类型重复、Part 挂不上、登记表拒绝）是代码错误：打印到标准错误，不让游戏崩。

pub mod recipe_types;

use mod_api::{BlocksEvent, Registrar};

use crate::block;
use crate::block::consts::{TIN_CABLE_1_THICKNESS, TIN_CABLE_THICKNESS};
use crate::blockentity::batbox::BatBoxPart;
use crate::blockentity::consts::{BATBOX, TIN_CABLE_LOSS_MILLI, TIN_CABLE_TIER};
use crate::blockentity::wire::WirePart;
use crate::core::platform::energy::{NodeProfile, hooks};
use crate::core::prefab::blockentity::storage_port::register_storage_ports;
use crate::ids::{block_entities, blocks as block_ids};

/// 一根锡线包着几层绝缘：裸线 0、绝缘线 1。
// Java: mio_icif_block_wire 构造函数的 `insulated` → `getInsulationLayers()`
const BARE: u8 = 0;
const INSULATED: u8 = 1;

/// `blocks` hook：本模组用代码声明的方块。
pub fn blocks(event: &mut BlocksEvent<'_>) {
    event.blocks.push(block::wire::declaration(
        block_ids::TIN_CABLE,
        TIN_CABLE_THICKNESS,
    ));
    event.blocks.push(block::wire::declaration(
        block_ids::TIN_CABLE_1,
        TIN_CABLE_1_THICKNESS,
    ));
    event
        .blocks
        .push(block::bat_box::declaration(block_ids::BAT_BOX));
}

/// 报告一个注册错误（见模块说明）。
fn report(what: &str, error: impl std::fmt::Debug) {
    eprintln!("[mio_icif] 注册失败：{what}：{error:?}");
}

/// `register` hook：方块实体类型、Part、capability、电网登记。
pub fn register(r: &mut dyn Registrar) {
    recipe_types::register(r);
    let wire_lv = r
        .block_entity_type(block_entities::WIRE_LV)
        .blocks(&[block_ids::TIN_CABLE])
        .build();
    if let Err(error) = r.block_entity_part(
        &wire_lv,
        WirePart {
            tier: TIN_CABLE_TIER,
        },
    ) {
        report(block_entities::WIRE_LV, error);
    }
    let wire_isolation_lv = r
        .block_entity_type(block_entities::WIRE_ISOLATION_LV)
        .blocks(&[block_ids::TIN_CABLE_1])
        .build();
    if let Err(error) = r.block_entity_part(
        &wire_isolation_lv,
        WirePart {
            tier: TIN_CABLE_TIER,
        },
    ) {
        report(block_entities::WIRE_ISOLATION_LV, error);
    }
    let batbox = r
        .block_entity_type(block_entities::BATBOX)
        .blocks(&[block_ids::BAT_BOX])
        .build();
    if let Err(error) = r.block_entity_part(&batbox, BatBoxPart) {
        report(block_entities::BATBOX, error);
    }
    // Java: BatBox 有 EU 和 FE 两种对外端口；线缆没有（`scexFeCapability` 返回 null，也不是 EU 端点）。
    register_storage_ports(r, &batbox, BATBOX);

    for (block, profile) in node_profiles() {
        if let Err(error) = hooks::register_node(block, profile) {
            report(block, error);
        }
    }
    if let Err(error) = hooks::set_bare_counterpart(block_ids::TIN_CABLE_1, block_ids::TIN_CABLE) {
        report(block_ids::TIN_CABLE_1, error);
    }
}

/// 电网登记表里的这几种方块。
/// Java: BuiltinEnergyProfiles：CONDUCTORS（两种锡线每格 200 毫 EU）、MEASURED_BLAST_CABLES（含
/// `block_tin_cable_1`，不含裸线）；准入策略（除了两个流体分配器都归引擎管，BatBox 是端点）
pub fn node_profiles() -> [(&'static str, NodeProfile); 3] {
    let bare = NodeProfile::cable(TIN_CABLE_TIER, BARE, TIN_CABLE_LOSS_MILLI);
    let insulated = NodeProfile::cable(TIN_CABLE_TIER, INSULATED, TIN_CABLE_LOSS_MILLI)
        .map(NodeProfile::measured_blast);
    [
        (
            block_ids::TIN_CABLE,
            bare.unwrap_or(NodeProfile::conductor(TIN_CABLE_LOSS_MILLI)),
        ),
        (
            block_ids::TIN_CABLE_1,
            insulated.unwrap_or(NodeProfile::conductor(TIN_CABLE_LOSS_MILLI)),
        ),
        (block_ids::BAT_BOX, NodeProfile::ENDPOINT),
    ]
}

#[cfg(test)]
mod tests;
