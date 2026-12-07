//! 引擎本体的常量。每个常量注明 Java 来源。窗口和上限的常量在 `engine/consts.rs`。

/// 端点条目的“损耗”：不是导线。
// Java: core/runtime/energy/IndependentSiEnergy.java Element（`conductorLoss == -1` for an endpoint）
pub const ENDPOINT_LOSS: i64 = -1;

/// 现在不导通的特殊导线条目的“损耗”。
// Java: IndependentSiEnergy.java Element（“-2 for a special cable that does not conduct now”）、
//       position `if (!cable.conductsNow()) loss = -2L`
pub const SPECIAL_OPEN_LOSS: i64 = -2;

/// 观察到的特殊导线的上限。
// Java: IndependentSiEnergy.java WorldGrid.observeSpecial `specialObserved.size() > 100_000`
pub const SPECIAL_OBSERVED_LIMIT: usize = 100_000;

/// 特殊导线最多有这么多帧的改动在等发布。
// Java: IndependentSiEnergy.java WorldGrid.observeSpecial `specialPending.size() > 4`
pub const SPECIAL_PENDING_FRAMES: usize = 4;

/// 已发布条目的上限。
// Java: IndependentSiEnergy.java WorldGrid.entries `new DeferredEntries<>(104_096, 65_536)`
pub const ENTRIES_PUBLISHED: usize = 104_096;

/// 等待发布的条目的上限。
// Java: IndependentSiEnergy.java WorldGrid.entries（同上，第 2 个实参）
pub const ENTRIES_PENDING: usize = 65_536;

/// 一个窗口的所有入口的搜索权重之和的上限。
// Java: IndependentSiEnergy.java MAX_PLAN_ROUTE_VERTICES
pub const MAX_PLAN_ROUTE_VERTICES: i64 = 800_000;

/// 每个电网每 tick 为过压效果和计量访问导线的次数上限；窗口的汇数按它来定。
// Java: IndependentSiEnergy.java MAX_NATIVE_PATH_VISITS_PER_TICK
pub const MAX_NATIVE_PATH_VISITS_PER_TICK: i64 = 2_000_000;

/// 0.1.11.285：比例线损下一个窗口最多的输送笔数（32 个源 × 32 个汇）。
// Java: IndependentSiEnergy.java PROPORTIONAL_WINDOW_DELIVERIES
pub const PROPORTIONAL_WINDOW_DELIVERIES: usize = 1024;

/// 域条目的键：`7 * 源下标 + 槽位`，槽位 6 表示这个源的所有面合在一起。
// Java: IndependentSiEnergy.java NativeRoutePlan.origins `7L * id + (separate ? output.ordinal() : 6)`
pub const ENTRY_SLOTS: i64 = 7;
pub const ENTRY_SLOT_ALL_FACES: i64 = 6;
