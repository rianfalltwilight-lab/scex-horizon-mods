//! 自动化（管道、漏斗）从机器的某个面放入、取出物品的规则。
//! Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java
//!       （`canInsertItem`、`canExtractItem`，被 `SidedItemHandler` 和 `WorldlyContainer` 的三个方法调用）、
//!       core/prefab/blockentity/GenericMachineBlockEntity.java（`getSlotsForDirection`）
//!
//! 这些方法在 Java 里是方块实体基类的 protected 方法，子类可以覆盖（比如只开顶面的作物机器）。
//! 这里是 [`SidedItemRules`] trait 的默认方法：一台机器的规则类型写一句
//! `impl SidedItemRules<…> for 它 {}` 就得到基类的行为，要改就覆盖。
//!
//! 基类的规则不看是哪个面：
//! - 放入：输入槽收非电池物品，电池槽收电池，升级槽和输出槽不收，其余槽问机器自己的校验。
//!   槽里已有别的物品、或者已经堆满时不收。
//! - 取出：只有输出槽。
//!
//! Java 的物品 capability（`SidedItemHandler`）对每个面都露出**全部**槽位，靠上面两条规则挡；
//! `getSlotsForDirection` 只给原版的 `WorldlyContainer` 路径用（NeoForge 上注册了 capability 的方块，
//! 漏斗走的是 capability）。Horizon 的 `ModContainer::faces` 要的正是这张表，
//! 见 [`default_slots_for_direction`]。

use mod_api::Direction;

use super::machine_item_handler::{MachineItemHandler, MachineStack, SlotItemRules};
use super::slot_layout::SlotLayout;
use super::slot_type::SlotType;

/// 一台机器对自动化的规则。默认方法是加工机基类的行为。
pub trait SidedItemRules<S: MachineStack, C: ?Sized = ()>: SlotItemRules<S, C> {
    /// 自动化能不能从 `side` 往 `slot` 放 `stack`；`existing` 是槽里现在的物品。
    /// Java: `AbstractProcessingMachineBlockEntity.canInsertItem(slot, stack, side)`
    fn can_insert_item(
        &self,
        cx: &C,
        handler: &MachineItemHandler,
        slot: usize,
        existing: Option<&S>,
        stack: &S,
        side: Option<Direction>,
    ) -> bool {
        let _ = side;
        can_insert_item(self, cx, handler, slot, existing, stack)
    }

    /// 自动化能不能从 `side` 取 `slot`。
    /// Java: `AbstractProcessingMachineBlockEntity.canExtractItem(slot, side)`
    fn can_extract_item(
        &self,
        cx: &C,
        handler: &MachineItemHandler,
        slot: usize,
        side: Option<Direction>,
    ) -> bool {
        let _ = (cx, side);
        can_extract_item(handler, slot)
    }
}

/// 加工机基类的放入规则。
/// Java: `AbstractProcessingMachineBlockEntity.canInsertItem(slot, stack, side)`
pub fn can_insert_item<S: MachineStack, C: ?Sized>(
    rules: &(impl SlotItemRules<S, C> + ?Sized),
    cx: &C,
    handler: &MachineItemHandler,
    slot: usize,
    existing: Option<&S>,
    stack: &S,
) -> bool {
    let Some(kind) = handler.layout().slot_type(slot) else {
        return false;
    };
    if !handler.is_item_valid(rules, cx, slot, stack) {
        return false;
    }
    if let Some(held) = existing {
        // Java 这里用的是 `ItemStack.isSameItem`（不比组件）；组件不同的会在随后的 insertItem 里被退回。
        if !held.same_item(stack) {
            return false;
        }
        if held.count() >= rules.max_stack_size(cx, held) {
            return false;
        }
    }
    match kind {
        SlotType::Input => !rules.is_battery(cx, stack),
        SlotType::Battery => rules.is_battery(cx, stack),
        // “Automation cannot insert into upgrade slots (same as original IC2)”
        SlotType::Upgrade | SlotType::Output => false,
        _ => rules.is_valid_for_slot(cx, slot, stack, kind),
    }
}

/// 加工机基类的取出规则：只有输出槽。
/// Java: `AbstractProcessingMachineBlockEntity.canExtractItem(slot, side)`
#[inline]
pub fn can_extract_item(handler: &MachineItemHandler, slot: usize) -> bool {
    handler.layout().is_type(slot, SlotType::Output)
}

