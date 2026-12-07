//! 变压器的一批输出，接收方的先后顺序和各自的线损由调用方给。
//! Java: core/runtime/energy/engine/TransformerBatch.java
//!
//! 按开始时的缓冲报出整包；每个包按优先级顺序走一遍接收方，接收方的剩余容量给每笔输送封顶，
//! 没用完的部分留给后面的接收方。每笔大于 0 的输送付一次整 EU 的线损。
//!
//! Java 里这个类现在只有 GameTest 在用（0.1.11.32 删掉旧的数据包遍历之后引擎不再调用它），
//! 照搬下来当规格。结果写进调用方给的 [`Allocation`]，可以重复使用。

use crate::core::api::energy::consts::MAX_PACKETS_PER_ROUND;

use super::transformer_accounting::{Configuration, TransformerError};

/// 一个包的一笔输送。Java: `TransformerBatch.Delivery`
/// （构造函数的检查 `credit > 0`、`pathLoss >= 0`、`sourceDebit == credit + pathLoss` 由生成它的代码保证）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Delivery {
    pub receiver: u32,
    pub source_debit: i64,
    pub credit: i64,
    pub path_loss: i64,
}

/// 一批的结果。Java: `TransformerBatch.Allocation`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Allocation {
    debit: i64,
    credits: Vec<i64>,
    dissipated: i64,
    deliveries: Vec<Delivery>,
    seen: Vec<bool>,
}

impl Allocation {
    pub fn new() -> Self {
        Self::default()
    }

    /// 缓冲付出的量。
    #[inline]
    pub fn debit(&self) -> i64 {
        self.debit
    }

    /// 接收方 `receiver` 得到的量。
    #[inline]
    pub fn credit(&self, receiver: usize) -> i64 {
        self.credits[receiver]
    }

    #[inline]
    pub fn receiver_count(&self) -> usize {
        self.credits.len()
    }

    /// 全部线损。
    #[inline]
    pub fn dissipated(&self) -> i64 {
        self.dissipated
    }

    /// 按包拆开的明细（`trace` 为 false 时为空）。
    #[inline]
    pub fn deliveries(&self) -> &[Delivery] {
        &self.deliveries
    }
}

/// 按缓冲报价并分配，结果是新建的。
/// Java: `TransformerBatch.allocate(configuration, buffer, room, priority, pathLoss)`
/// （没有 `pathLoss` 的重载是全 0）
pub fn allocate(
    configuration: Configuration,
    buffer: i64,
    room: &[i64],
    priority: &[u32],
    path_loss: &[i64],
) -> Result<Allocation, TransformerError> {
    if buffer < 0 || buffer > configuration.capacity() {
        return Err(TransformerError::InvalidBuffer);
    }
    let packet = configuration.output_packet();
    let budget = (buffer / packet).min(configuration.output_packets() as i64) * packet;
    let mut allocation = Allocation::new();
    allocate_quoted(
        packet,
        budget,
        room,
        priority,
        path_loss,
        true,
        &mut allocation,
    )?;
    Ok(allocation)
}

