//! `core/prefab/blockentity` 的常量。每个常量注明 Java 来源。

use crate::core::api::energy::storage::CableTier;

// ---------------------------------------------------------------- 能量方块的默认参数

/// 不给参数时的容量，EU。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java 三参数构造函数
//       `this(pos, state, type, 10000, 100, 100, CableTier.LV)`
pub const DEFAULT_CAPACITY: i64 = 10_000;
/// 不给参数时的输入速率，EU/t。来源同 [`DEFAULT_CAPACITY`]。
pub const DEFAULT_MAX_RECEIVE: i64 = 100;
/// 不给参数时的输出速率，EU/t。来源同 [`DEFAULT_CAPACITY`]。
pub const DEFAULT_MAX_EXTRACT: i64 = 100;
/// 不给参数时的电压等级。来源同 [`DEFAULT_CAPACITY`]。
pub const DEFAULT_CABLE_TIER: CableTier = CableTier::Lv;

// ---------------------------------------------------------------- 能量方块的存档键名
// `energy`、`scex_energy_fraction`、`scex_fe_uncertain_output`、`cable_tier` 在
// `core/runtime/energy/consts.rs`。

/// 是不是电源，存成 byte（0 / 1）。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
//       `tag.putBoolean("is_power_source", isPowerSource)`
pub const NBT_IS_POWER_SOURCE: &str = "is_power_source";

/// 电源的输出功率，EU/t，存成 long。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
//       `tag.putLong("power_output", powerOutput)`
pub const NBT_POWER_OUTPUT: &str = "power_output";

/// 被能源管理终端远程断开。只在为真时才写（byte 1）。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
//       `if (remoteDisabled) tag.putBoolean("remote_disabled", true)`
pub const NBT_REMOTE_DISABLED: &str = "remote_disabled";

/// 负荷优先级，存 Java 枚举常量的名字。只在不是 `NORMAL` 时才写。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java saveAdditional
//       `tag.putString("load_priority", loadPriority.name())`
pub const NBT_LOAD_PRIORITY: &str = "load_priority";

// ---------------------------------------------------------------- 加工机的存档键名
// `inventory` 在 `core/prefab/inventory/consts.rs`。

/// 工作进度，int。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java saveAdditional
//       `tag.putInt("progress", progress)`
pub const NBT_PROGRESS: &str = "progress";

/// 是否在工作，byte（0 / 1）。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java saveAdditional
//       `tag.putBoolean("is_working", isWorking)`
pub const NBT_IS_WORKING: &str = "is_working";

/// 超频滑块（生效的超频升级占比，百分数），int。只在不是 100 时才写。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java saveAdditional
//       `if (overclockThrottle != 100) tag.putInt("scex_oc_throttle", overclockThrottle)`
pub const NBT_OVERCLOCK_THROTTLE: &str = "scex_oc_throttle";

/// `progress` 所属的周期长度（tick），int。标准加工机才写。
// Java: core/prefab/blockentity/AbstractStandardMachineBlockEntity.java saveAdditional
//       `tag.putInt("scex_operation_ticks", maxProgress)`
pub const NBT_OPERATION_TICKS: &str = "scex_operation_ticks";

// ---------------------------------------------------------------- 加工机的数值

/// 超频滑块的默认值和上限，百分数。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java
//       `private int overclockThrottle = 100`、loadAdditional `Math.max(0, Math.min(100, …))`
pub const OVERCLOCK_THROTTLE_FULL: i32 = 100;

/// 工作时每隔这么多 tick 播一次工作声。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java WORK_SOUND_INTERVAL
pub const WORK_SOUND_INTERVAL: i32 = 40;

/// 工作声的音量和音高。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java tick
//       `level.playSound(null, pos, workSound, SoundSource.BLOCKS, 0.5F, 1.0F)`
pub const WORK_SOUND_VOLUME: f32 = 0.5;
/// 见 [`WORK_SOUND_VOLUME`]。
pub const WORK_SOUND_PITCH: f32 = 1.0;

/// 同一台机器两次完成提示音之间至少隔这么多 tick。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java COMPLETE_SOUND_COOLDOWN
pub const COMPLETE_SOUND_COOLDOWN: i64 = 60;

