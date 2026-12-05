//! 一条“储能 → 变压器 → 接收方”通路的记账。
//! Java: core/runtime/energy/engine/TransformerAccounting.java
//!
//! 先后顺序由调用方给：这里不猜、也不实现调度。过压、拓扑变化和多个端口不在这个组件的范围内。
//! Java 里现在只有 [`Configuration`] 被引擎使用（`IndependentTransformerBlockEntity` 的缓冲容量、
//! 输入上限和输出的包）；`advance` 没有调用方，照搬下来当规格。

use std::fmt;

/// Java 版抛出的异常。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransformerError {
    /// Java: `Configuration` 构造函数（"Invalid transformer packet size"）
    InvalidPacketSize,
    /// Java: `State` 构造函数（"Negative energy"）
    NegativeEnergy,
    /// Java: `advance`（"Source outside nondestructive input range"）
    SourceOutsideInputRange,
    /// Java: `advance`（"Invalid capacity or buffer"）
    InvalidCapacityOrBuffer,
    /// Java: `advance` 末尾的 `IllegalStateException("Buffer overflow")`
    BufferOverflow,
    /// Java: `Math.addExact` 的 `ArithmeticException`
    ArithmeticOverflow,
    /// Java: `TransformerBatch.allocate`（"Invalid buffer"）
    InvalidBuffer,
    /// Java: `TransformerBatch.allocateQuoted`（"Invalid quoted budget or vector dimensions"）
    InvalidQuotedBudget,
    /// Java: `TransformerBatch.allocateQuoted`（"Priority must be a complete permutation"）
    IncompletePriority,
    /// Java: `TransformerBatch.allocateQuoted`（"Negative demand"）
    NegativeDemand,
    /// Java: `TransformerBatch.allocateQuoted`（"Negative path loss"）
    NegativePathLoss,
}

impl fmt::Display for TransformerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPacketSize => "Invalid transformer packet size",
            Self::NegativeEnergy => "Negative energy",
            Self::SourceOutsideInputRange => "Source outside nondestructive input range",
            Self::InvalidCapacityOrBuffer => "Invalid capacity or buffer",
            Self::BufferOverflow => "Buffer overflow",
            Self::ArithmeticOverflow => "long overflow",
            Self::InvalidBuffer => "Invalid buffer",
            Self::InvalidQuotedBudget => "Invalid quoted budget or vector dimensions",
            Self::IncompletePriority => "Priority must be a complete permutation",
            Self::NegativeDemand => "Negative demand",
            Self::NegativePathLoss => "Negative path loss",
        })
    }
}

impl std::error::Error for TransformerError {}

/// Java: `TransformerAccounting.Order`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Order {
    InputFirst,
    OutputFirst,
}

/// 一台变压器的档位：低压侧的包大小和方向。Java: `TransformerAccounting.Configuration`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Configuration {
    low_packet: i64,
    step_up: bool,
}

impl Configuration {
    /// Java: `new Configuration(lowPacket, stepUp)`（`lowPacket <= 0 || lowPacket > Long.MAX_VALUE / 8` 抛异常）
    #[inline]
    pub const fn new(low_packet: i64, step_up: bool) -> Result<Self, TransformerError> {
        if low_packet <= 0 || low_packet > i64::MAX / 8 {
            return Err(TransformerError::InvalidPacketSize);
        }
        Ok(Self {
            low_packet,
            step_up,
        })
    }

    #[inline]
    pub const fn low_packet(self) -> i64 {
        self.low_packet
    }

    #[inline]
    pub const fn step_up(self) -> bool {
        self.step_up
    }

    /// 缓冲容量：8 个低压包。Java: `capacity()`
    #[inline]
    pub const fn capacity(self) -> i64 {
        self.low_packet * 8
    }

    /// 每 tick 的输入上限：升压时 1 个低压包，降压时 1 个高压包（4 个低压包）。Java: `inputLimit()`
    #[inline]
    pub const fn input_limit(self) -> i64 {
        if self.step_up {
            self.low_packet
        } else {
            self.low_packet * 4
        }
    }

    /// 输出的包大小。Java: `outputPacket()`
    #[inline]
    pub const fn output_packet(self) -> i64 {
        if self.step_up {
            self.low_packet * 4
        } else {
            self.low_packet
        }
    }

    /// 每 tick 输出的包数：升压 1 个，降压 4 个。Java: `outputPackets()`
    #[inline]
    pub const fn output_packets(self) -> i32 {
        if self.step_up { 1 } else { 4 }
    }
}

/// 源、缓冲、接收方三处的整 EU。接收方在一批多个包之后可以超过标称容量。
/// Java: `TransformerAccounting.State`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct State {
    source: i64,
    buffer: i64,
    receiver: i64,
}

impl State {
    #[inline]
    pub const fn new(source: i64, buffer: i64, receiver: i64) -> Result<Self, TransformerError> {
        if source < 0 || buffer < 0 || receiver < 0 {
            return Err(TransformerError::NegativeEnergy);
        }
        Ok(Self {
            source,
            buffer,
            receiver,
        })
    }

