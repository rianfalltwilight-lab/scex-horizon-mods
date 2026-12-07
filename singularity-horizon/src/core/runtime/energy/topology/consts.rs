//! 拓扑跟踪的常量。每个常量注明 Java 来源。

// 导体六个面全开的掩码 `ALL_FACES` 在 `engine/consts.rs`（Java: ConductorRegistry.ALL_FACES = 63），
// 这里不再定义第二份。

/// 每个维度最多多少个导体节点。
// Java: core/runtime/energy/IndependentSiEnergy.java 构造函数
//       `new PlatformTopology(server, EnergyNodeRegistry.conductors(), 100_000, 32, 65_536, 4096, this)`
pub const ENGINE_MAXIMUM_NODES: usize = 100_000;

/// 改动队列最多多少项；超过就压缩成每个区块一项，还超过就重建整个维度的索引。
// Java: core/runtime/energy/IndependentSiEnergy.java 构造函数（同上，第 5 个实参）
pub const ENGINE_MAXIMUM_QUEUED: usize = 65_536;

/// 每个服务器 tick 的工作量：取出一项改动算 1，区块扫描里每多采样一个位置算 1。
// Java: core/runtime/energy/IndependentSiEnergy.java 构造函数（同上，第 6 个实参）
pub const ENGINE_WORK_PER_TICK: u32 = 4096;

/// 节点上限的最大合法值。
// Java: core/platform/neoforge/energy/PlatformTopology.java 构造函数
//       `maximumNodes > (Integer.MAX_VALUE - 1) / 6` 抛 IllegalArgumentException
pub const MAXIMUM_NODES_LIMIT: usize = (i32::MAX as usize - 1) / 6;

/// 被隔离的区块隔多少 tick 重试一次。
// Java: PlatformTopology.java quarantine `server.getTickCount() + 20`，pumpRecovery 里同一个 20
pub const QUARANTINE_RETRY_TICKS: i64 = 20;

/// 出错重建的退避：第一次之后等 20 tick，每次翻倍。
// Java: PlatformTopology.java rebuild `Math.min(1200L, 20L << Math.min(6, backoff[0] - 1))`
pub const REBUILD_BACKOFF_FIRST_TICKS: i64 = 20;
/// 退避最多翻倍 6 次（20 << 6 = 1280，再被 1200 截住）。
// Java: PlatformTopology.java rebuild（同上）
pub const REBUILD_BACKOFF_MAX_SHIFT: i64 = 6;
/// 退避的上限。
// Java: PlatformTopology.java rebuild（同上）
pub const REBUILD_BACKOFF_MAX_TICKS: i64 = 1200;
/// 这么久没有重建过，退避从头算。
// Java: PlatformTopology.java rebuild `if (now - backoff[1] > 6000) backoff[0] = 0`
pub const REBUILD_BACKOFF_FORGET_TICKS: i64 = 6000;

/// 区块票据等级不大于这个值的区块可以访问（`FullChunkStatus` 不是 `INACCESSIBLE`）。
// Java: PlatformTopology.java onTicketLevel `ChunkLevel.fullStatus(level) != FullChunkStatus.INACCESSIBLE`
// 原版 1.21.1 `ChunkLevel.FULL_CHUNK_LEVEL = 33`；Horizon 的 `ChunkTicketLevel::Loaded` 文档写的是同一个数。
pub const FULL_CHUNK_LEVEL: u8 = 33;

/// 引擎的拓扑给每个快照缓存多少个路由源。
// Java: core/runtime/energy/IndependentSiEnergy.java 构造函数（同上，第 4 个实参）
pub const ENGINE_MAXIMUM_SOURCES: usize = 32;

/// 重建开始时记下的原因。
// Java: PlatformTopology.java beginRecovery `lastRecovery = "Topology queue coalesced into bounded level rebuild"`
pub const RECOVERY_REASON_OVERFLOW: &str = "Topology queue coalesced into bounded level rebuild";

// 六个方向的偏移不在这里：`Position::adjacent(face)` 按 `Direction` 的序号（下、上、北、南、西、东）给邻居。
