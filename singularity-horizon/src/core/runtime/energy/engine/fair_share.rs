//! 智能电网的确定性公平分配器。Java: core/runtime/energy/engine/FairShareDistributor.java
//!
//! 不用随机数，不依赖接收方顺序，相同输入得到相同结果。一轮的结算顺序：
//!
//! 1. 优先级在最外层：重要（0）→ 普通（1）→ 可延后（2），没有用到的优先级跳过。
//! 2. 一个优先级里四个阶段，按 `STAGE_ORDER`（0.1.11.276）：
//!    - 阶段 0：负载的额定需求 `min(容量, 额定输入)`，以及储能的中继需求；
//!    - 阶段 2：储能的额定需求；
//!    - 阶段 1：负载的剩余容量；
//!    - 阶段 3：储能的剩余容量。
//! 3. 一个阶段里按次序（rank）从 0 起访问源，同一次序内从 `rotation mod 数量` 开始轮转。
//!    类别、次序、是否给储能充电和可达接收方都相同的源合成一个池，当作预算相加的一个源。
//! 4. 每个池把剩余预算按最大最小均分（注水法）分给可达的接收方：每个接收方得到相同的量，
//!    以它的需求为上限；小需求用不完的预算分给大需求。
//!
//! 算术和 Java 相同：规划网格是 24 位小数的定点 `long`（2^-24 EU），预算和容量向下取整；
//! 带线损的水位是 `double`，每笔输送受源剩余预算限制。守恒是精确的：扣款 = 输送 + 损耗。
//! 浮点运算的顺序和 Java 一致（包括求和顺序），所以结果逐位相同。
//!
//! 和 Java 不同的只有内存：Java 每轮新建十几个数组和一个 `LinkedHashMap`。这里所有工作数组都放在
//! [`FairShareDistributor`] 里重复使用，结果写进调用方给的 [`Round`]，热身之后一轮不分配内存。
//!
//! 文件：这里是输入输出的类型；`fair_share/share.rs` 是纯函数（网格换算、阶段需求、均分、访问顺序），
//! `fair_share/allocate.rs` 是一轮分配的主体。

mod allocate;
mod share;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_bounds;
#[cfg(test)]
mod tests_loss;

pub use allocate::{FairShareDistributor, allocate};
pub use share::rotation_key;

use std::fmt;

use super::consts::{COARSE_BITS, FRACTION_BITS, MAX_RANK, MAX_WHOLE, NORMAL_TIER, TIERS};
use super::energy_amount::EnergyAmount;

/// `EnergyAmount` 单位到规划网格的右移位数。
const SHIFT: u32 = FRACTION_BITS - COARSE_BITS;
const COARSE_MASK: i64 = (1 << COARSE_BITS) - 1;
/// 规划网格里单个预算或容量的上限。
const MAX_COARSE: i64 = MAX_WHOLE << COARSE_BITS;
/// 2^-24，精确。
const COARSE_STEP: f64 = 1.0 / (1u64 << COARSE_BITS) as f64;

/// Java 版抛出的异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FairShareError {
    /// Java: `Source` 构造函数（"Invalid fair-share source"）
    InvalidSource,
    /// Java: `Receiver` 构造函数（"Invalid fair-share receiver"）
    InvalidReceiver,
    /// Java: `contacts.length != receiverCount`（"Receiver vector lengths"）
    ReceiverVectorLengths,
    /// Java: 共享储能下标越界或重复绑定（"Invalid shared storage binding"）
    InvalidSharedStorage,
    /// Java: 域条目的源下标越界（"Invalid domain source"）
    InvalidDomainSource,
    /// Java: 路由损耗为负（"Negative route loss"）
    NegativeRouteLoss,
    /// Java: `Math.multiplyExact` / `Math.addExact` 的 `ArithmeticException`
    ArithmeticOverflow,
    /// Java: `IllegalStateException("Fair-share source overspent")`
    SourceOverspent,
    /// Java: `IllegalStateException("Fair-share allocation lost energy")`
    LostEnergy,
    /// Java: `fromCoarse` 的 "Negative planned energy"
    NegativePlannedEnergy,
}

