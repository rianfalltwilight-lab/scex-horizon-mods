//! 原生 EU 的发包策略。Java: core/api/energy/EnergyPacketPolicy.java
//!
//! Java 版是 record，非法参数抛 `IllegalArgumentException`。这里改成返回 `Result`：
//! native 模组里 panic 不能像 Java 异常那样被电网引擎接住再隔离端点。

use std::fmt;

use super::consts;

/// Java 版抛 `IllegalArgumentException` 的两种情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnergyPacketPolicyError {
    /// Java: 构造函数 `packetSize <= 0 || packetCount < 0 || packetCount > MAX_PACKETS_PER_ROUND`
    InvalidPolicy,
    /// Java: `quote` 的 `available < 0`
    NegativeSourceBalance,
}

impl fmt::Display for EnergyPacketPolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 文字和 Java 的异常消息相同。
        f.write_str(match self {
            Self::InvalidPolicy => "Positive packet size and 0..64 packets required",
            Self::NegativeSourceBalance => "Negative source balance",
        })
    }
}

impl std::error::Error for EnergyPacketPolicyError {}

/// 一个源每次结算的报价策略：包大小、包数、是否允许不满一包。和方向、储能上限、FE 上限无关。
///
/// 字段私有，只能经 [`EnergyPacketPolicy::new`] 构造，保证 `packet_size > 0`、
/// `0 <= packet_count <= 64`（Java record 的紧凑构造函数做同样的检查）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EnergyPacketPolicy {
    packet_size: i64,
    packet_count: i32,
    partial_packets: bool,
}

impl EnergyPacketPolicy {
    /// Java: `EnergyPacketPolicy.MAX_PACKETS_PER_ROUND`
    pub const MAX_PACKETS_PER_ROUND: i32 = consts::MAX_PACKETS_PER_ROUND;

    #[inline]
    pub const fn new(
        packet_size: i64,
        packet_count: i32,
        partial_packets: bool,
    ) -> Result<Self, EnergyPacketPolicyError> {
        if packet_size <= 0 || packet_count < 0 || packet_count > Self::MAX_PACKETS_PER_ROUND {
            return Err(EnergyPacketPolicyError::InvalidPolicy);
        }
        Ok(Self {
            packet_size,
            packet_count,
            partial_packets,
        })
    }

    #[inline]
    pub const fn packet_size(self) -> i64 {
        self.packet_size
    }

    #[inline]
    pub const fn packet_count(self) -> i32 {
        self.packet_count
    }

    #[inline]
    pub const fn partial_packets(self) -> bool {
        self.partial_packets
    }

    /// 每次结算最多送出的 EU：`packet_size * packet_count`，溢出时停在 `Long.MAX_VALUE`。
    ///
    /// Java 写的是 `packetCount == 0 ? 0 : packetSize > Long.MAX_VALUE / packetCount ?
    /// Long.MAX_VALUE : packetSize * packetCount`。两个乘数都不为负，所以和饱和乘法结果相同。
    #[inline]
    pub const fn maximum_transfer(self) -> i64 {
        self.packet_size.saturating_mul(self.packet_count as i64)
    }

