//! 一轮分配的主体和它的工作区。
//! Java: core/runtime/energy/engine/FairShareDistributor.java 的 `allocate`、`pools`、`PoolKey`

use std::hash::Hasher;

use super::share::{coarse_to_double, from_coarse, max_min_lossless, max_min_weighted};
use super::share::{source_order, stage_demand, to_coarse};
use super::{Delivery, FairShareError, Receiver, Round, Source};
use crate::core::runtime::energy::engine::consts::{POOL_PASSES, STAGE_ORDER, TIERS};
use crate::core::runtime::energy::engine::domain_distributor::{Domain, SharedStorage};
use crate::core::runtime::energy::engine::hash::FastHasher;
use crate::core::runtime::energy::engine::line_loss::LineLoss;
use crate::core::runtime::energy::engine::route_costs::RouteCosts;

/// 分配器和它的工作区。每个电网（或每个线程）留一个，反复调用 [`FairShareDistributor::allocate`]。
#[derive(Clone, Debug, Default)]
pub struct FairShareDistributor {
    // 每个源
    own_receiver: Vec<i32>,
    budget: Vec<i64>,
    initial_budget: Vec<i64>,
    debits: Vec<i64>,
    // 每个接收方
    bound: Vec<bool>,
    room: Vec<i64>,
    rate_left: Vec<i64>,
    relay_left: Vec<i64>,
    credits: Vec<i64>,
    // 源 × 接收方，按行展开
    link_domain: Vec<i32>,
    link_entry: Vec<u32>,
    link_loss: Vec<i64>,
    link_milli: Vec<i64>,
    pair_credit: Vec<i64>,
    pair_loss: Vec<i64>,
    pair_used: Vec<bool>,
    // 每个源可达的接收方（压缩行）
    linked_start: Vec<u32>,
    linked: Vec<u32>,
    fraction: Vec<f64>,
    // 池
    order: Vec<u32>,
    pool_of: Vec<u32>,
    pool_lead: Vec<u32>,
    pool_hash: Vec<u64>,
    pool_start: Vec<u32>,
    pool_fill: Vec<u32>,
    pool_members: Vec<u32>,
    pool_fraction: Vec<f64>,
    // 一个阶段里的一个池
    want: Vec<i64>,
    planned: Vec<i64>,
    sorted: Vec<i64>,
    sort_order: Vec<u32>,
}

impl FairShareDistributor {
    pub fn new() -> Self {
        Self::default()
    }