impl fmt::Display for FairShareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSource => "Invalid fair-share source",
            Self::InvalidReceiver => "Invalid fair-share receiver",
            Self::ReceiverVectorLengths => "Receiver vector lengths",
            Self::InvalidSharedStorage => "Invalid shared storage binding",
            Self::InvalidDomainSource => "Invalid domain source",
            Self::NegativeRouteLoss => "Negative route loss",
            Self::ArithmeticOverflow => "long overflow",
            Self::SourceOverspent => "Fair-share source overspent",
            Self::LostEnergy => "Fair-share allocation lost energy",
            Self::NegativePlannedEnergy => "Negative planned energy",
        })
    }
}

impl std::error::Error for FairShareError {}

/// 一轮里的一个源。Java: `FairShareDistributor.Source`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Source {
    budget: EnergyAmount,
    packet: i64,
    source_class: u8,
    rank: u8,
    charges_storage: bool,
    group: i32,
}

impl Source {
    /// - `budget`：本轮能给出的 EU
    /// - `packet`：包大小（电压），必须大于 0
    /// - `source_class`：0 = 发电机或中继，1 = 储能
    /// - `rank`：每个阶段里的访问次序，0 最先，最大 [`MAX_RANK`]
    /// - `charges_storage`：为 false 时在两个储能阶段不供电
    /// - `group`：电池组；同组（>= 0）的源和接收方互不相连，-1 表示不属于任何组
    #[inline]
    pub const fn new(
        budget: EnergyAmount,
        packet: i64,
        source_class: u8,
        rank: u8,
        charges_storage: bool,
        group: i32,
    ) -> Result<Self, FairShareError> {
        if packet <= 0 || source_class > 1 || rank > MAX_RANK {
            return Err(FairShareError::InvalidSource);
        }
        Ok(Self {
            budget,
            packet,
            source_class,
            rank,
            charges_storage,
            group,
        })
    }

    /// 0.1.10.22 之前的次序：rank = 类别，给储能充电，不属于任何组。
    /// Java: `new Source(budget, packet, sourceClass)`
    #[inline]
    pub const fn of_class(
        budget: EnergyAmount,
        packet: i64,
        source_class: u8,
    ) -> Result<Self, FairShareError> {
        Self::new(budget, packet, source_class, source_class, true, -1)
    }

    #[inline]
    pub const fn budget(&self) -> EnergyAmount {
        self.budget
    }

    #[inline]
    pub const fn packet(&self) -> i64 {
        self.packet
    }

    #[inline]
    pub const fn source_class(&self) -> u8 {
        self.source_class
    }

    #[inline]
    pub const fn rank(&self) -> u8 {
        self.rank
    }

    #[inline]
    pub const fn charges_storage(&self) -> bool {
        self.charges_storage
    }

    #[inline]
    pub const fn group(&self) -> i32 {
        self.group
    }
}

/// 一轮里的一个接收方。Java: `FairShareDistributor.Receiver`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Receiver {
    room: EnergyAmount,
    rated: Option<EnergyAmount>,
    receiver_class: u8,
    relay: EnergyAmount,
    tier: u8,
    from_storage: bool,
    group: i32,
}

impl Receiver {
    /// - `room`：本轮开始时的剩余容量
    /// - `rated`：本轮的额定输入，`None` 表示没有限制
    /// - `receiver_class`：0 = 负载或中继，1 = 储能
    /// - `relay`：储能的中继需求（给后面的机器送下一 tick 输出所需的量），类别 0 时忽略
    /// - `tier`：0 重要、1 普通、2 可延后
    /// - `from_storage`：为 false 时不接受储能类源的电
    /// - `group`：电池组，-1 表示不属于任何组
    #[inline]
    pub const fn new(
        room: EnergyAmount,
        rated: Option<EnergyAmount>,
        receiver_class: u8,
        relay: EnergyAmount,
        tier: u8,
        from_storage: bool,
        group: i32,
    ) -> Result<Self, FairShareError> {
        if receiver_class > 1 || tier as usize >= TIERS {
            return Err(FairShareError::InvalidReceiver);
        }
        Ok(Self {
            room,
            rated,
            receiver_class,
            relay,
            tier,
            from_storage,
            group,
        })
    }

