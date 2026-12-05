//! Java: core/runtime/energy/grid
//!
//! Java 包里有三个文件：
//! - `EnergyNetGlobal`：静态入口。不依赖世界的换算在 `energy_net_global.rs`；其余方法转给引擎本体
//!   （`IndependentSiEnergy`），还没有移植。
//! - `GridEventHandler`：把 `EnergyTileLoadEvent` / `EnergyTileUnloadEvent` 转给 `EnergyNetGlobal`。
//!   Horizon 没有模组自建的事件总线，方块实体加载和卸载时直接调引擎的登记函数就行，没有东西要搬。
//! - `FECompatTile`：把别的模组的 FE 方块包成电网的接收方。它每次调用都要查世界里的 capability
//!   （Horizon 的 `mod_api::ENERGY`），属于引擎和世界之间的胶水，和引擎本体一起做。

pub mod energy_net_global;
