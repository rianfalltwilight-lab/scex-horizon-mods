//! EU 对外的 capability：别的模组（和本模组的附属）通过它给一个方块的某个面送 EU、取 EU。
//! Java: core/api/energy/storage/EUApi.java、IEUEnergyStorage.java、ILongEnergyStorage.java
//!
//! 和 Java 接口的差别来自 Horizon 的 capability 约定（`docs/modding/src/concepts/capabilities.md`）：
//! - 没有 `simulate` 参数。写操作在事务里做，想试一下就让事务 `Err` 回滚。
//! - 处理器不持有游戏状态，每次调用都拿到 `host`。
//! - EU 数量是 `i64`，和 Java 的 `long` 一一对应；`<= 0` 的请求量当成 0。
//!
//! Java 的 `IEUEnergyStorage` 继承 `ILongEnergyStorage` 再继承 NeoForge 的 `IEnergyStorage`，所以
//! 一个对象同时回答 EU 和 FE。Horizon 的 FE capability（`mod_api::ENERGY`）是另一个 trait
//! （`EnergyHandler`，`u32`），FE 那一面由 `core/runtime/energy/energy_port.rs` 的 `FePort` 回答。
//!
//! 没有搬：`EUApi.CREATIVE`、`EUApi.EMPTY`（还没有使用方）、物品 capability `EUApi.ITEM`
//! （随电池物品做）、`ILongEnergyStorage.ENTITY` / `ITEM`。

use mod_api::{CapabilityKey, ServerHost, Transaction};

use crate::core::api::energy::consts::{LONG_ENERGY_STORAGE, SIDED_EU_ENERGY_STORAGE};

use super::CableTier;

/// 一个方块的一个面上的 EU 储能。Java: `IEUEnergyStorage`（含 `ILongEnergyStorage` 的四个方法）
pub trait EuEnergyHandler: Send + Sync {
    /// 现在存着多少整数 EU。Java: `getAmount()`
    fn amount(&self, host: &mut dyn ServerHost) -> i64;

    /// 最多能存多少 EU。Java: `getCapacity()`
    fn capacity(&self, host: &mut dyn ServerHost) -> i64;

    /// 这个面能不能接 `cable_tier` 等级的线。Java: `canConnect(CableTier)`
    fn can_connect(&self, host: &mut dyn ServerHost, cable_tier: CableTier) -> bool;

    /// 按等级的内部名查（`"lv"`、`"mv"`……）；不认识的名字是 `false`。
    /// Java: `canConnect(String)`
    fn can_connect_name(&self, host: &mut dyn ServerHost, cable_tier: &str) -> bool {
        CableTier::by_name(cable_tier).is_some_and(|tier| self.can_connect(host, tier))
    }

    /// 这个面现在收不收电。Java: `canReceive()`
    fn can_receive(&self, host: &mut dyn ServerHost) -> bool;

    /// 这个面现在送不送电。Java: `canExtract()`
    fn can_extract(&self, host: &mut dyn ServerHost) -> bool;

    /// 在事务 `tx` 里送进最多 `amount` EU，返回收下的量，不超过 `amount`。
    /// Java: `receive(maxReceive, false)`
    fn insert(&self, host: &mut dyn ServerHost, tx: &Transaction, amount: i64) -> i64;

    /// 在事务 `tx` 里取出最多 `amount` EU，返回取出的量，不超过 `amount`。
    /// Java: `extract(maxExtract, false)`
    fn extract(&self, host: &mut dyn ServerHost, tx: &Transaction, amount: i64) -> i64;
}

/// 分面的 EU 储能。Java: `EUApi.SIDED`
pub static SIDED: CapabilityKey<dyn EuEnergyHandler> = CapabilityKey::new(SIDED_EU_ENERGY_STORAGE);

/// long 能量储能（方块）。Java 给它注册的是和 [`SIDED`] 同一个端口对象。
/// Java: `ILongEnergyStorage.BLOCK`
pub static LONG_BLOCK: CapabilityKey<dyn EuEnergyHandler> = CapabilityKey::new(LONG_ENERGY_STORAGE);

#[cfg(test)]
mod tests {
    use super::*;

    // Java: EUApi.SIDED = createSided(id("sided_eu_energy_storage"), …)，MOD_ID = "mio_icif"；
    //   ILongEnergyStorage.BLOCK = createSided(EUApi.id("long_energy_storage"), …)。
    // 附属模组按这两个名字找 capability，名字不能变。
    #[test]
    fn capability_names_match_java() {
        assert_eq!(SIDED.name, "mio_icif:sided_eu_energy_storage");
        assert_eq!(LONG_BLOCK.name, "mio_icif:long_energy_storage");
    }
}
