//! 电网引擎接到 Horizon 上的那一层胶水。
//! Java: core/platform/neoforge/energy/PlatformTopology.java 的事件订阅、
//!       core/runtime/energy/IndependentSiEnergy.java 的 `install` / `attach` / `stopped`、
//!       core/api/energy/EnergyNodeRegistry.java
//!
//! 引擎本身（`runtime/energy/independent_si_energy`、`runtime/energy/topology`）不认识 Horizon；
//! 这里把 Horizon 的事件和读数接上去：
//!
//! - `levels.rs`：三种 hook 给维度的写法统一成一个键。
//! - `node_registry.rs`：哪些方块归引擎管。
//! - `world.rs`：胶水读写世界用的两个 trait、它们在游戏里的实现、引擎看到的世界。
//! - `glue.rs`：每个事件做什么（纯逻辑，有测试）。
//! - `hooks.rs`：全局状态和 `lib.rs` 调用的入口。
//!
//! - `independent/`：独立变压器和特殊导线（Java 的 `Independent*` 五个文件，`core/mixin` 的替代）。
//! - `effects.rs`：过压效果（熔线、剥绝缘、电击、受电端爆炸）在世界里的那一半；
//!   `small_blast_field.rs` 是爆炸的伤害场（Java `SmallBlastField`）；`effect_host.rs` 是它们用到的
//!   Horizon 调用（只过了编译）。
//!
//! 外来 FE（`EnergyCompatibility`）还没搬，见 PORTING.md。

pub mod consts;
pub mod effect_host;
pub mod effects;
pub mod glue;
pub mod hooks;
pub mod independent;
pub mod levels;
pub mod node_registry;
pub mod small_blast_field;
#[cfg(test)]
mod tests;
pub mod world;

pub use effects::{EffectBatch, EffectJob, EffectWorld, OverloadBlastLog, apply_effects};
pub use glue::{CableReport, EnergyGlue, Losses, WriteBack, write_back};
pub use levels::{LevelId, Levels};
pub use node_registry::{NodeProfile, NodeRegistry, NodeRegistryError, NodeRole};
pub use world::{WorldReads, WorldWrites};
