//! Java: core/runtime/energy/grid
//!
//! Java 包里有三个文件（2026-12-05 第八段收尾时逐个定了去向）：
//! - `EnergyNetGlobal`：静态入口。不依赖世界的换算在 `energy_net_global.rs`。其余方法是找到这个
//!   世界的引擎再转过去：
//!   - `addTile` / `removeTile` 的等价物是 `platform::energy::hooks::publish` / `forget`（端点自己报）；
//!   - `getTile`、`getNodeStats`、`getCurrentTickNodeStats`、`getConnections`、`sourceHasReachableSinks`
//!     只有工具和诊断在用（EU 表、检测器、能源终端的 `NetworkWalker`、`PowerDiagnosis`、套装），
//!     而且要引擎的计量（`NodeStats`），计量还没搬。随这些工具（阶段 3.1 的 EU 表、阶段 4）一起做。
//! - `GridEventHandler`：把 `EnergyTileLoadEvent` / `EnergyTileUnloadEvent` 转给 `EnergyNetGlobal`，并在
//!   第一次调用时 `IndependentSiEnergy.install()`。Horizon 没有模组自建的事件总线：安装在
//!   `hooks::server_about_to_start`，加载 / 卸载就是端点调 `publish` / `forget`，没有东西要搬。
//! - `FECompatTile`：把别的模组的 FE 方块包成电网的接收方，每次调用都重新查目标方块的 capability
//!   （AE2 网络 → `EUApi.SIDED` → `ILongEnergyStorage` → FE → `EnergyCompatibility.findEuStorage`）。
//!   它是“外来 FE”这一整块（`EnergyCompatibility`、`ForeignEndpoint`、`FECompatAPIImpl`、引擎里的外来
//!   接触点，接触点表 `engine::bounded_contact_index` 已经搬了）的一部分，和那一块一起做；Horizon 这边
//!   查的是 `mod_api::ENERGY`，AE2 那一层没有对应。

pub mod energy_net_global;
