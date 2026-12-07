//! 打粉机（电动打粉机）的方块实体：配方、开销、槽位规则，和接到 Horizon 上的 Part。
//! Java: common/blockentity/producer/mio_icif_powder_elc.java、
//!       common/block/producer/mio_icif_block_powder_elc.java（方块那一半）
//!
//! 每 tick 的流程全在 `MachineTable::tick`（`core/prefab/blockentity/machine_part.rs`）：存档数据赢 →
//! 取电网的进出 → 标准加工机的状态机 → 报余额和端口参数 → 变了才写回。这里只有打粉机自己的部分：
//! - 能不能干、干完放什么：查打粉配方表（`recipe/powder.rs`，服务器数据加载完时建好）；
//! - 一次操作的开销：按输入的功指数（`processing/`），2 EU/t；
//! - 缓冲：600 + 1200 = 1800 EU（`BufferRule::MaxOperation`）；
//! - 槽位：输入 0、电池 1、输出 2、升级 3–6。自动化只能往输入槽放能磨的东西、只能从输出槽取。
//!
//! 没搬（PORTING.md“3.3 第一台：打粉机”）：界面、电池槽放电（槽位在，规则不收任何东西）、升级件
//! （槽位在，不收）、并行操作、运行灯 `lit`、比较器输出、对外的 EU / FE 端口（只从电网取电）。
//!
//! **Part 这一半只过了编译**：`testing::FakeHost` 跑不了方块实体 tick 和配方表。纯逻辑（产物放不放得下、
//! 放产物和扣输入）有测试。

use std::sync::{Arc, LazyLock};

use mod_api::{
    AffectNeighborsAfterRemovalEvent, BlockEntityEvent, BlockEntityPart, BlockEntityTickEvent,
    BlockEntityTicksEvent, BlockEntityUpdateTagEvent, BlockPart, BlockState, Compound, Host,
    HostSide, ItemStack, LevelHost, LevelSide, OnChunkUnloadedEvent, ServerHost,
    StateForPlacementEvent,
};

use super::consts::{
    POWDER_ELC, POWDER_ELC_INPUT_SLOT, POWDER_ELC_MAX_OPERATION_ENERGY, POWDER_ELC_OUTPUT_SLOT,
    POWDER_ELC_UPGRADE_SLOTS,
};
use crate::block::powder_elc::placement_facing;
use crate::core::platform::energy::hooks;
use crate::core::prefab::blockentity::machine_part;
use crate::core::prefab::blockentity::storage_port::STATE_FACING;
use crate::core::prefab::blockentity::{
    BufferRule, MachineTable, StandardMachine, StandardMachineKind, StandardMachineSpec,
};
use crate::core::prefab::inventory::item_port::{self, HostCx};
use crate::core::prefab::inventory::{
    MachineItemHandler, SidedItemRules, SlotItemRules, SlotLayout, SlotType,
};
use crate::core::runtime::upgrade::ProcessCost;
use crate::processing::{comminution, si_materials};
use crate::recipe::powder::{self, PowderRecipe, PowderTable};

/// 槽位布局。Java: `mio_icif_powder_elc.LAYOUT` = `input(1).battery().output(1).upgrade(4)`
pub fn layout() -> SlotLayout {
    SlotLayout::builder()
        .input(1)
        .battery()
        .output(1)
        .upgrade(POWDER_ELC_UPGRADE_SLOTS)
        .build()
}

/// 槽位规则，整个模组一份（`register_machine_items` 要一个 `Arc`）。
pub fn item_handler() -> &'static Arc<MachineItemHandler> {
    static HANDLER: LazyLock<Arc<MachineItemHandler>> =
        LazyLock::new(|| Arc::new(MachineItemHandler::new(layout())));
    &HANDLER
}

