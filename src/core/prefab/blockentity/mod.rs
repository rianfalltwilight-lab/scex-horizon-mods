//! Java: core/prefab/blockentity（方块实体基类）。
//!
//! - `energy_block`：所有 EU 方块实体共有的能量状态（`AbstractEnergyBlockEntity`）。
//! - `standard_machine`：标准加工机的状态和 tick 流程
//!   （`AbstractProcessingMachineBlockEntity` + `AbstractStandardMachineBlockEntity`，没有升级的部分）。
//! - `machine_part`：把上面两个接到 Horizon 的 `BlockEntityPart` 上的胶水。
//!
//! 还没搬的基类：发电机、储能、导线、热能、动能、储罐、多方块（各自跟对应的功能阶段走）。

pub mod consts;
pub mod energy_block;
pub mod machine_part;
pub mod standard_machine;

pub use energy_block::{EnergyBlock, EnergyKeys};
pub use machine_part::{MachineTable, StandardMachineKind};
pub use standard_machine::{
    MachineKeys, StandardMachine, StandardMachineSpec, StandardWork, TickInput, TickOutput,
};
