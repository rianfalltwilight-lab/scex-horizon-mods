//! 电网引擎的常量。每个常量注明 Java 来源。

// ---------------------------------------------------------------- 定点数

/// `EnergyAmount` 的小数位数：1 EU = 2^52 个单位。
// Java: core/runtime/energy/engine/EnergyAmount.java FRACTION_BITS
pub const FRACTION_BITS: u32 = 52;

/// 1 EU 对应的单位数（2^52）。
// Java: core/runtime/energy/engine/EnergyAmount.java UNITS
pub const UNITS: i64 = 1 << FRACTION_BITS;

/// 公平分配规划网格的小数位数：一步 = 2^-24 EU。
// Java: core/runtime/energy/engine/FairShareDistributor.java COARSE_BITS
pub const COARSE_BITS: u32 = 24;

/// 规划网格接受的单个预算或容量的上限（整 EU）：2^38。超过的部分被截断，一轮最多移动这么多。
// Java: core/runtime/energy/engine/FairShareDistributor.java MAX_WHOLE
pub const MAX_WHOLE: i64 = 1 << 38;

// ---------------------------------------------------------------- 公平分配

/// 源的最大次序（0 最先）。
// Java: core/runtime/energy/engine/FairShareDistributor.java MAX_RANK
pub const MAX_RANK: u8 = 3;

/// 接收方的优先级个数：0 重要、1 普通、2 可延后。
// Java: core/runtime/energy/engine/FairShareDistributor.java TIERS
pub const TIERS: usize = 3;

/// 普通优先级（默认）。
// Java: core/runtime/energy/engine/FairShareDistributor.java NORMAL_TIER
pub const NORMAL_TIER: u8 = 1;

/// 一个优先级内四个阶段的执行顺序：负载额定、储能额定、负载盈余、储能盈余。
// Java: core/runtime/energy/engine/FairShareDistributor.java STAGE_ORDER（0.1.11.276）
pub const STAGE_ORDER: [u8; 4] = [0, 2, 1, 3];

/// 带线损的池最多重新分配的轮数。
// Java: core/runtime/energy/engine/FairShareDistributor.java allocate 里的 `for (int pass = 0; pass < 3; pass++)`
pub const POOL_PASSES: usize = 3;

// ---------------------------------------------------------------- 引擎的窗口和上限

/// 一个结算窗口最多的源数。
// Java: core/runtime/energy/IndependentSiEnergy.java MAX_PLAN_SOURCES
pub const MAX_PLAN_SOURCES: usize = 32;

/// 一个结算窗口最多的接收方数。
// Java: core/runtime/energy/IndependentSiEnergy.java MAX_PLAN_RECEIVERS
pub const MAX_PLAN_RECEIVERS: usize = 128;

/// 每个维度的端点上限；超过的端点保持断开并告警。
// Java: core/runtime/energy/IndependentSiEnergy.java ENDPOINT_LIMIT
pub const ENDPOINT_LIMIT: usize = 65_536;

/// 每个维度的导体上限；超过的线缆保持断开并告警。
// Java: core/runtime/energy/IndependentSiEnergy.java CONDUCTOR_LIMIT
pub const CONDUCTOR_LIMIT: usize = 100_000;

/// 路由缓存保留的源数上限。
// Java: core/runtime/energy/IndependentSiEnergy.java WorldGrid.conductors = new ConductorRegistry(CONDUCTOR_LIMIT, 4096, 3_200_000)
pub const ROUTE_CACHE_SOURCES: usize = 4096;

/// 路由缓存保留的搜索权重（关键顶点数之和）上限。
// Java: core/runtime/energy/IndependentSiEnergy.java WorldGrid.conductors = new ConductorRegistry(CONDUCTOR_LIMIT, 4096, 3_200_000)
pub const ROUTE_CACHE_VERTICES: i64 = 3_200_000;

/// 每 tick 新路由搜索可用的顶点预算。
// Java: core/runtime/energy/IndependentSiEnergy.java WorldGrid.nativeSearch = new ConductorRegistry.SearchBudget(200_000)
pub const SEARCH_VERTICES_PER_TICK: i64 = 200_000;

/// 一次结算最多跑的窗口批数。
// Java: core/runtime/energy/IndependentSiEnergy.java settle 里的 `for (int batch = 0; batch < 128; batch++)`
pub const MAX_SETTLE_BATCHES: usize = 128;

