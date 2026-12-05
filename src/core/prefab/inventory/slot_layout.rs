//! 机器物品栏的槽位布局：按顺序排开的若干段，每段是同一种类型的连续槽位。
//! Java: core/prefab/inventory/SlotLayout.java（含它实现的 `core/api/machine/ISlotLayout`）
//!
//! 布局在机器类型创建时建一次，之后只读。Java 每次查“这个槽是什么类型”都线性找段；这里建好时
//! 就把每个槽的类型、每种类型的首段起点和总数存下来，查询都是一次按下标取值，不分配。
//!
//! Java 用 `-1` / `null` 表示“没有”，这里用 `None`。
//!
//! 没有搬：`fromISlotLayout`（`ISlotLayout` 接口并进了这个类型）。

use std::ops::Range;

use super::slot_type::SlotType;

/// 布局里的一段。Java: `SlotLayout.SlotRange`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlotRange {
    /// Java: `type`
    pub kind: SlotType,
    /// 第一个槽位的下标。Java: `start`
    pub start: usize,
    /// 槽位个数。Java: `count`
    pub count: usize,
}

impl SlotRange {
    /// Java: `contains(slot)`
    #[inline]
    pub const fn contains(&self, slot: usize) -> bool {
        slot >= self.start && slot < self.start + self.count
    }

    /// 段里第 `index` 个槽位的下标；越界时 Java 返回 `-1`。Java: `get(index)`
    #[inline]
    pub const fn get(&self, index: usize) -> Option<usize> {
        if index < self.count {
            Some(self.start + index)
        } else {
            None
        }
    }

    /// 这一段的所有槽位下标。
    #[inline]
    pub const fn slots(&self) -> Range<usize> {
        self.start..self.start + self.count
    }
}

/// “没有这种类型”的起点标记。
const NO_START: usize = usize::MAX;

/// 槽位布局。Java: `SlotLayout`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotLayout {
    /// 按建造顺序的各段。Java: `ranges`
    ranges: Box<[SlotRange]>,
    /// 每个槽位的类型，下标是槽位。
    kinds: Box<[SlotType]>,
    /// 每种类型第一段的起点，下标是 `SlotType as usize`；没有这种类型时是 [`NO_START`]。
    starts: [usize; SlotType::COUNT],
    /// 每种类型的槽位总数（所有段加起来）。
    counts: [usize; SlotType::COUNT],
}

impl SlotLayout {
    /// Java: `SlotLayout.builder()`
    #[inline]
    pub fn builder() -> SlotLayoutBuilder {
        SlotLayoutBuilder::default()
    }

    /// Java: `getTotalSlots()` / `getTotalCount()`
    #[inline]
    pub fn total_slots(&self) -> usize {
        self.kinds.len()
    }

    /// 这种类型的第一段。Java: `getRange(type)`
    #[inline]
    pub fn range(&self, kind: SlotType) -> Option<SlotRange> {
        self.ranges(kind).next()
    }

    /// 这种类型的所有段，按建造顺序。Java: `getRanges(type)`
    #[inline]
    pub fn ranges(&self, kind: SlotType) -> impl Iterator<Item = SlotRange> + '_ {
        self.ranges
            .iter()
            .copied()
            .filter(move |range| range.kind == kind)
    }

    /// 这种类型的槽位总数。Java: `getCount(type)`
    #[inline]
    pub fn count(&self, kind: SlotType) -> usize {
        self.counts[kind as usize]
    }

    /// 这种类型第一段的起点；没有这种类型时 Java 返回 `-1`。Java: `getStart(type)`
    #[inline]
    pub fn start(&self, kind: SlotType) -> Option<usize> {
        let start = self.starts[kind as usize];
        (start != NO_START).then_some(start)
    }

    /// 槽位的类型；越界时 Java 返回 `null`。Java: `getInternalSlotType(slot)` / `getType(slot)`
    #[inline]
    pub fn slot_type(&self, slot: usize) -> Option<SlotType> {
        self.kinds.get(slot).copied()
    }

    /// Java: `isType(slot, type)`
    #[inline]
    pub fn is_type(&self, slot: usize, kind: SlotType) -> bool {
        self.slot_type(slot) == Some(kind)
    }

    /// 这种类型的所有槽位下标，按段的顺序。Java: `getSlotsOfType(type)`（Java 每次新建数组）
    #[inline]
    pub fn slots_of_type(&self, kind: SlotType) -> impl Iterator<Item = usize> + '_ {
        self.ranges(kind).flat_map(|range| range.slots())
    }

    /// Java: `getAllRanges()`
    #[inline]
    pub fn all_ranges(&self) -> &[SlotRange] {
        &self.ranges
    }

    /// 建布局时提到过这种类型（哪怕个数是 0）。Java: `hasType(type)`
    #[inline]
    pub fn has_type(&self, kind: SlotType) -> bool {
        self.starts[kind as usize] != NO_START
    }

    /// Java: `getInputSlots()`
    #[inline]
    pub fn input_slots(&self) -> impl Iterator<Item = usize> + '_ {
        self.slots_of_type(SlotType::Input)
    }

    /// Java: `getOutputSlots()`
    #[inline]
    pub fn output_slots(&self) -> impl Iterator<Item = usize> + '_ {
        self.slots_of_type(SlotType::Output)
    }

    /// Java: `getBatterySlots()`
    #[inline]
    pub fn battery_slots(&self) -> impl Iterator<Item = usize> + '_ {
        self.slots_of_type(SlotType::Battery)
    }

    /// Java: `getUpgradeSlots()`
    #[inline]
    pub fn upgrade_slots(&self) -> impl Iterator<Item = usize> + '_ {
        self.slots_of_type(SlotType::Upgrade)
    }

    /// Java: `getInputCount()`
    #[inline]
    pub fn input_count(&self) -> usize {
        self.count(SlotType::Input)
    }

    /// Java: `getOutputCount()`
    #[inline]
    pub fn output_count(&self) -> usize {
        self.count(SlotType::Output)
    }

    /// Java: `getBatteryCount()`
    #[inline]
    pub fn battery_count(&self) -> usize {
        self.count(SlotType::Battery)
    }

    /// Java: `getUpgradeCount()`
    #[inline]
    pub fn upgrade_count(&self) -> usize {
        self.count(SlotType::Upgrade)
    }
}