    #[inline]
    pub const fn source(self) -> i64 {
        self.source
    }

    #[inline]
    pub const fn buffer(self) -> i64 {
        self.buffer
    }

    #[inline]
    pub const fn receiver(self) -> i64 {
        self.receiver
    }
}

/// Java: `TransformerAccounting.Step`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Step {
    pub after: State,
    pub source_debit: i64,
    pub receiver_credit: i64,
    pub dissipated: i64,
}

/// 走一步。输出资格按开始时的缓冲报价：需求不超过一个包时可以用不满的包结束这一批；
/// 更大的需求在下一次询问之前可以收下报价的全部包。每个包付 `output_path_loss` 整 EU 的线损，
/// 需求在第一个包内结束时只付一次。
/// Java: `TransformerAccounting.advance(configuration, before, sourcePacket, receiverCapacity,
/// receiverConnected, order, outputPathLoss)`（6 个参数的重载是 `outputPathLoss = 0`）
pub fn advance(
    configuration: Configuration,
    before: State,
    source_packet: i64,
    receiver_capacity: i64,
    receiver_connected: bool,
    order: Order,
    output_path_loss: i64,
) -> Result<Step, TransformerError> {
    if source_packet <= 0 || source_packet > configuration.input_limit() {
        return Err(TransformerError::SourceOutsideInputRange);
    }
    if receiver_capacity < 0 || before.buffer > configuration.capacity() || output_path_loss < 0 {
        return Err(TransformerError::InvalidCapacityOrBuffer);
    }

    let packet = configuration.output_packet();
    let quoted_packets = (before.buffer / packet).min(configuration.output_packets() as i64);
    let demand = if receiver_connected && before.receiver < receiver_capacity {
        receiver_capacity - before.receiver
    } else {
        0
    };
    let (mut credit, mut output_debit) = (0i64, 0i64);
    if quoted_packets != 0 && demand != 0 && output_path_loss < packet {
        if demand <= packet - output_path_loss {
            credit = demand;
            output_debit = demand + output_path_loss;
        } else {
            output_debit = quoted_packets * packet;
            credit = quoted_packets * (packet - output_path_loss);
        }
    }

    let mut available_room = configuration.capacity() - before.buffer;
    if order == Order::OutputFirst {
        available_room += output_debit;
    }
    let debit = if before.source >= source_packet {
        source_packet.min(available_room)
    } else {
        0
    };
    let buffer = (before.buffer - output_debit)
        .checked_add(debit)
        .ok_or(TransformerError::ArithmeticOverflow)?;
    let receiver = before
        .receiver
        .checked_add(credit)
        .ok_or(TransformerError::ArithmeticOverflow)?;
    let after = State::new(before.source - debit, buffer, receiver)?;
    if buffer > configuration.capacity() {
        return Err(TransformerError::BufferOverflow);
    }
    Ok(Step {
        after,
        source_debit: debit,
        receiver_credit: credit,
        dissipated: output_debit - credit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(source: i64, buffer: i64, receiver: i64) -> State {
        State::new(source, buffer, receiver).unwrap()
    }

    // Java: TransformerAccounting.Configuration 的四个访问器。
    // Java GameTest: EnergyEngineAuditGameTests.numericAudit 用 `new Configuration(low, false)`、缓冲 `low * 8`，
    //   降压一次送出 4 个低压包（`batch.credit(0) == low * 4`）。
    #[test]
    fn configuration_derives_capacity_and_packets() {
        let down = Configuration::new(512, false).unwrap();
        assert_eq!(
            (
                down.capacity(),
                down.input_limit(),
                down.output_packet(),
                down.output_packets()
            ),
            (4096, 2048, 512, 4)
        );
        let up = Configuration::new(512, true).unwrap();
        assert_eq!(
            (
                up.capacity(),
                up.input_limit(),
                up.output_packet(),
                up.output_packets()
            ),
            (4096, 512, 2048, 1)
        );
        assert_eq!(
            Configuration::new(0, false),
            Err(TransformerError::InvalidPacketSize)
        );
        assert_eq!(
            Configuration::new(i64::MAX / 8 + 1, false),
            Err(TransformerError::InvalidPacketSize)
        );
        assert!(Configuration::new(i64::MAX / 8, true).is_ok());
        assert_eq!(State::new(0, -1, 0), Err(TransformerError::NegativeEnergy));
    }

    // 下面几条没有 GameTest（Java 里 advance 没有调用方），期望值按 Java 源码手算。

    // Java: advance：降压 32（高压 128）。缓冲满（256）、接收方要很多：报价 min(256 / 32, 4) = 4 个包，
    //   需求 > 一个包 → 输出 4 × 32 = 128；INPUT_FIRST 时输入空间按输出前算（256 − 256 = 0）→ 源不扣；
    //   OUTPUT_FIRST 时空间加上输出的 128 → 源扣 min(128, 128) = 128。
    #[test]
    fn order_decides_whether_output_frees_room_for_input() {
        let configuration = Configuration::new(32, false).unwrap();
        let before = state(1000, 256, 0);
        let input_first = advance(
            configuration,
            before,
            128,
            10_000,
            true,
            Order::InputFirst,
            0,
        )
        .unwrap();
        assert_eq!(input_first.after, state(1000, 128, 128));
        assert_eq!(
            (
                input_first.source_debit,
                input_first.receiver_credit,
                input_first.dissipated
            ),
            (0, 128, 0)
        );
        let output_first = advance(
            configuration,
            before,
            128,
            10_000,
            true,
            Order::OutputFirst,
            0,
        )
        .unwrap();
        assert_eq!(output_first.after, state(872, 256, 128));
        assert_eq!(output_first.source_debit, 128);
    }

    // Java: advance 的 `demand <= packet - outputPathLoss` 分支：需求 10、线损 2 → 给 10，缓冲付 12，损耗 2；
    //   满批：每个包付一次线损，4 × (32 − 2) = 120，损耗 8；线损 >= 包大小时什么都送不出去。
    #[test]
    fn path_loss_is_paid_per_packet() {
        let configuration = Configuration::new(32, false).unwrap();
        let small = advance(
            configuration,
            state(0, 256, 90),
            128,
            100,
            true,
            Order::InputFirst,
            2,
        )
        .unwrap();
        assert_eq!(
            (
                small.receiver_credit,
                small.dissipated,
                small.after.buffer()
            ),
            (10, 2, 244)
        );
        let batch = advance(
            configuration,
            state(0, 256, 0),
            128,
            10_000,
            true,
            Order::InputFirst,
            2,
        )
        .unwrap();
        assert_eq!(
            (
                batch.receiver_credit,
                batch.dissipated,
                batch.after.buffer()
            ),
            (120, 8, 128)
        );
        let eaten = advance(
            configuration,
            state(0, 256, 0),
            128,
            10_000,
            true,
            Order::InputFirst,
            32,
        )
        .unwrap();
        assert_eq!((eaten.receiver_credit, eaten.dissipated), (0, 0));
    }

    // Java: advance：源不够一个包（`before.source() >= sourcePacket` 为假）不扣；接收方没接上或已满不输出；
    //   缓冲不足一个输出包（升压 32 → 128，缓冲 100）不输出；输入受缓冲剩余空间限制。
    #[test]
    fn nothing_moves_without_a_whole_packet_or_a_receiver() {
        let up = Configuration::new(32, true).unwrap();
        let step = advance(up, state(31, 100, 0), 32, 1000, true, Order::InputFirst, 0).unwrap();
        assert_eq!((step.source_debit, step.receiver_credit), (0, 0));
        let step = advance(
            up,
            state(500, 240, 0),
            32,
            1000,
            false,
            Order::InputFirst,
            0,
        )
        .unwrap();
        assert_eq!((step.source_debit, step.receiver_credit), (16, 0));
        assert_eq!(step.after, state(484, 256, 0));
        let full = advance(
            up,
            state(500, 128, 1000),
            32,
            1000,
            true,
            Order::InputFirst,
            0,
        )
        .unwrap();
        assert_eq!((full.source_debit, full.receiver_credit), (32, 0));
        // 升压一次只送 1 个包。
        let step = advance(up, state(0, 256, 0), 32, 1000, true, Order::InputFirst, 0).unwrap();
        assert_eq!((step.receiver_credit, step.after.buffer()), (128, 128));
    }

    // Java: advance 开头的两条检查和各自的消息。
    #[test]
    fn invalid_arguments_are_rejected() {
        let configuration = Configuration::new(32, false).unwrap();
        let run = |before: State, packet: i64, capacity: i64, loss: i64| {
            advance(
                configuration,
                before,
                packet,
                capacity,
                true,
                Order::InputFirst,
                loss,
            )
            .err()
        };
        assert_eq!(
            run(state(0, 0, 0), 0, 10, 0),
            Some(TransformerError::SourceOutsideInputRange)
        );
        assert_eq!(
            run(state(0, 0, 0), 129, 10, 0),
            Some(TransformerError::SourceOutsideInputRange)
        );
        assert_eq!(
            run(state(0, 0, 0), 128, -1, 0),
            Some(TransformerError::InvalidCapacityOrBuffer)
        );
        assert_eq!(
            run(state(0, 257, 0), 128, 10, 0),
            Some(TransformerError::InvalidCapacityOrBuffer)
        );
        assert_eq!(
            run(state(0, 0, 0), 128, 10, -1),
            Some(TransformerError::InvalidCapacityOrBuffer)
        );
        assert_eq!(
            TransformerError::SourceOutsideInputRange.to_string(),
            "Source outside nondestructive input range"
        );
    }
}
