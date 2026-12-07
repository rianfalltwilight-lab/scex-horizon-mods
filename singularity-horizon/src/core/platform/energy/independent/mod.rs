//! 独立变压器和特殊导线：`core/mixin` 在 Horizon 上的替代。
//! Java: core/platform/neoforge/energy/IndependentSubstitutions.java、IndependentTransformerFactory.java、
//!       IndependentCableFactory.java、IndependentTransformerBlockEntity.java、
//!       IndependentSpecialCableBlockEntity.java，以及 core/mixin/energy/IndependentChunkMixin.java
//!
//! Java 用一个 mixin 做三件事，Horizon 上各有对应：
//! 1. `setBlockState` 之后通知拓扑 → `block_changed` hook（第六段已经接好）。
//! 2. 把变压器和特殊导线方块的 `newBlockEntity` 换成独立实现 → 不需要换：这些方块实体类型由本模组
//!    声明，初始数据由 Part 的 `block_entity` 给（`parts.rs`），哪些方块是它们记在
//!    [`IndependentSubstitutions`] 和电网的方块登记表里。
//! 3. 不给独立实现挂 ticker → 反过来：Horizon 没有方块实体的存档钩子（PORTING.md 缺口 13），它们的
//!    Part 要 tick，把引擎那边变了的状态写进存档数据；没变的 tick 回答 `Unchanged`。
//!
//! - `substitutions.rs`、`transformer.rs`、`special_cable.rs`：纯逻辑，有测试。
//! - `tiles.rs`：活着的变压器和特殊导线（Java 的方块实体对象），由胶水持有。
//! - `parts.rs`：接到 Horizon 的 `BlockEntityPart` 和 `right_click_block` 上，只过了编译。

pub mod consts;
pub mod parts;
pub mod special_cable;
pub mod substitutions;
pub mod tiles;
pub mod transformer;

pub use special_cable::{Alarm, IndependentSpecialCable, Report, lowest_cable_limit};
pub use substitutions::{
    CableEntry, CableKind, IndependentSubstitutions, SubstitutionError, TransformerEntry,
};
pub use tiles::{CableTick, IndependentTiles, TransformerInput, TransformerTick};
pub use transformer::IndependentTransformer;