/// 输出槽现在放得下一份产物吗：空着，或者是同一种物品并且加上去不超过堆叠上限 `max_stack`。
/// Java: `canWork` 的后半（`ItemStack.isSameItem(currentOutput, result)` 只比物品，不比组件；
/// `newCount <= currentOutput.getMaxStackSize()`）
pub fn output_fits(current: Option<&ItemStack>, result: &ItemStack, max_stack: u32) -> bool {
    let Some(current) = current else {
        return true;
    };
    current.same_item(result)
        && current
            .count()
            .checked_add(result.count())
            .is_some_and(|count| count <= max_stack)
}

/// 做一次操作：产物放进输出槽（空着就放一份副本，否则加数量），输入扣掉配方要的个数。
/// 放不进去（数量溢出、超过注册表上限）时什么都不改，返回 false。
/// Java: `finishCrushing`（`setStackInSlot(OUTPUT_SLOT, result.copy())` / `currentOutput.grow(…)`，
/// `input.shrink(recipe.getIngredientCount())`）
pub fn finish_with(recipe: &PowderRecipe, items: &mut [Option<ItemStack>]) -> bool {
    let output = match items[POWDER_ELC_OUTPUT_SLOT].clone() {
        None => recipe.result.clone(),
        Some(mut output) => {
            if output.grow(recipe.result.count()).is_err() {
                return false;
            }
            output
        }
    };
    items[POWDER_ELC_OUTPUT_SLOT] = Some(output);
    let count = u32::try_from(recipe.ingredient_count()).unwrap_or(0);
    items[POWDER_ELC_INPUT_SLOT] = items[POWDER_ELC_INPUT_SLOT]
        .take()
        .and_then(|input| input.shrink(count));
    true
}

/// 打粉机。Java: `mio_icif_powder_elc`
pub struct Macerator;

impl Macerator {
    /// 输入槽的东西现在用哪个配方，交给 `read`。没有输入或没有配方时 `read` 拿到 `None`。
    /// Java: `findRecipe()`
    fn with_recipe<R>(
        host: &dyn Host,
        items: &[Option<ItemStack>],
        read: impl FnOnce(Option<&PowderRecipe>) -> R,
    ) -> R {
        let input = items.get(POWDER_ELC_INPUT_SLOT).and_then(Option::as_ref);
        powder::with_table(|table: &PowderTable| {
            read(input.and_then(|input| table.find(host, input)))
        })
    }
}

impl StandardMachineKind for Macerator {
    fn spec(&self) -> StandardMachineSpec {
        POWDER_ELC
    }

    fn item_handler(&self) -> &MachineItemHandler {
        item_handler()
    }

    /// Java: `canWork()`（电量那一条由状态机自己看）
    fn can_work(&self, host: &dyn Host, items: &[Option<ItemStack>]) -> bool {
        let output = items.get(POWDER_ELC_OUTPUT_SLOT).and_then(Option::as_ref);
        Self::with_recipe(host, items, |recipe| {
            recipe.is_some_and(|recipe| {
                let max = output.map_or(u32::MAX, |output| item_port::max_stack_size(host, output));
                output_fits(output, &recipe.result, max)
            })
        })
    }

    /// Java: `doWork()` 里进度到头 → `finishCrushing`
    fn finish_operation(&self, host: &dyn Host, items: &mut [Option<ItemStack>]) -> bool {
        let recipe = Self::with_recipe(host, items, |recipe| recipe.cloned());
        recipe.is_some_and(|recipe| finish_with(&recipe, items))
    }

    /// 没有输入：老的固定一步（300 tick × 2 EU/t）；否则按功指数。Java: `processCost()`
    fn process_cost(&self, host: &dyn Host, items: &[Option<ItemStack>]) -> ProcessCost {
        let Some(input) = items.get(POWDER_ELC_INPUT_SLOT).and_then(Option::as_ref) else {
            return POWDER_ELC.base_cost();
        };
        let work_index = si_materials::work_index_or_default(input.item());
        Self::with_recipe(host, items, |recipe| {
            comminution::macerator_cost(
                work_index,
                recipe.map(|recipe| &recipe.fields),
                POWDER_ELC.energy_per_tick,
                1.0,
            )
        })
    }

