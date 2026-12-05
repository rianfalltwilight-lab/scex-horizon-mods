//! 公平分配用到的纯函数：规划网格的换算、阶段需求、两种最大最小均分、源的访问顺序。
//! Java: core/runtime/energy/engine/FairShareDistributor.java 的 `toCoarse`、`fromCoarse`、`stageDemand`、
//! `maxMinLossless`、`maxMinWeighted`、`sourceOrder`、`rotationKey`

use super::{COARSE_MASK, COARSE_STEP, FairShareError, MAX_COARSE, SHIFT, Source};
use crate::core::runtime::energy::engine::consts::{COARSE_BITS, MAX_RANK};
use crate::core::runtime::energy::engine::energy_amount::EnergyAmount;

/// 换到规划网格：向下取整并截断到 2^38 EU。Java: `toCoarse`
#[inline]
pub(crate) fn to_coarse(amount: EnergyAmount) -> i64 {
    let shifted = amount.units() >> SHIFT;
    if shifted >= MAX_COARSE as u128 {
        MAX_COARSE
    } else {
        shifted as i64
    }
}

/// 从规划网格换回来，精确。Java: `fromCoarse`
#[inline]
pub(crate) fn from_coarse(value: i64) -> Result<EnergyAmount, FairShareError> {
    if value < 0 {
        return Err(FairShareError::NegativePlannedEnergy);
    }
    Ok(EnergyAmount::from_units_unchecked((value as u128) << SHIFT))
}

/// Java: `fromCoarse(value).toDouble()`，同样的两步浮点运算（整数部分 + 小数部分 × 2^-24）。
#[inline]
pub(super) fn coarse_to_double(value: i64) -> f64 {
    (value >> COARSE_BITS) as f64 + (value & COARSE_MASK) as f64 * COARSE_STEP
}

/// 一个接收方在一个阶段的需求。`rate_left < 0` 表示没有额定限制。Java: `stageDemand`
#[inline]
pub(crate) fn stage_demand(
    stage: u8,
    receiver_class: u8,
    room: i64,
    rate_left: i64,
    relay_left: i64,
) -> i64 {
    let rated = if rate_left >= 0 {
        room.min(rate_left)
    } else {
        room
    };
    match stage {
        0 => {
            if receiver_class == 0 {
                rated
            } else {
                rated.min(relay_left)
            }
        }
        1 => {
            if receiver_class == 0 {
                room
            } else {
                0
            }
        }
        2 => {
            if receiver_class == 1 {
                rated
            } else {
                0
            }
        }
        _ => {
            if receiver_class == 1 {
                room
            } else {
                0
            }
        }
    }
}

/// 无损的最大最小均分，在规划网格里精确：每个接收方得到 `min(want, level)`，`level` 是预算付得起的
/// 最高水位；除不尽的余数（每个接收方不到一步）给排在前面、需求高于水位的接收方。
/// 结果写进 `planned`（和 `want` 等长）。Java: `maxMinLossless`
pub(crate) fn max_min_lossless(
    want: &[i64],
    budget: i64,
    sorted: &mut Vec<i64>,
    planned: &mut Vec<i64>,
) {
    planned.clear();
    let mut total = 0i64;
    let mut count = 0i64;
    for &w in want {
        if w > 0 {
            total = total.saturating_add(w);
            count += 1;
        }
    }
    if total <= budget {
        planned.extend_from_slice(want);
        return;
    }
    sorted.clear();
    sorted.extend(want.iter().copied().filter(|&w| w > 0));
    sorted.sort_unstable();
    let (mut left, mut level, mut extra) = (budget, 0i64, 0i64);
    let mut remaining = count;
    for &w in sorted.iter() {
        // w * remaining <= left，不会溢出
        if w <= left / remaining {
            left -= w;
            remaining -= 1;
            continue;
        }
        level = left / remaining;
        extra = left - level * remaining;
        break;
    }
    for &w in want {
        if w <= 0 {
            planned.push(0);
        } else if w <= level {
            planned.push(w);
        } else if extra > 0 {
            planned.push(level + 1);
            extra -= 1;
        } else {
            planned.push(level);
        }
    }
}

/// 带比例线损的最大最小均分：所有接收方同一个输送水位，给条目 `i` 输送 `c` 的成本是 `c × (1 + f[i])`。
/// 调用方再用剩余预算给每笔输送封顶。Java: `maxMinWeighted`
pub(crate) fn max_min_weighted(
    want: &[i64],
    f: &[f64],
    budget: i64,
    order: &mut Vec<u32>,
    planned: &mut Vec<i64>,
) {
    planned.clear();
    let mut cost = 0.0f64;
    for (c, &w) in want.iter().enumerate() {
        if w > 0 {
            cost += w as f64 * (1.0 + f[c]);
        }
    }
    if cost <= budget as f64 {
        planned.extend_from_slice(want);
        return;
    }
    order.clear();
    order.extend((0..want.len() as u32).filter(|&c| want[c as usize] > 0));
    // Java 用稳定排序（按需求），需求相同的保持下标顺序；按（需求，下标）排序得到同样的次序。
    // 后面的浮点求和按这个次序做，次序不同结果的末位会不同。
    order.sort_unstable_by_key(|&c| (want[c as usize], c));
    let mut weight = 0.0f64;
    for &c in order.iter() {
        weight += 1.0 + f[c as usize];
    }
    let mut left = budget as f64;
    let mut level = f64::MAX;
    for &c in order.iter() {
        let c = c as usize;
        let w = want[c] as f64;
        if w * weight <= left {
            left -= w * (1.0 + f[c]);
            weight -= 1.0 + f[c];
            continue;
        }
        level = left / weight;
        break;
    }
    // Java: `(long) Math.floor(level)`，超出 long 时饱和；`as` 也是饱和转换。
    let cap = level.floor() as i64;
    for &w in want {
        planned.push(if w > 0 { w.min(cap) } else { 0 });
    }
}

/// 源的访问顺序：按次序从 0 到 [`MAX_RANK`]，每个次序内从 `rotation mod 数量` 开始轮转。
/// Java: `sourceOrder`
pub(crate) fn source_order(sources: &[Source], rotation: i64, order: &mut Vec<u32>) {
    order.clear();
    for wanted in 0..=MAX_RANK {
        let size = sources.iter().filter(|s| s.rank == wanted).count();
        if size == 0 {
            continue;
        }
        let start = rotation.rem_euclid(size as i64) as usize;
        let members = || {
            sources
                .iter()
                .enumerate()
                .filter(move |(_, s)| s.rank == wanted)
                .map(|(i, _)| i as u32)
        };
        order.extend(members().skip(start));
        order.extend(members().take(start));
    }
}

/// 一轮实际用到的 `rotation` 部分：每个次序内访问的起点。键相同则访问顺序相同，
/// 引擎用它做稳态窗口重放的键。Java: `rotationKey`（0.1.10.20 G2、0.1.10.22）
pub fn rotation_key(sources: &[Source], rotation: i64) -> i64 {
    let mut key = 0i64;
    for wanted in 0..=MAX_RANK {
        let size = sources.iter().filter(|s| s.rank == wanted).count() as i64;
        let start = if size == 0 {
            0
        } else {
            rotation.rem_euclid(size)
        };
        key = key.wrapping_mul(4096).wrapping_add(start);
    }
    key
}
