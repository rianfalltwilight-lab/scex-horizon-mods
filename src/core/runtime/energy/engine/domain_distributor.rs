//! 公平分配一轮的输入类型：导体域和共享储能。
//! Java: core/runtime/energy/engine/DomainDistributor.java
//! （0.1.11.32 起这个类只剩这两个类型，旧的数据包优先级遍历已删除。）

use super::route_costs::RouteCosts;

/// Java 构造函数抛 `IllegalArgumentException` 的情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DomainError {
    /// Java: `Domain` 的 `sources.length != routes.size()`（"Domain source vector lengths"）
    SourceVectorLengths,
    /// Java: `SharedStorage` 的 `capacity < 0`（"Invalid shared storage binding"）；
    /// `source < 0`、`receiver < 0` 在这里由无符号类型排除。
    InvalidSharedStorage,
}

impl std::fmt::Display for DomainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SourceVectorLengths => "Domain source vector lengths",
            Self::InvalidSharedStorage => "Invalid shared storage binding",
        })
    }
}

impl std::error::Error for DomainError {}

/// 同一份储能既是源又是接收方（例如储电箱）：它放出的能量会增加自己的容量，且从不给自己供电。
/// Java: `DomainDistributor.SharedStorage(int source, int receiver, long capacity)`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SharedStorage {
    source: u32,
    receiver: u32,
    capacity: i64,
}

impl SharedStorage {
    #[inline]
    pub const fn new(source: u32, receiver: u32, capacity: i64) -> Result<Self, DomainError> {
        if capacity < 0 {
            return Err(DomainError::InvalidSharedStorage);
        }
        Ok(Self {
            source,
            receiver,
            capacity,
        })
    }

    /// 窗口里的源下标。
    #[inline]
    pub const fn source(self) -> u32 {
        self.source
    }

    /// 窗口里的接收方下标。
    #[inline]
    pub const fn receiver(self) -> u32 {
        self.receiver
    }

    #[inline]
    pub const fn capacity(self) -> i64 {
        self.capacity
    }
}

/// 一个导体域：一组共享能量的路由。每个条目是（窗口里的源下标，这个源入口到各接收方的代价表）。
/// 借用调用方的数组，不复制（Java 版在构造时 `clone()` / `List.copyOf`）。
/// Java: `DomainDistributor.Domain`
#[derive(Clone, Copy, Debug)]
pub struct Domain<'a, R> {
    sources: &'a [u32],
    routes: &'a [R],
}

impl<'a, R: RouteCosts> Domain<'a, R> {
    #[inline]
    pub fn new(sources: &'a [u32], routes: &'a [R]) -> Result<Self, DomainError> {
        if sources.len() != routes.len() {
            return Err(DomainError::SourceVectorLengths);
        }
        Ok(Self { sources, routes })
    }

    /// 每个条目的源下标，按窗口顺序。
    #[inline]
    pub fn sources(&self) -> &'a [u32] {
        self.sources
    }

    /// 每个条目的代价表，和 `sources()` 一一对应。
    #[inline]
    pub fn routes(&self) -> &'a [R] {
        self.routes
    }
}

#[cfg(test)]
mod tests {
    use super::super::route_costs::LossRow;
    use super::*;

    // Java: DomainDistributor.Domain 构造函数：`sources.length != routes.size()` 抛 "Domain source vector lengths"。
    #[test]
    fn domain_needs_one_route_per_source() {
        let rows = [LossRow(&[0]), LossRow(&[0])];
        assert!(Domain::new(&[0, 1], &rows).is_ok());
        assert_eq!(
            Domain::new(&[0], &rows).err(),
            Some(DomainError::SourceVectorLengths)
        );
    }

    // Java: DomainDistributor.SharedStorage 紧凑构造函数：`source < 0 || receiver < 0 || capacity < 0`
    //   抛 "Invalid shared storage binding"。
    #[test]
    fn shared_storage_rejects_negative_capacity() {
        assert_eq!(
            SharedStorage::new(0, 0, -1),
            Err(DomainError::InvalidSharedStorage)
        );
        let binding = SharedStorage::new(2, 5, 40_000).unwrap();
        assert_eq!(
            (binding.source(), binding.receiver(), binding.capacity()),
            (2, 5, 40_000)
        );
    }
}