    /// 分配一轮。纯函数：不读写世界，不改输入；结果写进 `round`（先清空）。
    ///
    /// - `sources`：源，下标就是域条目里的源下标
    /// - `domains`：路由组（只读可达性和损耗）
    /// - `contacts`：每个接收方在代价表里的接触点下标
    /// - `receivers`：接收方
    /// - `shared`：既是源又是接收方的端口
    /// - `loss`：线损模型
    /// - `rotation`：源访问顺序的起始偏移（引擎传世界时间）
    ///
    /// 出错时 `round` 的内容没有意义。Java: `FairShareDistributor.allocate`
    #[allow(clippy::too_many_arguments)]
    pub fn allocate<R: RouteCosts>(
        &mut self,
        sources: &[Source],
        domains: &[Domain<'_, R>],
        contacts: &[i32],
        receivers: &[Receiver],
        shared: &[SharedStorage],
        loss: LineLoss,
        rotation: i64,
        round: &mut Round,
    ) -> Result<(), FairShareError> {
        let source_count = sources.len();
        let receiver_count = receivers.len();
        if contacts.len() != receiver_count {
            return Err(FairShareError::ReceiverVectorLengths);
        }
        let lossless = loss == LineLoss::Lossless;

        // 共享储能：源 -> 它自己的接收方。
        self.own_receiver.clear();
        self.own_receiver.resize(source_count, -1);
        self.bound.clear();
        self.bound.resize(receiver_count, false);
        for binding in shared {
            let (source, receiver) = (binding.source() as usize, binding.receiver() as usize);
            if source >= source_count
                || receiver >= receiver_count
                || self.own_receiver[source] >= 0
                || self.bound[receiver]
            {
                return Err(FairShareError::InvalidSharedStorage);
            }
            self.own_receiver[source] = receiver as i32;
            self.bound[receiver] = true;
        }

        self.budget.clear();
        self.budget
            .extend(sources.iter().map(|s| to_coarse(s.budget)));
        self.initial_budget.clear();
        self.initial_budget.extend_from_slice(&self.budget);
        self.debits.clear();
        self.debits.resize(source_count, 0);

        let mut tier_used = [false; TIERS];
        self.room.clear();
        self.rate_left.clear();
        self.relay_left.clear();
        for receiver in receivers {
            tier_used[receiver.tier as usize] = true;
            self.room.push(to_coarse(receiver.room));
            self.rate_left.push(match receiver.rated {
                Some(rated) => to_coarse(rated),
                None => -1,
            });
            self.relay_left.push(if receiver.receiver_class == 1 {
                to_coarse(receiver.relay)
            } else {
                0
            });
        }
        self.credits.clear();
        self.credits.resize(receiver_count, 0);

        self.select_links(sources, domains, contacts, receivers, lossless, round)?;

        source_order(sources, rotation, &mut self.order);
        self.build_pools(sources);

        self.pair_used.clear();
        self.pair_used.resize(source_count, false);
        // 行在第一次用到时才清零，这里只保证长度。
        let cells = source_count * receiver_count;
        if self.pair_credit.len() < cells {
            self.pair_credit.resize(cells, 0);
            self.pair_loss.resize(cells, 0);
        }
        let mut loss_total = 0i64;

        // 0.1.11.276：先按优先级，优先级内按 STAGE_ORDER。
        for step in 0..4 * TIERS {
            let stage_tier = (step / 4) as u8;
            let stage = STAGE_ORDER[step % 4];
            if !tier_used[stage_tier as usize] {
                continue;
            }
            for pool in 0..self.pool_lead.len() {
                let members = &self.pool_members
                    [self.pool_start[pool] as usize..self.pool_start[pool + 1] as usize];
                let lead = members[0] as usize;
                if stage >= 2 && !sources[lead].charges_storage {
                    continue;
                }
                let first = self.linked_start[lead] as usize;
                let target_count = self.linked_start[lead + 1] as usize - first;
                // 池 = 一个源，或同类、连接相同的多个源，相当于预算相加的单个源。
                // 0.1.11.281：有线损时成员的损耗比例可以不同；池按每条连接的最大比例规划
                // （不会规划出成员付不起的量），每个成员按自己的比例付损耗，剩下的预算再分（最多 3 轮）。
                let pooled_fraction = members.len() > 1 && !lossless;
                if pooled_fraction {
                    self.pool_fraction.clear();
                    self.pool_fraction
                        .extend_from_slice(&self.fraction[first..first + target_count]);
                    for &member in members {
                        let own = self.linked_start[member as usize] as usize;
                        for c in 0..target_count {
                            if self.fraction[own + c] > self.pool_fraction[c] {
                                self.pool_fraction[c] = self.fraction[own + c];
                            }
                        }
                    }
                }
                for _pass in 0..POOL_PASSES {
                    let f: &[f64] = if pooled_fraction {
                        &self.pool_fraction
                    } else {
                        &self.fraction[first..first + target_count]
                    };
                    let mut pool_budget = 0i64;
                    for &member in members {
                        pool_budget = pool_budget.saturating_add(self.budget[member as usize]);
                    }
                    if pool_budget <= 0 {
                        break;
                    }
                    self.want.clear();
                    let mut any = false;
                    for c in 0..target_count {
                        let r = self.linked[first + c] as usize;
                        let want = if receivers[r].tier != stage_tier {
                            0
                        } else {
                            stage_demand(
                                stage,
                                receivers[r].receiver_class,
                                self.room[r],
                                self.rate_left[r],
                                self.relay_left[r],
                            )
                            .max(0)
                        };
                        self.want.push(want);
                        any |= want > 0;
                    }
                    if !any {
                        break;
                    }
                    // 0.1.10.12：最大最小均分（注水法），取代按需求比例分配。
                    if lossless {
                        max_min_lossless(
                            &self.want,
                            pool_budget,
                            &mut self.sorted,
                            &mut self.planned,
                        );
                    } else {
                        max_min_weighted(
                            &self.want,
                            f,
                            pool_budget,
                            &mut self.sort_order,
                            &mut self.planned,
                        );
                    }
                    let mut member = 0usize;
                    let mut progress = false;
                    for c in 0..target_count {
                        if pool_budget <= 0 {
                            break;
                        }
                        if self.want[c] == 0 {
                            continue;
                        }
                        let r = self.linked[first + c] as usize;
                        let mut credit = self.want[c].min(self.planned[c]);
                        let path_loss = if f[c] == 0.0 {
                            0
                        } else {
                            (credit as f64 * f[c]).floor() as i64
                        };
                        // 以剩余预算为上限，舍入误差不会超支。
                        if credit.wrapping_add(path_loss) > pool_budget {
                            credit = if f[c] == 0.0 {
                                pool_budget
                            } else {
                                (pool_budget as f64 / (1.0 + f[c])).floor() as i64
                            };
                        }
                        if credit <= 0 {
                            continue;
                        }
                        // 西北角法则：按访问顺序由池成员支付这笔输送，各自按自己连接的损耗。
                        let mut credit_left = credit;
                        let mut paid_credit = 0i64;
                        while credit_left > 0 && member < members.len() {
                            let payer = members[member] as usize;
                            let own = self.fraction[self.linked_start[payer] as usize + c];
                            let afford = if own == 0.0 {
                                self.budget[payer]
                            } else {
                                (self.budget[payer] as f64 / (1.0 + own)).floor() as i64
                            };
                            let credit_part = credit_left.min(afford);
                            if credit_part <= 0 {
                                member += 1;
                                continue;
                            }
                            let loss_part = if own == 0.0 {
                                0
                            } else {
                                (self.budget[payer] - credit_part)
                                    .min((credit_part as f64 * own).floor() as i64)
                            };
                            let take = credit_part + loss_part;
                            self.budget[payer] -= take;
                            self.debits[payer] += take;
                            pool_budget -= take;
                            credit_left -= credit_part;
                            paid_credit += credit_part;
                            loss_total = loss_total.wrapping_add(loss_part);
                            let own_receiver = self.own_receiver[payer];
                            if own_receiver >= 0 {
                                let own_receiver = own_receiver as usize;
                                self.room[own_receiver] =
                                    self.room[own_receiver].wrapping_add(take);
                            }
                            let row = payer * receiver_count;
                            if !self.pair_used[payer] {
                                self.pair_used[payer] = true;
                                self.pair_credit[row..row + receiver_count].fill(0);
                                self.pair_loss[row..row + receiver_count].fill(0);
                            }
                            self.pair_credit[row + r] += credit_part;
                            self.pair_loss[row + r] += loss_part;
                            if credit_left > 0 {
                                member += 1;
                            }
                        }
                        if paid_credit <= 0 {
                            continue;
                        }
                        progress = true;
                        self.credits[r] = self.credits[r].wrapping_add(paid_credit);
                        self.room[r] = self.room[r].wrapping_sub(paid_credit);
                        if self.rate_left[r] >= 0 {
                            self.rate_left[r] = (self.rate_left[r] - paid_credit).max(0);
                        }
                        if stage == 0 && receivers[r].receiver_class == 1 {
                            self.relay_left[r] = (self.relay_left[r] - paid_credit).max(0);
                        }
                        if member >= members.len() {
                            break;
                        }
                    }
                    for &payer in members {
                        if self.budget[payer as usize] < 0 {
                            return Err(FairShareError::SourceOverspent);
                        }
                    }
                    // 无损的池规划多少就付多少：一轮，和 0.1.11.281 之前一样。
                    if !progress || lossless {
                        break;
                    }
                }
            }
        }

        self.write_round(sources, receiver_count, loss_total, round)
    }

    /// 给每个（源、接收方）选损耗最低的路由；相同时保留域和条目顺序里的第一条（确定性）。
    /// `link_domain < 0` = 没有路由。然后压缩每个源可达的接收方和每条连接的损耗比例。
    /// 0.1.11.31：有效损耗相同时由导体的物理损耗决定，所以无损模式下较短的路由仍然胜出。
    fn select_links<R: RouteCosts>(
        &mut self,
        sources: &[Source],
        domains: &[Domain<'_, R>],
        contacts: &[i32],
        receivers: &[Receiver],
        lossless: bool,
        round: &mut Round,
    ) -> Result<(), FairShareError> {
        let source_count = sources.len();
        let receiver_count = receivers.len();
        let cells = source_count * receiver_count;
        self.link_domain.clear();
        self.link_domain.resize(cells, -1);
        self.link_entry.clear();
        self.link_entry.resize(cells, 0);
        self.link_loss.clear();
        self.link_loss.resize(cells, 0);
        self.link_milli.clear();
        self.link_milli.resize(cells, 0);
        round.loss_cut.clear();
        round.loss_cut.resize(receiver_count, false);
        for (d, domain) in domains.iter().enumerate() {
            for (entry, (&source, route)) in
                domain.sources().iter().zip(domain.routes()).enumerate()
            {
                let source = source as usize;
                if source >= source_count {
                    return Err(FairShareError::InvalidDomainSource);
                }
                let from = &sources[source];
                let den = 1000i64
                    .checked_mul(from.packet)
                    .ok_or(FairShareError::ArithmeticOverflow)?;
                let own = self.own_receiver[source];
                let row = source * receiver_count;
                for (r, to) in receivers.iter().enumerate() {
                    if r as i32 == own {
                        continue;
                    }
                    // 0.1.11.275：同一个电池组内部不互相充电
                    if from.group >= 0 && from.group == to.group {
                        continue;
                    }
                    // 0.1.11.1：拒绝储能电的接收方和储能类源之间没有连接
                    if from.source_class == 1 && !to.from_storage {
                        continue;
                    }
                    let Some(milli) = route.loss_milli_to(contacts[r]) else {
                        continue;
                    };
                    if milli < 0 {
                        return Err(FairShareError::NegativeRouteLoss);
                    }
                    if !lossless && milli >= den {
                        // 损耗吃掉整个包。
                        round.loss_cut[r] = true;
                        continue;
                    }
                    let effective = if lossless { 0 } else { milli };
                    let cell = row + r;
                    if self.link_domain[cell] < 0
                        || effective < self.link_loss[cell]
                        || (effective == self.link_loss[cell] && milli < self.link_milli[cell])
                    {
                        self.link_domain[cell] = d as i32;
                        self.link_entry[cell] = entry as u32;
                        self.link_loss[cell] = effective;
                        self.link_milli[cell] = milli;
                    }
                }
            }
        }

        self.linked_start.clear();
        self.linked.clear();
        self.fraction.clear();
        for (i, source) in sources.iter().enumerate() {
            self.linked_start.push(self.linked.len() as u32);
            let den = 1000.0 * source.packet as f64;
            let row = i * receiver_count;
            for r in 0..receiver_count {
                if self.link_domain[row + r] >= 0 {
                    self.linked.push(r as u32);
                    self.fraction.push(self.link_loss[row + r] as f64 / den);
                }
            }
        }
        self.linked_start.push(self.linked.len() as u32);
        Ok(())
    }

    /// 把工作区里的结果写进 `round`：每个（源、接收方）对一笔输送（先按源、再按接收方），
    /// 各端的合计，以及守恒检查。
    fn write_round(
        &mut self,
        sources: &[Source],
        receiver_count: usize,
        loss_total: i64,
        round: &mut Round,
    ) -> Result<(), FairShareError> {
        round.deliveries.clear();
        // 每个已连接的（源、接收方）对最多一笔：按上限预留，输送笔数随轮转变化时也不再分配。
        round.deliveries.reserve(self.linked.len());
        for (source, from) in sources.iter().enumerate() {
            if !self.pair_used[source] {
                continue;
            }
            let row = source * receiver_count;
            for r in 0..receiver_count {
                let credit = self.pair_credit[row + r];
                if credit <= 0 {
                    continue;
                }
                let path_loss = self.pair_loss[row + r];
                // 0.1.11.31（线缆审计 D3）：包是源的包，以它本 tick 能给出的量为上限；
                // 接收方的剩余容量不再压低它。
                let offered = coarse_to_double(self.initial_budget[source]);
                let debit = coarse_to_double(credit + path_loss);
                let voltage = (from.packet as f64).min(debit.max(offered));
                round.deliveries.push(Delivery {
                    domain: self.link_domain[row + r] as u32,
                    entry: self.link_entry[row + r],
                    source: source as u32,
                    receiver: r as u32,
                    credit: from_coarse(credit)?,
                    path_loss: from_coarse(path_loss)?,
                    voltage,
                });
            }
        }

        let (mut debit_total, mut credit_total) = (0i64, 0i64);
        round.debits.clear();
        for &debit in &self.debits {
            debit_total = debit_total
                .checked_add(debit)
                .ok_or(FairShareError::ArithmeticOverflow)?;
            round.debits.push(from_coarse(debit)?);
        }
        round.credits.clear();
        for &credit in &self.credits {
            credit_total = credit_total
                .checked_add(credit)
                .ok_or(FairShareError::ArithmeticOverflow)?;
            round.credits.push(from_coarse(credit)?);
        }
        let paid = credit_total
            .checked_add(loss_total)
            .ok_or(FairShareError::ArithmeticOverflow)?;
        if debit_total != paid {
            return Err(FairShareError::LostEnergy);
        }
        round.dissipated = from_coarse(loss_total)?;
        Ok(())
    }

    /// 把源按访问顺序归成池：类别、次序、是否给储能充电和可达接收方都相同的源进同一个池
    /// （0.1.11.281 起有线损时也合并）。池的顺序是它第一个成员出现的顺序，成员保持访问顺序。
    /// 共享母线上输送笔数因此接近 `S + R` 而不是 `S × R`。Java: `pools` + `PoolKey`
    fn build_pools(&mut self, sources: &[Source]) {
        self.pool_of.clear();
        self.pool_lead.clear();
        self.pool_hash.clear();
        for &source in &self.order {
            let source = source as usize;
            let links = &self.linked
                [self.linked_start[source] as usize..self.linked_start[source + 1] as usize];
            let key = &sources[source];
            let mut hasher = FastHasher::default();
            hasher.write_u8(key.source_class);
            hasher.write_u8(key.rank);
            hasher.write_u8(key.charges_storage as u8);
            for &link in links {
                hasher.write_u32(link);
            }
            let hash = hasher.finish();
            let found = (0..self.pool_lead.len()).find(|&pool| {
                if self.pool_hash[pool] != hash {
                    return false;
                }
                let lead = self.pool_lead[pool] as usize;
                let other = &sources[lead];
                other.source_class == key.source_class
                    && other.rank == key.rank
                    && other.charges_storage == key.charges_storage
                    && self.linked
                        [self.linked_start[lead] as usize..self.linked_start[lead + 1] as usize]
                        == *links
            });
            match found {
                Some(pool) => self.pool_of.push(pool as u32),
                None => {
                    self.pool_of.push(self.pool_lead.len() as u32);
                    self.pool_lead.push(source as u32);
                    self.pool_hash.push(hash);
                }
            }
        }
        let pool_count = self.pool_lead.len();
        self.pool_start.clear();
        self.pool_start.resize(pool_count + 1, 0);
        for &pool in &self.pool_of {
            self.pool_start[pool as usize + 1] += 1;
        }
        for pool in 0..pool_count {
            self.pool_start[pool + 1] += self.pool_start[pool];
        }
        self.pool_fill.clear();
        self.pool_fill
            .extend_from_slice(&self.pool_start[..pool_count]);
        self.pool_members.clear();
        self.pool_members.resize(self.order.len(), 0);
        for (k, &pool) in self.pool_of.iter().enumerate() {
            let at = self.pool_fill[pool as usize];
            self.pool_members[at as usize] = self.order[k];
            self.pool_fill[pool as usize] = at + 1;
        }
    }
}

/// 一次性的分配：新建工作区和结果。测试和冷路径用；每 tick 的结算用
/// [`FairShareDistributor::allocate`] 重复使用工作区。
pub fn allocate<R: RouteCosts>(
    sources: &[Source],
    domains: &[Domain<'_, R>],
    contacts: &[i32],
    receivers: &[Receiver],
    shared: &[SharedStorage],
    loss: LineLoss,
    rotation: i64,
) -> Result<Round, FairShareError> {
    let mut round = Round::new();
    FairShareDistributor::new().allocate(
        sources, domains, contacts, receivers, shared, loss, rotation, &mut round,
    )?;
    Ok(round)
}
