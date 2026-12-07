//! 一个窗口的公平分配：把路由表变成分配器要的域，以及每个源、每个汇在这一轮里的参数。
//! Java: IndependentSiEnergy.java 的 `domains`、`fairSources`、`fairReceivers` 里的 `ratedInput` 和
//!       `relayDemand`、`windowOffer`
//!
//! 从 `settle.rs` 拆出来的（每个文件不超过 600 行），逻辑没有变。

use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::conductor_registry::Position;
use crate::core::runtime::energy::engine::domain_distributor::Domain;
use crate::core::runtime::energy::engine::energy_mode::DispatchMode;
use crate::core::runtime::energy::engine::fair_share::Source;
use crate::core::runtime::energy::engine::hash::FastMap;
use crate::core::runtime::energy::engine::packet_allowance::PacketAllowance;
use crate::core::runtime::energy::engine::route_costs::LossRow;

use super::super::window::Port;
use super::super::{GridError, PortSpec};
use super::{Pass, Workspace};

/// 这个窗口里一个源能给的量。Java: `windowOffer(port, allowances, packetLimit)`
pub(super) fn window_offer(
    allowance: &Option<PacketAllowance>,
    port: &Port,
    live_offer: EnergyAmount,
    packet_limit: i32,
) -> EnergyAmount {
    allowance
        .as_ref()
        .and_then(|allowance| {
            allowance
                .quote(port.spec.policy, live_offer, packet_limit)
                .ok()
        })
        .unwrap_or(EnergyAmount::ZERO)
}

impl Workspace {
    /// 把路由表变成分配器要的域，跑一轮公平分配，结果在 `self.round` 里。
    /// Java: `domains(plan, …)` + `FairShareDistributor.allocate(…)`
    pub(super) fn allocate(&mut self, pass: &Pass<'_>) -> Result<(), GridError> {
        let width = self.table.width;
        // 域按第一次出现的顺序，域里的条目按记下的顺序；没有额度的源的条目不进域。
        // `row` 就是条目记下的次序、互不相同，所以按（域，行）的不稳定排序和稳定排序结果一样，
        // 而且不分配（稳定排序超过 20 项要一块临时内存）。
        self.table
            .entries
            .sort_unstable_by_key(|entry| (entry.domain, entry.row));
        self.ids.clear();
        self.table_rows.clear();
        self.ranges.clear();
        // 这两个数组借着 `table.losses` 和 `ids`，不能直接留在 `self` 里；留下的是它们的容量。
        let mut rows: Vec<LossRow<'_>> = recycle(std::mem::take(&mut self.row_buffer));
        let mut domains: Vec<Domain<'_, LossRow<'_>>> =
            recycle(std::mem::take(&mut self.domain_buffer));
        let mut current = None;
        for entry in &self.table.entries {
            if self.budgets[entry.source as usize].is_zero() {
                continue;
            }
            if current != Some(entry.domain) {
                current = Some(entry.domain);
                self.ranges.push((rows.len() as u32, rows.len() as u32));
            }
            let start = entry.row as usize * width;
            rows.push(LossRow(&self.table.losses[start..start + width]));
            self.ids.push(entry.source);
            self.table_rows.push(entry.row);
            if let Some(range) = self.ranges.last_mut() {
                range.1 = rows.len() as u32;
            }
        }
        for &(start, end) in &self.ranges {
            let (start, end) = (start as usize, end as usize);
            let domain = Domain::new(&self.ids[start..end], &rows[start..end]);
            domains.push(domain.map_err(GridError::of)?);
        }
        let allocated = self.planner.allocate(
            &self.fair_sources,
            &domains,
            &self.receiver_ids,
            &self.fair_receivers,
            &self.shared,
            pass.mode.line_loss,
            pass.rotation,
            &mut self.round,
        );
        self.domain_buffer = recycle(domains);
        self.row_buffer = recycle(rows);
        allocated.map_err(GridError::of)
    }
}

/// 把一个缓冲清空，换成元素类型只差生命周期的另一个缓冲，留着它的容量。
///
/// 全是安全代码：`into_iter().map().collect()` 在两种元素布局相同时由标准库就地收集（不新分配）。
/// 这是标准库的优化而不是承诺；`tests.rs` 的 `a_steady_tick_does_not_allocate` 盯着它，哪天不再
/// 就地收集，那条测试会失败。
fn recycle<A, B>(mut buffer: Vec<A>) -> Vec<B> {
    buffer.clear();
    buffer.into_iter().map(|_| unreachable!()).collect()
}

/// 公平分配里的一个源：预算、包大小、类别（储能是 1）和调度次序。
/// Java: `fairSources`（没有外来方块和并网接口的分支；电池组 `bankGroup` 没搬，都是 -1）
pub(super) fn fair_source(
    spec: &PortSpec,
    budget: EnergyAmount,
    mode: DispatchMode,
) -> Result<Source, GridError> {
    let storage = spec.storage;
    let fuel = !storage && spec.dispatchable;
    let rank = match (mode, storage, fuel) {
        (DispatchMode::Merit, true, _) => 2,
        (DispatchMode::Merit, false, true) => 1,
        (DispatchMode::Economic, true, _) => 1,
        (DispatchMode::Economic, false, true) => 2,
        (DispatchMode::Rotation, true, _) => 1,
        _ => 0,
    };
    let charges = !(mode == DispatchMode::Economic && fuel);
    let packet = spec.policy.packet_size().max(1);
    Source::new(budget, packet, u8::from(storage), rank, charges, -1).map_err(GridError::of)
}

/// 一个汇这个 tick 还剩的额定输入；没有额定限制时是 `None`。Java: `ratedInput(grid, sink)`
/// （FE 账本这个 tick 已经收的量还没接进来）
pub(super) fn rated_input(
    received_this_tick: &FastMap<Position, EnergyAmount>,
    port: &Port,
) -> Result<Option<EnergyAmount>, GridError> {
    if port.spec.max_receive <= 0 {
        return Ok(None);
    }
    let used = received_this_tick.get(&port.at).copied();
    let left = used
        .unwrap_or(EnergyAmount::ZERO)
        .room_below(port.spec.max_receive);
    left.map(Some).map_err(GridError::of)
}

/// 0.1.10.12：储能汇的中继需求：它一个 tick 的输出（包大小 × 包数）减去它现在有的。
/// Java: `relayDemand(sink)`
pub(super) fn relay_demand(spec: &PortSpec, held: EnergyAmount) -> Result<EnergyAmount, GridError> {
    let (packet, packets) = (spec.policy.packet_size(), spec.policy.packet_count());
    if spec.outputs == 0 || packet <= 0 || packets <= 0 {
        return Ok(EnergyAmount::ZERO);
    }
    let per_tick = packet.saturating_mul(i64::from(packets));
    held.room_below(per_tick).map_err(GridError::of)
}