/// 每个面能碰到哪些槽位的默认表：底面是输出槽，顶面是输入槽加电池槽，侧面是除升级槽以外的全部。
/// 注册 `ModContainer::faces` 时用，不在 tick 里调用（会分配）。
///
/// 和 Java 一样按“第一段的起点 + 这种类型的总数”列槽位，所以假定同一种类型的槽位是连续的。
/// Java: `GenericMachineBlockEntity.getSlotsForDirection(side)`
pub fn default_slots_for_direction(layout: &SlotLayout, side: Direction) -> Vec<usize> {
    let run = |kind| {
        let start = layout.start(kind).unwrap_or(0);
        start..start + layout.count(kind)
    };
    match side {
        Direction::Down => run(SlotType::Output).collect(),
        Direction::Up => run(SlotType::Input).chain(run(SlotType::Battery)).collect(),
        _ => (0..layout.total_slots())
            .filter(|&slot| !layout.is_type(slot, SlotType::Upgrade))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::machine_item_handler::testing::{Pile, Rules, stack};
    use super::*;

    impl SidedItemRules<Pile> for Rules {}

    /// 输入 0、输出 1、电池 2、升级 3。
    fn machine() -> MachineItemHandler {
        MachineItemHandler::new(
            SlotLayout::builder()
                .input(1)
                .output(1)
                .battery()
                .upgrade(1)
                .build(),
        )
    }

    fn insert(slot: usize, existing: Option<&Pile>, offered: &Pile) -> bool {
        Rules::default().can_insert_item(&(), &machine(), slot, existing, offered, None)
    }

    // Java: canInsertItem 末尾的 switch：
    //   INPUT -> !isBattery(stack)；BATTERY -> isBattery(stack)；UPGRADE -> false；OUTPUT -> false。
    //   之前还要过 itemHandler.isItemValid（输入槽不收电池和升级）。
    #[test]
    fn automation_feeds_inputs_and_batteries_only() {
        let cobble = stack("cobblestone", 1);
        assert!(insert(0, None, &cobble));
        assert!(!insert(1, None, &cobble));
        assert!(!insert(2, None, &cobble));
        assert!(!insert(3, None, &cobble));

        for battery in ["battery", "redstone", "fe_battery"] {
            let battery = stack(battery, 1);
            assert!(!insert(0, None, &battery));
            assert!(insert(2, None, &battery));
        }

        // “Automation cannot insert into upgrade slots (same as original IC2)”：
        // 升级槽对菜单是有效的（isItemValid），对自动化不开放。
        let upgrade = stack("overclocker_upgrade", 1);
        assert!(machine().is_item_valid(&Rules::default(), &(), 3, &upgrade));
        assert!(!insert(3, None, &upgrade));
        assert!(!insert(0, None, &upgrade));
        // 越界。
        assert!(!insert(9, None, &cobble));
    }

    // Java: canInsertItem 中间的检查：槽里有东西时，`!ItemStack.isSameItem(current, stack)` → false；
    //   `current.getCount() >= current.getMaxStackSize()` → false。
    #[test]
    fn automation_respects_what_the_slot_holds() {
        let cobble = stack("cobblestone", 1);
        assert!(insert(0, Some(&stack("cobblestone", 63)), &cobble));
        assert!(!insert(0, Some(&stack("cobblestone", 64)), &cobble));
        assert!(!insert(0, Some(&stack("stone", 1)), &cobble));
        // 电池的堆叠上限是 1：槽里有一个就不再收。红石可以继续叠。
        assert!(!insert(2, Some(&stack("battery", 1)), &stack("battery", 1)));
        assert!(insert(
            2,
            Some(&stack("redstone", 1)),
            &stack("redstone", 1)
        ));
        // isSameItem 不比组件：这里放行，真正放入时 insertItem 会退回。
        let tagged = Pile {
            tag: 1,
            ..stack("cobblestone", 1)
        };
        assert!(insert(0, Some(&stack("cobblestone", 1)), &tagged));
        let mut held = Some(stack("cobblestone", 1));
        let rest =
            machine().insert_into(&Rules::default(), &(), 0, &mut held, tagged.clone(), false);
        assert_eq!(rest, Some(tagged));
    }

    // Java: canInsertItem 的 `default -> isItemValidForSlot(slot, stack)`（EXTRA、FILTER 等槽）。
    #[test]
    fn other_slots_ask_the_machine() {
        let handler = MachineItemHandler::new(SlotLayout::builder().extra(1).filter(1).build());
        let rules = Rules {
            extra: Some("resin"),
            ..Rules::default()
        };
        let can =
            |slot, item| rules.can_insert_item(&(), &handler, slot, None, &stack(item, 1), None);
        assert!(can(0, "resin"));
        assert!(!can(0, "dirt"));
        assert!(can(1, "dirt"));
    }

    // Java: canExtractItem = `type == SlotType.OUTPUT`，不看面。
    #[test]
    fn automation_takes_from_outputs_only() {
        let (machine, rules) = (machine(), Rules::default());
        for side in [
            None,
            Some(Direction::Down),
            Some(Direction::Up),
            Some(Direction::East),
        ] {
            assert!(!rules.can_extract_item(&(), &machine, 0, side));
            assert!(rules.can_extract_item(&(), &machine, 1, side));
            assert!(!rules.can_extract_item(&(), &machine, 2, side));
            assert!(!rules.can_extract_item(&(), &machine, 3, side));
            assert!(!rules.can_extract_item(&(), &machine, 9, side));
        }
    }

    // Java: GenericMachineBlockEntity.getSlotsForDirection：
    //   DOWN -> 输出槽；UP -> 输入槽 + 电池槽；其余 -> 除升级槽以外的全部。
    //   按源码手算：输入 2（0、1）、输出 2（2、3）、电池 1（4）、升级 4（5–8）。
    #[test]
    fn default_faces_match_the_generic_machine() {
        let layout = SlotLayout::builder()
            .input(2)
            .output(2)
            .battery()
            .upgrade(4)
            .build();
        assert_eq!(
            default_slots_for_direction(&layout, Direction::Down),
            [2, 3]
        );
        assert_eq!(
            default_slots_for_direction(&layout, Direction::Up),
            [0, 1, 4]
        );
        for side in [
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
        ] {
            assert_eq!(default_slots_for_direction(&layout, side), [0, 1, 2, 3, 4]);
        }
        // 没有输出槽、没有电池槽的布局：对应的面是空的。
        let layout = SlotLayout::builder().input(1).build();
        assert!(default_slots_for_direction(&layout, Direction::Down).is_empty());
        assert_eq!(default_slots_for_direction(&layout, Direction::Up), [0]);
    }
}
