//! 独立变压器和特殊导线的常量。每个常量注明 Java 来源。

// ---------------------------------------------------------------- 变压器的存档键

/// 缓冲的整数 EU，存成 double。
// Java: core/platform/neoforge/energy/IndependentTransformerBlockEntity.java saveAdditional
//       `tag.putDouble("buffer", energy.whole())`
// Java GameTest: EnergyEngineRegressionGameTests.transformerOffThreadSaveAndReadMatchActiveCellBalance
pub const NBT_BUFFER: &str = "buffer";

/// 旧存档里缓冲的整数 EU（long）。有这个键就按旧格式读。
// Java: IndependentTransformerBlockEntity.java loadAdditional `tag.contains("buffer_long")`
// Java GameTest: EnergyEngineAuditGameTests.characterizeBoostThroughputAndPacketAllocation（legacyFractionAudit）
pub const NBT_BUFFER_LONG: &str = "buffer_long";

/// 旧存档里缓冲不足 1 EU 的部分（double，单位 EU）。
// Java: IndependentTransformerBlockEntity.java loadAdditional `tag.getDouble("buffer_fraction")`
pub const NBT_BUFFER_FRACTION: &str = "buffer_fraction";

/// 模式：0 升压、1 降压、2 红石控制。存成 int。
// Java: IndependentTransformerBlockEntity.java saveAdditional `tag.putInt("mode", savedMode)`
pub const NBT_MODE: &str = "mode";

/// 变压器：上次观察到的“正在升压”；特殊导线：开关状态。存成 byte（boolean）。
// Java: IndependentTransformerBlockEntity.java saveAdditional `tag.putBoolean("active", observedStepUp)`
// Java: IndependentSpecialCableBlockEntity.java saveAdditional `tag.putBoolean("active", active)`
pub const NBT_ACTIVE: &str = "active";

/// 旧存档里的“正在升压”。只读。
// Java: IndependentTransformerBlockEntity.java loadAdditional `tag.getBoolean("redstone_signal")`
pub const NBT_REDSTONE_SIGNAL: &str = "redstone_signal";

// ---------------------------------------------------------------- 变压器的模式

/// 固定升压。
// Java: IndependentSiEnergy.java interact 的注释 “Modes: 0 = fixed step-up, 1 = fixed step-down, 2 = redstone-controlled”
pub const MODE_STEP_UP: i32 = 0;
/// 固定降压。
pub const MODE_STEP_DOWN: i32 = 1;
/// 红石控制：有信号升压，没信号降压。
pub const MODE_REDSTONE: i32 = 2;
/// 模式的个数（潜行空手右键在它们之间轮换）。
// Java: IndependentSiEnergy.java interact `Math.floorMod(transformer.savedMode() + 1, 3)`
pub const MODE_COUNT: i32 = 3;

/// 新放下的变压器的模式：降压。
// Java: IndependentTransformerFactory.java create `new IndependentTransformerBlockEntity(type, position, state, low, 1)`
pub const INITIAL_MODE: i32 = MODE_STEP_DOWN;

/// 存档里的缓冲超过它（2^53）就不拿来报价：double 存不准更大的整数。
// Java: IndependentTransformerBlockEntity.java snapshot `savedBuffer > 9_007_199_254_740_992d`
pub const MAX_SAVED_BUFFER: f64 = 9_007_199_254_740_992.0;

/// 高压侧的包是低压侧的几倍。
// Java: IndependentTransformerBlockEntity.java highPacket `lowPacket * 4`
pub const HIGH_PACKET_FACTOR: i64 = 4;

/// 变压器的负荷优先级：普通。
// Java: IndependentSiEnergy.java fairReceivers “transformers stay normal”（`FairShareDistributor.NORMAL_TIER`）
pub const TRANSFORMER_TIER: u8 = 1;

/// 切换模式后给玩家的提示。
// Java: IndependentSiEnergy.java interact `"message.mio_icif.transformer.mode_switched"`
pub const MODE_SWITCHED_MESSAGE: &str = "message.mio_icif.transformer.mode_switched";
/// 模式名的翻译键前缀，后面接 `step_up` / `step_down` / `redstone_control`。
// Java: IndependentSiEnergy.java interact `"gui.mio_icif.transformer.mode." + key`
pub const MODE_NAME_PREFIX: &str = "gui.mio_icif.transformer.mode.";

// ---------------------------------------------------------------- 特殊导线

/// 检测线的轮询相位（离上次轮询过了多少 tick，0..32）。存成 int。
// Java: IndependentSpecialCableBlockEntity.java saveAdditional `tag.putInt("scex_poll_age", …)`
pub const NBT_POLL_AGE: &str = "scex_poll_age";

/// 检测线输出的红石信号强度（0 或 15）。存成 int，只写不读。
// Java: IndependentSpecialCableBlockEntity.java saveAdditional `if (detector) tag.putInt("RedstoneLevel", signal())`
pub const NBT_REDSTONE_LEVEL: &str = "RedstoneLevel";

/// 断路器线、保险丝线的继电器状态：10 个 long。
// Java: IndependentSpecialCableBlockEntity.java saveAdditional `tag.putLongArray("protection", relay.save())`
pub const NBT_PROTECTION: &str = "protection";

/// 检测线每隔这么多 tick 看一次最近有没有电流过。
// Java: IndependentSpecialCableBlockEntity.java sampleDetector `(now - samplingOrigin) % 32 != 0`
pub const DETECTOR_POLL_TICKS: i64 = 32;

/// 检测线有电流时输出的红石信号。
// Java: IndependentSpecialCableBlockEntity.java signal `detector && active ? 15 : 0`
// Java GameTest: EnergyBoundaryGameTests.detectorPollsLatestTickInsteadOfLatchingOldPulses（`detector.signal() == 15`）
pub const DETECTOR_SIGNAL: i32 = 15;

/// 保护线最多每隔这么多 tick 重新看一次旁边线缆的包上限。
// Java: IndependentSpecialCableBlockEntity.java refreshLineVoltage `now - lineVoltageAt < 20`
pub const LINE_VOLTAGE_REFRESH_TICKS: i64 = 20;

/// 四种特殊导线每格的损耗（毫 EU）。
// Java: common/energy/BuiltinEnergyProfiles.java CONDUCTORS
//       `Map.entry(id("wiring/block_eu_detector_cable"), 500L)`（分流、断路、保险丝同值）
pub const SPECIAL_CABLE_LOSS_MILLI: i64 = 500;

// ---------------------------------------------------------------- 方块状态属性

/// 变压器（正在升压）和特殊导线（开关状态）的方块状态属性。
// Java: IndependentTransformerBlockEntity.java applyActiveProperty `getProperty("active")`
pub const STATE_ACTIVE: &str = "active";

/// 变压器的朝向：这一面是高压侧，其余五面是低压侧。
// Java: IndependentSiEnergy.java ports `getProperty("facing")`、
//       “high: the facing side only. low: the other five sides”
pub const STATE_FACING: &str = "facing";
