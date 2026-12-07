//! 一个源在一次结算里的初始报价，所有接收窗口共用。
//! Java: core/runtime/energy/engine/PacketAllowance.java
//!
//! 引擎在每次结算开始时给每个源冻结一份额度；后面的窗口只能从同一份额度里扣，不能续期。
//! 结算途中源的发包策略变了，额度报 0。

use crate::core::api::energy::{EnergyPacketPolicy, EnergyPacketPolicyError};

use super::consts::{COARSE_BITS, FRACTION_BITS};
use super::energy_amount::{EnergyAmount, EnergyAmountError};
use super::line_loss::LineLoss;

/// 公平分配一轮能移动的最小量：规划网格的一步（2^-24 EU）。
// Java: core/runtime/energy/IndependentSiEnergy.java SMALLEST_SHARE
pub const SMALLEST_SHARE: EnergyAmount =
    EnergyAmount::from_units_unchecked(1 << (FRACTION_BITS - COARSE_BITS));

/// 比例线损下能移动的最小量：两步（一步的输送量要再付它的损耗，只剩一步时永远送不出去）。
// Java: core/runtime/energy/IndependentSiEnergy.java SMALLEST_LOSSY_SHARE
pub const SMALLEST_LOSSY_SHARE: EnergyAmount =
    EnergyAmount::from_units_unchecked(2 << (FRACTION_BITS - COARSE_BITS));

/// Java: `PacketAllowance`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketAllowance {
    policy: EnergyPacketPolicy,
    remaining: EnergyAmount,
}

impl PacketAllowance {
    /// Java: `new PacketAllowance(policy, initialOffer)`。
    /// 允许不满一包：`min(initialOffer, maximumTransfer)`；只发整包：按整数部分报整包。
    pub fn new(policy: EnergyPacketPolicy, initial_offer: EnergyAmount) -> Self {
        let remaining = if policy.partial_packets() {
            initial_offer.min(whole(policy.maximum_transfer()))
        } else {
            // `whole()` 不为负，quote 不会失败。
            whole(policy.quote(initial_offer.whole()).unwrap_or(0))
        };
        Self { policy, remaining }
    }

    /// 这个窗口能用的量：剩余额度、当前实际能给的量、`min(windowPackets, 包数)` 个包，三者取小。
    /// 策略和冻结时不同则为 0。Java: `quote(current, liveOffer, windowPackets)`
    /// （`windowPackets < 0` 时 Java 在构造临时策略时抛 `IllegalArgumentException`）。
    pub fn quote(
        &self,
        current: EnergyPacketPolicy,
        live_offer: EnergyAmount,
        window_packets: i32,
    ) -> Result<EnergyAmount, EnergyPacketPolicyError> {
        if self.policy != current {
            return Ok(EnergyAmount::ZERO);
        }
        let ceiling = EnergyPacketPolicy::new(
            self.policy.packet_size(),
            window_packets.min(self.policy.packet_count()),
            true,
        )?
        .maximum_transfer();
        Ok(self.remaining.min(live_offer).min(whole(ceiling)))
    }

    /// 只有储能提交成功后才能扣额度。Java: `debit(amount)`（超过剩余额度时抛 "Negative EU result"）。
    pub fn debit(&mut self, amount: EnergyAmount) -> Result<(), EnergyAmountError> {
        self.remaining = self.remaining.try_sub(amount)?;
        Ok(())
    }

    /// Java: `remaining()`
    #[inline]
    pub const fn remaining(&self) -> EnergyAmount {
        self.remaining
    }

    /// 冻结时的策略。
    #[inline]
    pub const fn policy(&self) -> EnergyPacketPolicy {
        self.policy
    }
}

/// 额度里已经没有一轮能移动的量。没有额度（`None`）也算用尽。
/// Java: core/runtime/energy/IndependentSiEnergy.java spent（0.1.11.285）
#[inline]
pub fn spent(allowance: Option<&PacketAllowance>, loss: LineLoss) -> bool {
    let Some(allowance) = allowance else {
        return true;
    };
    let smallest = match loss {
        LineLoss::Proportional => SMALLEST_LOSSY_SHARE,
        LineLoss::Lossless => SMALLEST_SHARE,
    };
    allowance.remaining() < smallest
}