/// Java: `SlotLayout.Builder`。方法名和 Java 相同；Java 靠重载区分“一个”和“若干个”的地方，
/// 这里带个数的版本加 `_n` 后缀。
#[derive(Clone, Debug, Default)]
pub struct SlotLayoutBuilder {
    entries: Vec<(SlotType, usize)>,
}

impl SlotLayoutBuilder {
    #[inline]
    fn add(mut self, kind: SlotType, count: usize) -> Self {
        self.entries.push((kind, count));
        self
    }

    /// Java: `input(count)`
    pub fn input(self, count: usize) -> Self {
        self.add(SlotType::Input, count)
    }

    /// Java: `output(count)`
    pub fn output(self, count: usize) -> Self {
        self.add(SlotType::Output, count)
    }

    /// Java: `battery()`
    pub fn battery(self) -> Self {
        self.add(SlotType::Battery, 1)
    }

    /// Java: `fluidInput(count)`
    pub fn fluid_input(self, count: usize) -> Self {
        self.add(SlotType::FluidInput, count)
    }

    /// Java: `fluidOutput(count)`
    pub fn fluid_output(self, count: usize) -> Self {
        self.add(SlotType::FluidOutput, count)
    }

    /// Java: `upgrade(count)`
    pub fn upgrade(self, count: usize) -> Self {
        self.add(SlotType::Upgrade, count)
    }

    /// Java: `extra(count)`
    pub fn extra(self, count: usize) -> Self {
        self.add(SlotType::Extra, count)
    }

    /// Java: `rotor()`
    pub fn rotor(self) -> Self {
        self.add(SlotType::Rotor, 1)
    }

    /// Java: `turbine()`
    pub fn turbine(self) -> Self {
        self.add(SlotType::Turbine, 1)
    }

    /// Java: `reactor(count)`
    pub fn reactor(self, count: usize) -> Self {
        self.add(SlotType::Reactor, count)
    }

    /// Java: `coil()`
    pub fn coil(self) -> Self {
        self.coil_n(1)
    }

    /// Java: `coil(count)`
    pub fn coil_n(self, count: usize) -> Self {
        self.add(SlotType::Coil, count)
    }

    /// Java: `heating()`
    pub fn heating(self) -> Self {
        self.add(SlotType::Heating, 1)
    }

    /// Java: `fuel()`
    pub fn fuel(self) -> Self {
        self.fuel_n(1)
    }

    /// Java: `fuel(count)`
    pub fn fuel_n(self, count: usize) -> Self {
        self.add(SlotType::Fuel, count)
    }

    /// Java: `memory()`
    pub fn memory(self) -> Self {
        self.add(SlotType::Memory, 1)
    }

    /// Java: `tool()`
    pub fn tool(self) -> Self {
        self.add(SlotType::Tool, 1)
    }

    /// Java: `nuclear(count)`
    pub fn nuclear(self, count: usize) -> Self {
        self.add(SlotType::Nuclear, count)
    }

    /// Java: `drill()`
    pub fn drill(self) -> Self {
        self.add(SlotType::Drill, 1)
    }

