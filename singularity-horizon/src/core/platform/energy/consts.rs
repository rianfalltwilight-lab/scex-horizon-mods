//! 电网胶水的常量。每个常量注明来源。

/// 区块票据等级不超过它时，区块里的方块实体在 tick。
// 来源: Horizon SDK `ChunkTicketLevel::Loaded` 的文档（"32 is block ticking (`BLOCK_TICKING_LEVEL`)"）；
//       Java 版通过 `level.shouldTickBlocksAt(chunk)` 用到同一个界限。
pub const BLOCK_TICKING_LEVEL: u8 = 32;

/// 电网结算在 `level_tick_post` 上的监听优先级：负数，排在默认优先级（0）的模组之后。
// Java: core/runtime/energy/IndependentSiEnergy.java afterLevel `@SubscribeEvent(priority = EventPriority.LOW)`
//       （"Low priority lets other END listeners run first"）
pub const SETTLE_LISTENER_PRIORITY: i32 = -100;

/// 变压器的潜行右键在 `right_click_block` 上的监听优先级：正数，排在默认优先级的模组之前。
/// `lib.rs` 的 `#[listener(priority = 100)]` 写的是同一个数（有测试盯着）。
// Java: core/runtime/energy/IndependentSiEnergy.java interact `@SubscribeEvent(priority = EventPriority.HIGHEST)`
pub const INTERACT_LISTENER_PRIORITY: i32 = 100;