    /// 普通优先级、没有中继需求。Java: `new Receiver(room, rated, receiverClass)`
    #[inline]
    pub const fn of_class(
        room: EnergyAmount,
        rated: Option<EnergyAmount>,
        receiver_class: u8,
    ) -> Result<Self, FairShareError> {
        Self::new(
            room,
            rated,
            receiver_class,
            EnergyAmount::ZERO,
            NORMAL_TIER,
            true,
            -1,
        )
    }

    /// 接受所有源、不属于任何组。Java: `new Receiver(room, rated, receiverClass, relay, tier)`
    #[inline]
    pub const fn with_tier(
        room: EnergyAmount,
        rated: Option<EnergyAmount>,
        receiver_class: u8,
        relay: EnergyAmount,
        tier: u8,
    ) -> Result<Self, FairShareError> {
        Self::new(room, rated, receiver_class, relay, tier, true, -1)
    }

    #[inline]
    pub const fn room(&self) -> EnergyAmount {
        self.room
    }

    #[inline]
    pub const fn rated(&self) -> Option<EnergyAmount> {
        self.rated
    }

    #[inline]
    pub const fn receiver_class(&self) -> u8 {
        self.receiver_class
    }

    #[inline]
    pub const fn relay(&self) -> EnergyAmount {
        self.relay
    }

    #[inline]
    pub const fn tier(&self) -> u8 {
        self.tier
    }

    #[inline]
    pub const fn from_storage(&self) -> bool {
        self.from_storage
    }

    #[inline]
    pub const fn group(&self) -> i32 {
        self.group
    }
}

/// 一笔大于 0 的输送。`domain` 和 `entry` 指明走的是哪条路由。
/// Java: `FairShareDistributor.Delivery`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Delivery {
    pub domain: u32,
    pub entry: u32,
    pub source: u32,
    pub receiver: u32,
    /// 接收方得到的量。
    pub credit: EnergyAmount,
    /// 路上损耗的量，由源多付。
    pub path_loss: EnergyAmount,
    /// 源往这个接收方推的包，用来判定过压：`min(包大小, max(扣款, 本轮开始时的预算))`。
    /// 0.1.11.31 起接收方的剩余容量不再压低它。
    pub voltage: f64,
}

impl Delivery {
    /// 源为这笔输送付出的量。Java: `sourceDebit()` = `credit.add(pathLoss)`
    #[inline]
    pub fn source_debit(&self) -> EnergyAmount {
        // 两项都来自规划网格（各不超过 2^62 步），和远小于 EnergyAmount 的上限。
        EnergyAmount::from_units_unchecked(self.credit.units() + self.path_loss.units())
    }
}

/// 一轮的结果，下标和输入的源、接收方一一对应。调用方持有并重复使用，避免每轮分配。
/// Java: `FairShareDistributor.Round`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Round {
    debits: Vec<EnergyAmount>,
    credits: Vec<EnergyAmount>,
    dissipated: EnergyAmount,
    deliveries: Vec<Delivery>,
    loss_cut: Vec<bool>,
}

impl Round {
    pub fn new() -> Self {
        Self::default()
    }

    /// 源 `source` 的扣款。
    #[inline]
    pub fn debit(&self, source: usize) -> EnergyAmount {
        self.debits[source]
    }

    /// 接收方 `receiver` 得到的量。
    #[inline]
    pub fn credit(&self, receiver: usize) -> EnergyAmount {
        self.credits[receiver]
    }

    /// 全部线损。
    #[inline]
    pub fn dissipated(&self) -> EnergyAmount {
        self.dissipated
    }

    /// 每个（源、接收方）对一笔，先按源、再按接收方排序。
    #[inline]
    pub fn deliveries(&self) -> &[Delivery] {
        &self.deliveries
    }

    /// 0.1.11.277：到 `receiver` 的某条路由因为损耗吃掉整个包而被丢弃。
    #[inline]
    pub fn loss_cut(&self, receiver: usize) -> bool {
        self.loss_cut[receiver]
    }

    #[inline]
    pub fn source_count(&self) -> usize {
        self.debits.len()
    }

    #[inline]
    pub fn receiver_count(&self) -> usize {
        self.credits.len()
    }
}