    /// Java: `scanner()`
    pub fn scanner(self) -> Self {
        self.add(SlotType::Scanner, 1)
    }

    /// Java: `miningPipe()`
    pub fn mining_pipe(self) -> Self {
        self.add(SlotType::MiningPipe, 1)
    }

    /// Java: `filter(count)`
    pub fn filter(self, count: usize) -> Self {
        self.add(SlotType::Filter, count)
    }

    /// Java: `heatConductor()`
    pub fn heat_conductor(self) -> Self {
        self.heat_conductor_n(1)
    }

    /// Java: `heatConductor(count)`
    pub fn heat_conductor_n(self, count: usize) -> Self {
        self.add(SlotType::HeatConductor, count)
    }

    /// Java: `rtgPellet()`
    pub fn rtg_pellet(self) -> Self {
        self.rtg_pellet_n(1)
    }

    /// Java: `rtgPellet(count)`
    pub fn rtg_pellet_n(self, count: usize) -> Self {
        self.add(SlotType::RtgPellet, count)
    }

    /// Java: `build()`（`SlotLayout` 的私有构造函数）
    pub fn build(self) -> SlotLayout {
        let mut ranges = Vec::with_capacity(self.entries.len());
        let mut kinds = Vec::new();
        let mut starts = [NO_START; SlotType::COUNT];
        let mut counts = [0; SlotType::COUNT];
        for (kind, count) in self.entries {
            let start = kinds.len();
            ranges.push(SlotRange { kind, start, count });
            kinds.resize(start + count, kind);
            if starts[kind as usize] == NO_START {
                starts[kind as usize] = start;
            }
            counts[kind as usize] += count;
        }
        SlotLayout {
            ranges: ranges.into_boxed_slice(),
            kinds: kinds.into_boxed_slice(),
            starts,
            counts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots(layout: &SlotLayout, kind: SlotType) -> Vec<usize> {
        layout.slots_of_type(kind).collect()
    }

    // Java GameTest: Round1138GameTests.recipeFitCheckAgreesWithThePreparedPlan
    //   `SlotLayout.builder().input(1).output(3).build()`：4 个槽，输入是 0，输出是 1、2、3
    //   （测试里对 0..4 的槽位操作，输出槽数组是 {1}、{1, 2}、{1, 2, 3}）。
    #[test]
    fn ranges_are_laid_out_in_builder_order() {
        let layout = SlotLayout::builder().input(1).output(3).build();
        assert_eq!(layout.total_slots(), 4);
        assert_eq!(slots(&layout, SlotType::Input), [0]);
        assert_eq!(slots(&layout, SlotType::Output), [1, 2, 3]);
        assert_eq!(layout.slot_type(0), Some(SlotType::Input));
        assert_eq!(layout.slot_type(3), Some(SlotType::Output));
        // Java: getTypeInternal 越界返回 null。
        assert_eq!(layout.slot_type(4), None);
        assert_eq!(
            layout.all_ranges(),
            [
                SlotRange {
                    kind: SlotType::Input,
                    start: 0,
                    count: 1
                },
                SlotRange {
                    kind: SlotType::Output,
                    start: 1,
                    count: 3
                },
            ]
        );
    }

    // Java: example.sicore.FluidMachine `SlotLayout.builder().extra(1).output(1).build()`；
    // Java GameTest: ResinCollectorGameTests…（`getLayout().getInternalSlotType(0) == SlotType.EXTRA`）。
    #[test]
    fn extra_then_output() {
        let layout = SlotLayout::builder().extra(1).output(1).build();
        assert_eq!(layout.total_slots(), 2);
        assert_eq!(layout.slot_type(0), Some(SlotType::Extra));
        assert_eq!(layout.slot_type(1), Some(SlotType::Output));
        assert!(layout.is_type(0, SlotType::Extra));
        assert!(!layout.is_type(0, SlotType::Output));
        assert!(!layout.is_type(9, SlotType::Extra));
    }

    // Java: getStart 没有这种类型时返回 -1；getCount 返回 0；hasType 为 false；getRange 为 null。
    //   一个典型的加工机布局：输入、输出、电池、4 个升级。
    #[test]
    fn starts_counts_and_missing_types() {
        let layout = SlotLayout::builder()
            .input(1)
            .output(1)
            .battery()
            .upgrade(4)
            .build();
        assert_eq!(layout.total_slots(), 7);
        assert_eq!(layout.start(SlotType::Input), Some(0));
        assert_eq!(layout.start(SlotType::Output), Some(1));
        assert_eq!(layout.start(SlotType::Battery), Some(2));
        assert_eq!(layout.start(SlotType::Upgrade), Some(3));
        assert_eq!(
            (
                layout.input_count(),
                layout.output_count(),
                layout.battery_count(),
                layout.upgrade_count()
            ),
            (1, 1, 1, 4)
        );
        assert_eq!(layout.input_slots().collect::<Vec<_>>(), [0]);
        assert_eq!(layout.output_slots().collect::<Vec<_>>(), [1]);
        assert_eq!(layout.battery_slots().collect::<Vec<_>>(), [2]);
        assert_eq!(layout.upgrade_slots().collect::<Vec<_>>(), [3, 4, 5, 6]);

        assert_eq!(layout.start(SlotType::Reactor), None);
        assert_eq!(layout.count(SlotType::Reactor), 0);
        assert!(!layout.has_type(SlotType::Reactor));
        assert_eq!(layout.range(SlotType::Reactor), None);
        assert!(slots(&layout, SlotType::Reactor).is_empty());
        assert!(layout.has_type(SlotType::Upgrade));
    }

    // Java: 同一种类型可以有多段：getRange / getStart 给第一段，getCount 是各段之和，
    //   getSlotsOfType 按段的顺序列出。
    #[test]
    fn a_type_may_have_several_ranges() {
        let layout = SlotLayout::builder().input(2).output(1).input(1).build();
        assert_eq!(layout.total_slots(), 4);
        assert_eq!(layout.count(SlotType::Input), 3);
        assert_eq!(layout.start(SlotType::Input), Some(0));
        assert_eq!(
            layout.range(SlotType::Input),
            Some(SlotRange {
                kind: SlotType::Input,
                start: 0,
                count: 2
            })
        );
        assert_eq!(layout.ranges(SlotType::Input).count(), 2);
        assert_eq!(slots(&layout, SlotType::Input), [0, 1, 3]);
        assert_eq!(layout.slot_type(2), Some(SlotType::Output));
        assert_eq!(layout.slot_type(3), Some(SlotType::Input));
    }

    // Java: Builder 不检查个数：`input(0)` 也登记一段（hasType 为 true，getStart 是当时的下标）。
    #[test]
    fn an_empty_range_is_still_registered() {
        let layout = SlotLayout::builder().output(2).input(0).build();
        assert_eq!(layout.total_slots(), 2);
        assert!(layout.has_type(SlotType::Input));
        assert_eq!(layout.start(SlotType::Input), Some(2));
        assert_eq!(layout.count(SlotType::Input), 0);
        assert!(slots(&layout, SlotType::Input).is_empty());
    }

    // Java: Builder 的每个方法登记的类型和个数（无参数的版本是 1 个）。
    #[test]
    fn builder_methods_map_to_their_types() {
        let layout = SlotLayout::builder()
            .fluid_input(1)
            .fluid_output(2)
            .rotor()
            .turbine()
            .reactor(54)
            .coil()
            .coil_n(2)
            .heating()
            .fuel()
            .fuel_n(3)
            .memory()
            .tool()
            .nuclear(4)
            .drill()
            .scanner()
            .mining_pipe()
            .filter(9)
            .heat_conductor()
            .heat_conductor_n(2)
            .rtg_pellet()
            .rtg_pellet_n(6)
            .build();
        let expected = [
            (SlotType::FluidInput, 1),
            (SlotType::FluidOutput, 2),
            (SlotType::Rotor, 1),
            (SlotType::Turbine, 1),
            (SlotType::Reactor, 54),
            (SlotType::Coil, 3),
            (SlotType::Heating, 1),
            (SlotType::Fuel, 4),
            (SlotType::Memory, 1),
            (SlotType::Tool, 1),
            (SlotType::Nuclear, 4),
            (SlotType::Drill, 1),
            (SlotType::Scanner, 1),
            (SlotType::MiningPipe, 1),
            (SlotType::Filter, 9),
            (SlotType::HeatConductor, 3),
            (SlotType::RtgPellet, 7),
        ];
        for (kind, count) in expected {
            assert_eq!(layout.count(kind), count, "{kind}");
        }
        assert_eq!(
            layout.total_slots(),
            expected.iter().map(|(_, count)| count).sum::<usize>()
        );
    }

    // Java: SlotRange.contains / get（越界返回 -1）。
    #[test]
    fn slot_range_helpers() {
        let range = SlotRange {
            kind: SlotType::Output,
            start: 3,
            count: 2,
        };
        assert!(!range.contains(2));
        assert!(range.contains(3) && range.contains(4));
        assert!(!range.contains(5));
        assert_eq!(range.get(0), Some(3));
        assert_eq!(range.get(1), Some(4));
        assert_eq!(range.get(2), None);
        assert_eq!(range.slots(), 3..5);
    }
}