/// 继续一批已经报过价的输出（不再对余量取整）。结果写进 `allocation`（先清空）。
/// Java: `TransformerBatch.allocateQuoted(packet, budget, room, priority, pathLoss, trace)`
pub fn allocate_quoted(
    packet: i64,
    budget: i64,
    room: &[i64],
    priority: &[u32],
    path_loss: &[i64],
    trace: bool,
    allocation: &mut Allocation,
) -> Result<(), TransformerError> {
    let maximum = MAX_PACKETS_PER_ROUND as i64;
    if packet <= 0
        || budget < 0
        || budget / packet > maximum
        || (budget / packet == maximum && budget % packet != 0)
        || room.len() != priority.len()
        || room.len() != path_loss.len()
    {
        return Err(TransformerError::InvalidQuotedBudget);
    }
    allocation.seen.clear();
    allocation.seen.resize(room.len(), false);
    for &id in priority {
        let id = id as usize;
        if id >= room.len() || allocation.seen[id] {
            return Err(TransformerError::IncompletePriority);
        }
        allocation.seen[id] = true;
    }
    if room.iter().any(|&value| value < 0) {
        return Err(TransformerError::NegativeDemand);
    }
    if path_loss.iter().any(|&value| value < 0) {
        return Err(TransformerError::NegativePathLoss);
    }
    let mut remaining = budget;
    allocation.credits.clear();
    allocation.credits.resize(room.len(), 0);
    allocation.deliveries.clear();
    let mut dissipated = 0i64;
    let packets = budget / packet + if budget % packet == 0 { 0 } else { 1 };
    let mut n = 0;
    while n < packets && remaining > 0 {
        let mut available = packet.min(remaining);
        let before = available;
        for &id in priority {
            let receiver = id as usize;
            let loss = path_loss[receiver];
            let demand = room[receiver] - allocation.credits[receiver];
            if demand == 0 || available <= loss {
                continue;
            }
            let credit = demand.min(available - loss);
            let debit = credit + loss;
            if trace {
                allocation.deliveries.push(Delivery {
                    receiver: id,
                    source_debit: debit,
                    credit,
                    path_loss: loss,
                });
            }
            allocation.credits[receiver] = allocation.credits[receiver]
                .checked_add(credit)
                .ok_or(TransformerError::ArithmeticOverflow)?;
            available -= debit;
            remaining -= debit;
            dissipated = dissipated
                .checked_add(loss)
                .ok_or(TransformerError::ArithmeticOverflow)?;
        }
        if available == before {
            break;
        }
        n += 1;
    }
    allocation.debit = budget - remaining;
    allocation.dissipated = dissipated;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java GameTest: EnergyEngineAuditGameTests.numericAudit
    //   low 取 512 和 2048：`allocate(new Configuration(low, false), low * 8, {low * 16}, {0})`
    //   debit == credit(0) + dissipated（“Transformer batch violated conservation”）；
    //   credit(0) == low * 4 且 deliveries().size() == 4
    //   （“Step-down did not deliver four separate packets to one sink”）。
    #[test]
    fn step_down_delivers_four_separate_packets_to_one_sink() {
        for low in [512i64, 2048] {
            let configuration = Configuration::new(low, false).unwrap();
            let batch = allocate(configuration, low * 8, &[low * 16], &[0], &[0]).unwrap();
            assert_eq!(batch.debit(), batch.credit(0) + batch.dissipated());
            assert_eq!(batch.credit(0), low * 4);
            assert_eq!(batch.deliveries().len(), 4);
            assert_eq!(batch.receiver_count(), 1);
        }
    }

    // 下面的期望值按 Java 源码（allocateQuoted 的循环）手算。

    // Java: 类注释“A demand no larger than one nominal packet receives its exact amount ... Partial consumption
    //   can leave a residual for a later receiver.”
    //   降压 32，缓冲 256 → 预算 4 × 32 = 128。接收方 0 要 10、接收方 1 要 100，优先级 {0, 1}：
    //   包 1：0 得 10，1 得 22；包 2、3：1 各得 32；包 4：1 得 14。合计 10 + 100 = 110。
    #[test]
    fn a_residual_goes_to_the_next_receiver() {
        let configuration = Configuration::new(32, false).unwrap();
        let batch = allocate(configuration, 256, &[10, 100], &[0, 1], &[0, 0]).unwrap();
        assert_eq!((batch.credit(0), batch.credit(1)), (10, 100));
        assert_eq!((batch.debit(), batch.dissipated()), (110, 0));
        let credits: Vec<(u32, i64)> = batch
            .deliveries()
            .iter()
            .map(|delivery| (delivery.receiver, delivery.credit))
            .collect();
        assert_eq!(credits, [(0, 10), (1, 22), (1, 32), (1, 32), (1, 14)]);
        // 优先级反过来：1 先拿。包 1–3：1 各得 32；包 4：1 得 4，0 得 10。
        let batch = allocate(configuration, 256, &[10, 100], &[1, 0], &[0, 0]).unwrap();
        assert_eq!((batch.credit(0), batch.credit(1)), (10, 100));
        assert_eq!(batch.deliveries().len(), 5);
        assert_eq!(batch.deliveries()[4].receiver, 0);
    }

    // Java: “Whole-EU path loss is paid per positive packet, including a usable residual.”
    //   预算 128，一个接收方要 1000、线损 2：每个包给 30、损耗 2 → 得 120，损耗 8，缓冲付 128。
    //   `available <= loss` 的接收方跳过：线损 32 的接收方什么都拿不到，一个包都没动就停。
    #[test]
    fn each_packet_pays_the_path_loss() {
        let configuration = Configuration::new(32, false).unwrap();
        let batch = allocate(configuration, 256, &[1000], &[0], &[2]).unwrap();
        assert_eq!(
            (batch.credit(0), batch.dissipated(), batch.debit()),
            (120, 8, 128)
        );
        assert!(
            batch
                .deliveries()
                .iter()
                .all(|delivery| delivery.source_debit == delivery.credit + delivery.path_loss)
        );
        let batch = allocate(configuration, 256, &[1000], &[0], &[32]).unwrap();
        assert_eq!((batch.credit(0), batch.debit()), (0, 0));
        assert!(batch.deliveries().is_empty());
    }

    // Java: allocate 的报价 `min(buffer / packet, outputPackets) * packet`：升压一次 1 个高压包；
    //   缓冲不足一个包时预算是 0。
    #[test]
    fn the_quote_is_whole_packets_of_the_starting_buffer() {
        let up = Configuration::new(32, true).unwrap();
        let batch = allocate(up, 256, &[1000], &[0], &[0]).unwrap();
        assert_eq!((batch.credit(0), batch.deliveries().len()), (128, 1));
        let batch = allocate(up, 127, &[1000], &[0], &[0]).unwrap();
        assert_eq!(batch.debit(), 0);
    }

    // Java: allocate / allocateQuoted 的检查和各自的消息；trace 为 false 时不记明细，数字不变。
    #[test]
    fn invalid_inputs_are_rejected_and_tracing_is_optional() {
        let configuration = Configuration::new(32, false).unwrap();
        assert_eq!(
            allocate(configuration, 257, &[1], &[0], &[0]).err(),
            Some(TransformerError::InvalidBuffer)
        );
        assert_eq!(
            allocate(configuration, -1, &[1], &[0], &[0]).err(),
            Some(TransformerError::InvalidBuffer)
        );
        assert_eq!(
            allocate(configuration, 256, &[1, 1], &[0, 0], &[0, 0]).err(),
            Some(TransformerError::IncompletePriority)
        );
        assert_eq!(
            allocate(configuration, 256, &[1, 1], &[0], &[0, 0]).err(),
            Some(TransformerError::InvalidQuotedBudget)
        );
        assert_eq!(
            allocate(configuration, 256, &[-1], &[0], &[0]).err(),
            Some(TransformerError::NegativeDemand)
        );
        assert_eq!(
            allocate(configuration, 256, &[1], &[0], &[-1]).err(),
            Some(TransformerError::NegativePathLoss)
        );
        let mut allocation = Allocation::new();
        // Java: `budget / packet > MAX_PACKETS_PER_ROUND`（64）。
        assert_eq!(
            allocate_quoted(32, 32 * 65, &[1], &[0], &[0], true, &mut allocation),
            Err(TransformerError::InvalidQuotedBudget)
        );
        assert_eq!(
            allocate_quoted(32, 32 * 64 + 1, &[1], &[0], &[0], true, &mut allocation),
            Err(TransformerError::InvalidQuotedBudget)
        );
        allocate_quoted(32, 100, &[1000], &[0], &[2], false, &mut allocation).unwrap();
        // 100 = 3 个整包 + 4：30 + 30 + 30 + 2 = 92，损耗 8。
        assert_eq!(
            (
                allocation.credit(0),
                allocation.dissipated(),
                allocation.debit()
            ),
            (92, 8, 100)
        );
        assert!(allocation.deliveries().is_empty());
    }
}