    /// Java: `getProcessingCapacity()` = 基础容量 + `MAX_OPERATION_ENERGY`（没有升级时）
    fn buffer_rule(&self) -> BufferRule {
        BufferRule::MaxOperation(POWDER_ELC_MAX_OPERATION_ENERGY)
    }
}

/// 自动化和槽位校验的规则。Java: `isItemValidForSlot`、`canExtractItem`
#[derive(Clone, Copy, Debug, Default)]
pub struct MaceratorRules;

impl SlotItemRules<ItemStack, HostCx<'_>> for MaceratorRules {
    fn max_stack_size(&self, cx: &HostCx<'_>, stack: &ItemStack) -> u32 {
        item_port::max_stack_size(cx.0, stack)
    }

    /// 电池放电没搬：电池槽什么都不收。
    fn is_si_battery(&self, _: &HostCx<'_>, _: &ItemStack) -> bool {
        false
    }

    fn is_emergency_charge(&self, _: &HostCx<'_>, _: &ItemStack) -> bool {
        false
    }

    fn is_fe_dischargeable(&self, _: &HostCx<'_>, _: &ItemStack) -> bool {
        false
    }

    /// 升级件没搬：升级槽什么都不收。
    fn is_upgrade(&self, _: &HostCx<'_>, _: &ItemStack) -> bool {
        false
    }

    /// 输入槽只收有打粉配方的物品（个数按 64 问）。Java: `isItemValidForSlot` → `isCrushable`
    fn is_valid_for_slot(
        &self,
        cx: &HostCx<'_>,
        slot: usize,
        stack: &ItemStack,
        _: SlotType,
    ) -> bool {
        slot == POWDER_ELC_INPUT_SLOT && powder::with_table(|table| table.accepts(cx.0, stack))
    }
}

/// Java: `canInsertItem` 用基类的；`canExtractItem` = 只有输出槽，和基类相同。
impl SidedItemRules<ItemStack, HostCx<'_>> for MaceratorRules {}

/// 打粉机的方块和方块实体。
pub struct PowderElcPart {
    /// 不进存档的状态（声音计时等），按位置。
    pub machines: MachineTable,
}

#[mod_api::horizon_part]
impl BlockPart for PowderElcPart {
    /// 正面对着玩家（水平）。Java: `mio_icif_entity_block.getStateForPlacement`
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let facing = placement_facing(event.context.yaw);
        let state = level
            .state_with_property(event.state, STATE_FACING, facing)
            .unwrap_or(event.state);
        Some(Some(state))
    }

    /// 方块被拆：电网忘掉这个端点，丢掉表里的机器。（“端点要守的规矩”第 5 条）
    fn affect_neighbors_after_removal(
        &self,
        _: &dyn LevelHost,
        event: &mut AffectNeighborsAfterRemovalEvent<'_>,
    ) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        if let Some(level) = hooks::forget_removed(event.dimension, pos) {
            self.machines.forget(level, pos);
        }
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for PowderElcPart {
    /// 新放下的打粉机：空的，缓冲 1800 EU。Java: 构造函数 + `saveAdditional`
    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        StandardMachine::with_buffer(POWDER_ELC, Macerator.buffer_rule())
            .save(&mut tag)
            .ok()?;
        Some(tag)
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    /// Java: `AbstractProcessingMachineBlockEntity.tick`
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        self.machines.tick(&Macerator, host, event);
    }

    /// Java: `getUpdateTag`
    fn block_entity_update_tag(
        &self,
        event: &mut BlockEntityUpdateTagEvent<'_>,
    ) -> Option<Compound> {
        Some(machine_part::update_tag(&POWDER_ELC, &event.entity.nbt))
    }

    /// 区块卸载：丢掉表里的机器（电网的账由胶水按区块写回）。
    fn on_chunk_unloaded(&self, host: HostSide, event: &mut OnChunkUnloadedEvent<'_>) {
        let level = match host {
            HostSide::Server(host) => event.block_entity.level(&*host),
            HostSide::Client(_) => None,
        };
        if let Some(level) = level {
            self.machines.forget(level, event.pos);
        }
    }
}

#[cfg(test)]
mod tests;
