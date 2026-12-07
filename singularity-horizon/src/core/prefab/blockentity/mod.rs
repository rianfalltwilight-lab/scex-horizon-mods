//! Java: core/prefab/blockentity（方块实体基类）。
//!
//! - `energy_block`：所有 EU 方块实体共有的能量状态（`AbstractEnergyBlockEntity`）。
//! - `standard_machine`：标准加工机的状态和 tick 流程
//!   （`AbstractProcessingMachineBlockEntity` + `AbstractStandardMachineBlockEntity`，没有升级的部分）。
//! - `machine_part`：把上面两个接到 Horizon 的 `BlockEntityPart` 上的胶水。
//! - `energy_storage`：储能方块（`AbstractEnergyStorageBlockEntity`，没有电池组和充放电槽）。
//! - `storage_port`：储能方块对外能量端口的状态读写（`EnergyPortAccess` 的正式实现）。
//! - `wire`：普通线缆（`AbstractWireBlockEntity` + `mio_icif_wire` 的存档键）和电网的面掩码。
//!
//! 还没搬的基类：发电机、热能、动能、储罐、多方块（各自跟对应的功能阶段走）。

pub mod consts;
pub mod energy_block;
pub mod energy_storage;
pub mod machine_part;
pub mod standard_machine;
pub mod storage_port;
pub mod wire;

pub use energy_block::{EnergyBlock, EnergyKeys};
pub use energy_storage::{EnergyStorageBlock, StorageSpec, StorageTickInput};
pub use machine_part::{GridTickOutput, MachineTable, StandardMachineKind};
pub use standard_machine::{
    BufferRule, MachineKeys, StandardMachine, StandardMachineSpec, StandardWork, TickInput,
    TickOutput,
};
pub use wire::WireState;