/// 完成提示音的音量。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java playCompletionCue
//       `level.playSound(null, getBlockPos(), CoreSounds.MACHINE_COMPLETE.get(), SoundSource.BLOCKS,
//        0.35F, 0.96F + level.random.nextFloat() * 0.08F)`
pub const COMPLETE_SOUND_VOLUME: f32 = 0.35;
/// 完成提示音音高的下限和随机范围：`0.96 + random × 0.08`。来源同 [`COMPLETE_SOUND_VOLUME`]。
pub const COMPLETE_SOUND_PITCH_BASE: f32 = 0.96;
/// 见 [`COMPLETE_SOUND_PITCH_BASE`]。
pub const COMPLETE_SOUND_PITCH_SPREAD: f32 = 0.08;

/// “还没播过提示音 / 还没完成过操作”的时间戳。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java
//       `private long lastCompleteSound = Long.MIN_VALUE / 2`、`lastFinishTick = Long.MIN_VALUE / 2`
pub const NEVER: i64 = i64::MIN / 2;

/// 机器停工后亮灯状态再保持这么多 tick 才熄灭。
// Java: core/prefab/blockentity/AbstractProcessingMachineBlockEntity.java LIT_OFF_DELAY
pub const LIT_OFF_DELAY: i32 = 20;

/// 方块状态里表示“在运行”的布尔属性名：任何一个为真，状态灯就是绿的。
// Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java runFlagsOf
//       `name.equals("lit") || name.equals("active") || name.equals("working") || name.equals("running")`
pub const RUN_FLAG_PROPERTIES: [&str; 4] = ["lit", "active", "working", "running"];

// ---------------------------------------------------------------- 普通线缆的存档键名和数值

/// 线缆颜色，存 `DyeColor` 的编号（int）。没有这个键时是黑色（15），黑色表示“没染色”。
// Java: common/blockentity/mio_icif_wire.java saveAdditional `tag.putInt("CableColor", cableColor.getId())`、
//       loadAdditional `DyeColor.byId(tag.contains("CableColor") ? tag.getInt("CableColor") : 15)`
pub const NBT_CABLE_COLOR: &str = "CableColor";

/// 挡住的方向，int 位掩码（位 n = `Direction.get3DDataValue()` = 面序号 n）。只认 int 标签。
// Java: common/blockentity/mio_icif_wire.java saveAdditional `tag.putInt("BlockedDirections", bits)`、
//       loadAdditional `if (tag.contains("BlockedDirections", Tag.TAG_INT))`
pub const NBT_BLOCKED_DIRECTIONS: &str = "BlockedDirections";

/// 伪装成的方块 id（字符串）。没有伪装时不写这个键。
// Java: common/blockentity/mio_icif_wire.java `TAG_DISGUISED_BLOCK = "DisguisedBlockId"`
pub const NBT_DISGUISED_BLOCK: &str = "DisguisedBlockId";

/// 黑色的 `DyeColor` 编号：线缆的默认颜色，等于“没染色”（和任何颜色都连）。
// Java: common/blockentity/mio_icif_wire.java `cableColor = DyeColor.BLACK`、
//       `getEnergyColor` 的 `cableColor == DyeColor.BLACK ? null : cableColor`
pub const DYE_BLACK: u8 = 15;

/// `DyeColor` 的个数。编号超出 0..16 时 `DyeColor.byId` 给编号 0（白色）。
// Java: net.minecraft.world.item.DyeColor `BY_ID = ByIdMap.continuous(…, OutOfBoundsStrategy.ZERO)`
pub const DYE_COLORS: i32 = 16;

// ---------------------------------------------------------------- 储能方块的存档键名和数值

/// 红石模式（0–7），byte。
// Java: core/prefab/blockentity/AbstractEnergyStorageBlockEntity.java saveAdditional
//       `tag.putByte("RedstoneMode", this.redstoneMode)`
pub const NBT_REDSTONE_MODE: &str = "RedstoneMode";

/// 红石模式的个数。
// Java: core/prefab/blockentity/AbstractEnergyStorageBlockEntity.java `REDSTONE_MODES = 8`
pub const REDSTONE_MODES: i8 = 8;

/// 经典阈值按“多少个满包”算：模式 6 有红石信号时，余额超过 `容量 − 20 × 基础输出` 才送电。
// Java: core/prefab/blockentity/AbstractEnergyStorageBlockEntity.java shouldEmitEnergy / shouldEmitRedstone
//       `bankCapacity() - 20L * this.baseExtract`
pub const CLASSIC_THRESHOLD_PACKETS: i64 = 20;
