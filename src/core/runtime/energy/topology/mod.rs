//! 拓扑跟踪：把世界里的事件（区块加载 / 卸载、方块变化）变成导线索引的改动。
//!
//! Java: core/platform/neoforge/energy/PlatformTopology.java。docs/dependencies.md 5.3 的拆法：
//! `PlatformTopology` 是引擎的一部分，所以放在 `runtime/energy` 下面，不在 `platform` 里。
//!
//! - `consts`：队列、工作量、退避的常量。
//! - `linked_map`：按插入顺序遍历的哈希表（Java 的 `LinkedHashMap`），改动队列用它合并改动。
//! - `platform_topology`：改动队列本身，纯逻辑，世界的读数和观察者回调通过 `TopologyHost` 给。
//!   类型和事件入口在 `platform_topology.rs`，队列的进出和就绪查询在 `queue.rs`，执行在 `drain.rs`。

pub mod consts;
pub mod linked_map;
pub mod platform_topology;

pub use platform_topology::{
    Chunk, ChunkToken, PlatformTopology, Sampled, TopologyError, TopologyHost,
};
