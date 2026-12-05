//! Java: core/runtime/energy/engine。阶段 2.2 的电网引擎放这里。
//!
//! 这里是引擎的纯算法部件，都不访问世界：
//! - 数值：`energy_amount`、`line_loss`、`energy_mode`、`packet_allowance`
//! - 拓扑：`conductor_registry`（增量维护的登记表、岛、路由缓存）、`conductor_graph`（链压缩的最短路）、
//!   `receiver_contacts`、`route_costs`
//! - 分配和记账：`fair_share`、`domain_distributor`、`network_cell`
//! - 设备：`protection_relay`、`transformer_accounting`、`transformer_batch`
//! - 杂项：`shock_accumulator`、`joule_savings`、`storage_hysteresis`、`fuel_admission`、`energy_timings`
//! - 给发电机和物品充电用（调用方在阶段 3 以后）：`consumable_generation`、`staged_charge`
//! - 外来 FE 用（`EnergyCompatibility` 还没搬）：`bounded_contact_index`
//!
//! 用这些部件的引擎本体在 `../independent_si_energy/`（Java 的 `IndependentSiEnergy`，只有主干），
//! 拓扑队列在 `../topology/`（Java 的 `PlatformTopology`）。没搬的 Java 文件和原因见 PORTING.md 的
//! “电网引擎的纯算法部分”和“引擎本体”。`bench.rs` 只在测试里编译，量的是部件，不是引擎本体。

#[cfg(test)]
pub(crate) mod bench;
pub mod bounded_contact_index;
pub mod conductor_graph;
pub mod conductor_registry;
pub mod consts;
pub mod consumable_generation;
pub mod deferred_entries;
pub mod domain_distributor;
pub mod energy_amount;
pub mod energy_mode;
pub mod energy_timings;
pub mod fair_share;
pub mod fuel_admission;
pub mod hash;
pub mod joule_savings;
pub mod line_loss;
pub mod network_cell;
pub mod packet_allowance;
pub mod protection_relay;
pub mod receiver_contacts;
pub mod route_costs;
pub mod shock_accumulator;
pub mod staged_charge;
pub mod storage_hysteresis;
pub mod transformer_accounting;
pub mod transformer_batch;

pub use energy_amount::{EnergyAmount, EnergyAmountError};
pub use line_loss::{DEFAULT_LINE_LOSS_MODEL, LineLoss};