/// 策略算出的整数 EU 不为负。
#[inline]
fn whole(value: i64) -> EnergyAmount {
    EnergyAmount::of(value).unwrap_or(EnergyAmount::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(size: i64, count: i32, partial: bool) -> EnergyPacketPolicy {
        EnergyPacketPolicy::new(size, count, partial).unwrap()
    }

    fn eu(value: i64) -> EnergyAmount {
        EnergyAmount::of(value).unwrap()
    }

    // Java GameTest: EnergyWindowGameTests.windowRemaindersKeepTheirOriginalAllowance
    //   策略 (32, 1, false)，初始 32：扣 1 后用实时报价 1024、窗口 1 包去报 → 31
    //   （“A new window renewed or discarded the original budget”）；
    //   再扣 31 → 0（“Incoming energy renewed a spent allowance”）。
    #[test]
    fn window_remainders_keep_their_original_allowance() {
        let p = policy(32, 1, false);
        let mut allowance = PacketAllowance::new(p, eu(32));
        allowance.debit(eu(1)).unwrap();
        let quoted = allowance.quote(p, eu(1024), 1).unwrap();
        assert_eq!(quoted, eu(31));
        allowance.debit(quoted).unwrap();
        assert!(allowance.quote(p, eu(1024), 1).unwrap().is_zero());
    }

    // Java GameTest: EnergyWindowGameTests.windowRemaindersKeepTheirOriginalAllowance
    //   `new PacketAllowance(policy, EnergyAmount.of(31)).remaining().isZero()`（“Incomplete initial packet escaped”）。
    #[test]
    fn incomplete_initial_packet_does_not_escape() {
        let allowance = PacketAllowance::new(policy(32, 1, false), eu(31));
        assert!(allowance.remaining().is_zero());
    }

    // Java GameTest: EnergyWindowGameTests.windowRemaindersKeepTheirOriginalAllowance
    //   用 (32, 1, false) 冻结、用 (32, 2, false) 报价 → 0（“Policy change reused a stale allowance”）。
    #[test]
    fn policy_change_quotes_zero() {
        let allowance = PacketAllowance::new(policy(32, 1, false), eu(32));
        assert!(
            allowance
                .quote(policy(32, 2, false), eu(32), 1)
                .unwrap()
                .is_zero()
        );
    }

    // Java: PacketAllowance 构造函数的 partialPackets 分支 `initialOffer.min(EnergyAmount.of(policy.maximumTransfer()))`，
    //   小数部分保留。按 Java 的式子手算。
    #[test]
    fn partial_policy_keeps_fractions_and_caps_at_the_ceiling() {
        let p = policy(32, 2, true);
        let offer = EnergyAmount::from_double(10.5).unwrap();
        assert_eq!(PacketAllowance::new(p, offer).remaining(), offer);
        assert_eq!(PacketAllowance::new(p, eu(1000)).remaining(), eu(64));
    }

    // Java: PacketAllowance.quote 的上限 `min(windowPackets, packetCount)` 个包，手算：
    //   8 包的源、窗口 2 包 → 64；窗口 100 包 → 256；实时报价更小时取实时报价。
    #[test]
    fn window_packets_cap_the_quote() {
        let p = policy(32, 8, true);
        let allowance = PacketAllowance::new(p, eu(1000));
        assert_eq!(allowance.remaining(), eu(256));
        assert_eq!(allowance.quote(p, eu(1000), 2), Ok(eu(64)));
        assert_eq!(allowance.quote(p, eu(1000), 100), Ok(eu(256)));
        assert_eq!(allowance.quote(p, eu(5), 100), Ok(eu(5)));
        assert_eq!(allowance.quote(p, eu(1000), 0), Ok(EnergyAmount::ZERO));
        // Java: `new EnergyPacketPolicy(size, -1, true)` 抛 IllegalArgumentException。
        assert_eq!(
            allowance.quote(p, eu(1000), -1),
            Err(EnergyPacketPolicyError::InvalidPolicy)
        );
    }

    // Java: PacketAllowance.debit 用 `remaining.subtract(amount)`，超支抛 "Negative EU result"。
    #[test]
    fn overdraft_is_an_error_and_changes_nothing() {
        let mut allowance = PacketAllowance::new(policy(32, 1, true), eu(32));
        assert_eq!(
            allowance.debit(eu(33)),
            Err(EnergyAmountError::NegativeResult)
        );
        assert_eq!(allowance.remaining(), eu(32));
    }

    // Java GameTest: Round111285GameTests.dustThatCannotMoveCountsAsSpent
    //   unit = 1L << (FRACTION_BITS - COARSE_BITS)；额度 = unit × steps：
    //   lossless：0 步用尽、1 步没用尽；proportional：1 步用尽、2 步没用尽；
    //   1 整 EU 永远不算用尽；没有额度算用尽。
    #[test]
    fn dust_that_cannot_move_counts_as_spent() {
        let unit = 1i64 << (EnergyAmount::FRACTION_BITS - COARSE_BITS);
        let with_steps = |steps: i64| {
            PacketAllowance::new(
                policy(32, 1, true),
                EnergyAmount::new(0, unit * steps).unwrap(),
            )
        };
        assert!(spent(Some(&with_steps(0)), LineLoss::Lossless));
        assert!(!spent(Some(&with_steps(1)), LineLoss::Lossless));
        assert!(spent(Some(&with_steps(1)), LineLoss::Proportional));
        assert!(!spent(Some(&with_steps(2)), LineLoss::Proportional));
        let one_eu = PacketAllowance::new(policy(32, 1, true), eu(1));
        assert!(!spent(Some(&one_eu), LineLoss::Proportional));
        assert!(spent(None, LineLoss::Proportional));
        assert!(spent(None, LineLoss::Lossless));
    }
}
