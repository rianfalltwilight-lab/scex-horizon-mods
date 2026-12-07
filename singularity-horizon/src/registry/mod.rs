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
//!    - 本模组的配方类型（`recipe_types`），没登记的话 Horizon 读到这些配方会整个崩溃；
//!    - 有物品栏的机器：`r.block_container(&方块, ModContainer)` 声明槽位（被拆时掉出、漏斗、比较器
//!      都靠它），再 `register_machine_items` 把按槽位规则判断的 `ITEMS` 处理器排在游戏的前面。
//!
//! 注册失败（类型重复、Part 挂不上、登记表拒绝）是代码错误：打印到标准错误，不让游戏崩。

pub mod recipe_types;

use mod_api::{BlocksEvent, ModContainer, Registrar};

use crate::block;
use crate::block::consts::{TIN_CABLE_1_THICKNESS, TIN_CABLE_THICKNESS};
use crate::blockentity::batbox::BatBoxPart;
use crate::blockentity::consts::{
    BATBOX, POWDER_ELC_BATTERY_SLOT, POWDER_ELC_INPUT_SLOT, POWDER_ELC_OUTPUT_SLOT,
    TIN_CABLE_LOSS_MILLI, TIN_CABLE_TIER,
};
use crate::blockentity::powder_elc::{self, MaceratorRules, PowderElcPart};
use crate::blockentity::wire::WirePart;
use crate::core::platform::energy::{NodeProfile, hooks};
use crate::core::prefab::blockentity::MachineTable;
use crate::core::prefab::blockentity::storage_port::register_storage_ports;
use crate::core::prefab::inventory::item_port::register_machine_items;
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
    event
        .blocks
        .push(block::powder_elc::declaration(block_ids::POWDER_ELC));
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
    register_powder_elc(r);

    for (block, profile) in node_profiles() {
        if let Err(error) = hooks::register_node(block, profile) {
            report(block, error);
        }
    }
    if let Err(error) = hooks::set_bare_counterpart(block_ids::TIN_CABLE_1, block_ids::TIN_CABLE) {
        report(block_ids::TIN_CABLE_1, error);
    }
}

/// 打粉机的槽位表：7 个槽，每个面都露出输入、电池、输出（升级槽不露），漏斗只能放输入槽、
/// 只能取输出槽。Java: `getSlotsForDirection` = `SIDE_SLOTS`（0、1、2）、`getInputSlots`、`getOutputSlots`
// `..ModContainer::default()` 现在没有作用，但游戏以后给它加字段时这行不会坏（`horizon-mod check` 的建议）。
#[allow(clippy::needless_update)]
pub fn powder_elc_container() -> ModContainer {
    let side = vec![
        POWDER_ELC_INPUT_SLOT,
        POWDER_ELC_BATTERY_SLOT,
        POWDER_ELC_OUTPUT_SLOT,
    ];
    ModContainer {
        slots: powder_elc::layout().total_slots(),
        faces: std::array::from_fn(|_| side.clone()),
        inputs: vec![POWDER_ELC_INPUT_SLOT],
        outputs: vec![POWDER_ELC_OUTPUT_SLOT],
        menu: None,
        ..ModContainer::default()
    }
}

/// 打粉机：方块实体类型、Part、槽位、物品 capability。
/// Java: mio_icif_block_entities `POWDER_ELC`、mio_icif_capacities（`Capabilities.ItemHandler.BLOCK`）
fn register_powder_elc(r: &mut dyn Registrar) {
    let block = r.block_key(block_ids::POWDER_ELC);
    r.block_container(&block, powder_elc_container());
    let kind = r
        .block_entity_type(block_entities::POWDER_ELC)
        .blocks(&[block_ids::POWDER_ELC])
        .build();
    let part = PowderElcPart {
        machines: MachineTable::new(),
    };
    if let Err(error) = r.block_entity_part(&kind, part) {
        report(block_entities::POWDER_ELC, error);
    }
    register_machine_items(r, &kind, powder_elc::item_handler().clone(), MaceratorRules);
}

/// 电网登记表里的这几种方块。
/// Java: BuiltinEnergyProfiles：CONDUCTORS（两种锡线每格 200 毫 EU）、MEASURED_BLAST_CABLES（含
/// `block_tin_cable_1`，不含裸线）；准入策略（除了两个流体分配器都归引擎管，BatBox 和打粉机是端点：
/// `ENDPOINTS` 含 `powder_elc`，角色 `CONSUMER`）
pub fn node_profiles() -> [(&'static str, NodeProfile); 4] {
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
        (block_ids::POWDER_ELC, NodeProfile::ENDPOINT),
    ]
}

#[cfg(test)]
mod tests;