// ---------------------------------------------------------------- 导体

/// 六个面全开的面掩码。位序：下、上、北（-Z）、南（+Z）、西（-X）、东（+X）。
// Java: core/runtime/energy/engine/ConductorRegistry.java ALL_FACES
pub const ALL_FACES: u8 = 63;

/// 导体损耗的单位：1 EU = 1000 milli-EU。
// Java: core/runtime/energy/IndependentSiEnergy.java conductorLoss（`Math.ceil(loss * 1000.0)`）
pub const MILLI_PER_EU: i64 = 1000;

// ---------------------------------------------------------------- 触电

/// 触电伤害：每 64 EU 的暴露量 1 点，向上取整。
// Java: core/runtime/energy/engine/ShockAccumulator.java apply（`(energy + 63) / 64`）
pub const SHOCK_ENERGY_PER_DAMAGE: i64 = 64;

/// 触电范围：导体中心四周各 1.5 格。
// Java: core/runtime/energy/IndependentSiEnergy.java collectShockDamage
pub const SHOCK_RANGE_BLOCKS: f64 = 1.5;

// ---------------------------------------------------------------- 保护继电器

/// 断路器跳闸到自动重合的 tick 数。
// Java: core/runtime/energy/engine/ProtectionRelay.java RECLOSE_TICKS
pub const RECLOSE_TICKS: i32 = 60;

/// 连续重合几次后闭锁。
// Java: core/runtime/energy/engine/ProtectionRelay.java MAX_RECLOSES
pub const MAX_RECLOSES: i32 = 3;

/// 重合后没有再跳闸多少 tick，跳闸计数清零。
// Java: core/runtime/energy/engine/ProtectionRelay.java SETTLE_TICKS
pub const SETTLE_TICKS: i64 = 600;

/// 流量 / 额定流量达到这个值，当 tick 断开（短路）。
// Java: core/runtime/energy/engine/ProtectionRelay.java INSTANT_RATIO
pub const INSTANT_RATIO: f64 = 10.0;

/// 额定流量的下限；0 表示“未设置”。
// Java: core/runtime/energy/engine/ProtectionRelay.java MIN_FLOW
pub const MIN_FLOW: i64 = 0;

/// 额定流量和额定电压的上限。
// Java: core/runtime/energy/engine/ProtectionRelay.java MAX_FLOW
pub const MAX_FLOW: i64 = 1 << 31;

/// 额定电压 0：跟随线路。
// Java: core/runtime/energy/engine/ProtectionRelay.java VOLTAGE_AUTO
pub const VOLTAGE_AUTO: i64 = 0;

/// 额定电压 -1：电压元件关闭。
// Java: core/runtime/energy/engine/ProtectionRelay.java VOLTAGE_OFF
pub const VOLTAGE_OFF: i64 = -1;

/// 延时的下限。
// Java: core/runtime/energy/engine/ProtectionRelay.java MIN_DELAY
pub const MIN_DELAY: i32 = 1;

/// 延时的上限。
// Java: core/runtime/energy/engine/ProtectionRelay.java MAX_DELAY
pub const MAX_DELAY: i32 = 1200;

/// 继电器存档格式号（0.1.11.34 起为 2）。
// Java: core/runtime/energy/engine/ProtectionRelay.java FORMAT
pub const RELAY_FORMAT: i64 = 2;

/// 保险丝的默认延时。
// Java: core/runtime/energy/engine/ProtectionRelay.java 构造函数（`kind == Kind.FUSE` 分支）
pub const FUSE_DEFAULT_DELAY: i32 = 5;

/// 断路器的默认延时。
// Java: core/runtime/energy/engine/ProtectionRelay.java 构造函数（else 分支）
pub const BREAKER_DEFAULT_DELAY: i32 = 20;

/// 旧存档里保险丝的默认额定流量（读档时改成“未设置”）。
// Java: core/runtime/energy/engine/ProtectionRelay.java load（`flow == 128 && saved[2] == 5`）
pub const OLD_FUSE_DEFAULT_FLOW: i64 = 128;

/// 旧存档里断路器的默认额定流量（读档时改成“未设置”）。
// Java: core/runtime/energy/engine/ProtectionRelay.java load（`flow == 512 && saved[2] == 20`）
pub const OLD_BREAKER_DEFAULT_FLOW: i64 = 512;