    /// 源有 `available` EU 时报出的整数 EU。
    ///
    /// - 允许不满一包：`min(available, maximum_transfer())`
    /// - 只发整包：`min(available / packet_size, packet_count) * packet_size`
    ///
    /// `available < 0` 时 Java 抛 `IllegalArgumentException`，这里返回 `Err`。
    #[inline]
    pub const fn quote(self, available: i64) -> Result<i64, EnergyPacketPolicyError> {
        if available < 0 {
            return Err(EnergyPacketPolicyError::NegativeSourceBalance);
        }
        if self.partial_packets {
            let ceiling = self.maximum_transfer();
            return Ok(if available < ceiling {
                available
            } else {
                ceiling
            });
        }
        let whole = available / self.packet_size;
        let count = self.packet_count as i64;
        // 结果不超过 `available`，不会溢出。
        Ok((if whole < count { whole } else { count }) * self.packet_size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(packet_size: i64, packet_count: i32, partial_packets: bool) -> EnergyPacketPolicy {
        EnergyPacketPolicy::new(packet_size, packet_count, partial_packets).unwrap()
    }

    // Java: EnergyPacketPolicy.java MAX_PACKETS_PER_ROUND = 64
    #[test]
    fn max_packets_per_round_is_64() {
        assert_eq!(EnergyPacketPolicy::MAX_PACKETS_PER_ROUND, 64);
    }

    // Java: EnergyPacketPolicy.java 紧凑构造函数（没有 GameTest 直接断言这个异常）。
    // 0 和 64 两个边界合法：ComposedPacketSource 把存档里的包数夹到 0..MAX_PACKETS_PER_ROUND 再构造，
    // EnergyWindowGameTests.composedSourceChangesPolicyAndSharesFeLimit 用到 configure(0) 和 configure(64)。
    #[test]
    fn constructor_rejects_what_java_rejects() {
        let invalid = Err(EnergyPacketPolicyError::InvalidPolicy);
        assert_eq!(EnergyPacketPolicy::new(0, 1, true), invalid);
        assert_eq!(EnergyPacketPolicy::new(-1, 1, true), invalid);
        assert_eq!(EnergyPacketPolicy::new(32, -1, true), invalid);
        assert_eq!(EnergyPacketPolicy::new(32, 65, true), invalid);
        assert!(EnergyPacketPolicy::new(1, 0, false).is_ok());
        assert!(EnergyPacketPolicy::new(32, 64, true).is_ok());
        assert!(EnergyPacketPolicy::new(i64::MAX, 64, true).is_ok());
    }

    #[test]
    fn accessors_return_the_record_components() {
        let p = policy(32, 8, true);
        assert_eq!(p.packet_size(), 32);
        assert_eq!(p.packet_count(), 8);
        assert!(p.partial_packets());
    }

    // Java GameTest: EnergyWindowGameTests.windowRemaindersKeepTheirOriginalAllowance
    //   `new EnergyPacketPolicy(Long.MAX_VALUE, 64, true).maximumTransfer() == Long.MAX_VALUE`
    #[test]
    fn maximum_transfer_saturates_at_long_max() {
        assert_eq!(policy(i64::MAX, 64, true).maximum_transfer(), i64::MAX);
        assert_eq!(policy(i64::MAX, 64, false).maximum_transfer(), i64::MAX);
    }

    // Java: EnergyPacketPolicy.maximumTransfer，按 Java 的式子手算的溢出边界。
    //   Long.MAX_VALUE / 64 = 144115188075855871（2^57 - 1）：不大于它时返回乘积 2^63 - 64；
    //   大 1 就返回 Long.MAX_VALUE。
    #[test]
    fn maximum_transfer_overflow_boundary() {
        assert_eq!(
            policy(144_115_188_075_855_871, 64, true).maximum_transfer(),
            9_223_372_036_854_775_744
        );
        assert_eq!(
            policy(144_115_188_075_855_872, 64, true).maximum_transfer(),
            i64::MAX
        );
        assert_eq!(policy(i64::MAX, 1, true).maximum_transfer(), i64::MAX);
    }

    // Java GameTest: EnergyWindowGameTests.composedSourceChangesPolicyAndSharesFeLimit
    //   32 EU 的包，包数 8 / 0 / 2 / 64 时接收端每 tick 收 256 / 0 / 64 / 2048 EU。
    // Java GameTest: Round11583GameTests.receiverPacketsFollowTheAttachedCable
    //   `sc.maximumTransfer() == Math.min(transfer, MAX_PACKETS_PER_ROUND * LUV)`，LUV = 32768。
    #[test]
    fn maximum_transfer_is_size_times_count() {
        assert_eq!(policy(32, 8, true).maximum_transfer(), 256);
        assert_eq!(policy(32, 0, true).maximum_transfer(), 0);
        assert_eq!(policy(32, 2, true).maximum_transfer(), 64);
        assert_eq!(policy(32, 64, true).maximum_transfer(), 2048);
        assert_eq!(policy(32_768, 64, true).maximum_transfer(), 64 * 32_768);
        // Java: `if (packetCount == 0) return 0;`，包再大也是 0。
        assert_eq!(policy(i64::MAX, 0, true).maximum_transfer(), 0);
    }

    // Java GameTest: EnergyWindowGameTests.windowRemaindersKeepTheirOriginalAllowance
    //   策略 (32, 1, false)：`new PacketAllowance(policy, EnergyAmount.of(31)).remaining().isZero()`
    //   （PacketAllowance 的初值是 `policy.quote(initialOffer.whole())`），所以 quote(31) = 0；
    //   初始 32 EU、扣 1 后还能报 31，所以 quote(32) = 32。
    #[test]
    fn whole_packet_quote_matches_the_window_gametest() {
        let p = policy(32, 1, false);
        assert_eq!(p.quote(31), Ok(0));
        assert_eq!(p.quote(32), Ok(32));
        // Java: min(1024 / 32, 1) * 32 = 32
        assert_eq!(p.quote(1024), Ok(32));
    }

    // Java: EnergyPacketPolicy.quote 的整包分支 `min(available / packetSize, packetCount) * packetSize`，手算。
    #[test]
    fn whole_packet_quote_rounds_down_to_packets() {
        let p = policy(32, 2, false);
        assert_eq!(p.quote(0), Ok(0)); // min(0, 2) * 32
        assert_eq!(p.quote(63), Ok(32)); // min(1, 2) * 32
        assert_eq!(p.quote(64), Ok(64)); // min(2, 2) * 32
        assert_eq!(p.quote(95), Ok(64)); // min(2, 2) * 32
        assert_eq!(p.quote(1000), Ok(64)); // min(31, 2) * 32
        assert_eq!(policy(32, 0, false).quote(1000), Ok(0)); // min(31, 0) * 32
        // min(Long.MAX_VALUE / 2048, 64) * 2048 = 131072，不溢出
        assert_eq!(policy(2048, 64, false).quote(i64::MAX), Ok(131_072));
    }

    // Java: EnergyPacketPolicy.quote 的不满包分支 `min(available, maximumTransfer())`，手算。
    #[test]
    fn partial_quote_is_capped_by_maximum_transfer() {
        let p = policy(32, 8, true);
        assert_eq!(p.quote(0), Ok(0));
        assert_eq!(p.quote(31), Ok(31));
        assert_eq!(p.quote(100), Ok(100));
        assert_eq!(p.quote(256), Ok(256));
        assert_eq!(p.quote(1000), Ok(256));
        assert_eq!(policy(32, 0, true).quote(1000), Ok(0));
        assert_eq!(policy(i64::MAX, 64, true).quote(i64::MAX), Ok(i64::MAX));
    }

    // Java: EnergyPacketPolicy.quote `if (available < 0) throw new IllegalArgumentException(...)`
    #[test]
    fn negative_balance_is_an_error() {
        let negative = Err(EnergyPacketPolicyError::NegativeSourceBalance);
        assert_eq!(policy(32, 8, true).quote(-1), negative);
        assert_eq!(policy(32, 8, false).quote(i64::MIN), negative);
    }

    // Java: 两个 IllegalArgumentException 的消息原文。
    #[test]
    fn error_messages_match_java() {
        assert_eq!(
            EnergyPacketPolicyError::InvalidPolicy.to_string(),
            "Positive packet size and 0..64 packets required"
        );
        assert_eq!(
            EnergyPacketPolicyError::NegativeSourceBalance.to_string(),
            "Negative source balance"
        );
    }

    // Java: record 的 equals 比较三个分量；PacketAllowance.quote 靠它发现策略变了
    // （EnergyWindowGameTests.windowRemaindersKeepTheirOriginalAllowance：“Policy change reused a stale allowance”）。
    #[test]
    fn equality_compares_all_three_components() {
        assert_eq!(policy(32, 1, false), policy(32, 1, false));
        assert_ne!(policy(32, 1, false), policy(32, 2, false));
        assert_ne!(policy(32, 1, false), policy(32, 1, true));
        assert_ne!(policy(32, 1, false), policy(128, 1, false));
    }
}
