//! 过压爆炸对实体的伤害场：从爆心朝 15 个方向各走 4 步，没被挡住的方向留下一个点；实体离每个点
//! 5 格以内各受 2 点伤害。
//! Java: core/platform/neoforge/energy/SmallBlastField.java（不引用世界、实体、注册表）

/// 采样的方向数：3 个纬度 × 5 个经度。
// Java: SmallBlastField 构造函数 `for (latitude < 3) for (longitude < 5)`
const LATITUDES: u32 = 3;
const LONGITUDES: u32 = 5;
pub const SAMPLES: usize = (LATITUDES * LONGITUDES) as usize;

/// 每个方向走几步（每步 1 格）。
// Java: SmallBlastField 构造函数 `for (int step = 0; step < 4; step++)`
const STEPS: u32 = 4;

/// 一个点的伤害半径的平方（5 格）和每个点的伤害。
// Java: SmallBlastField.damageAt `if (dx * dx + dy * dy + dz * dz <= 25) result += 2`
const REACH_SQUARED: f64 = 25.0;
const DAMAGE_PER_POINT: i32 = 2;

/// 支持的世界坐标范围。
// Java: SmallBlastField 构造函数 `Math.abs(x) > 30_000_000` → "Field outside supported world coordinates"
const COORDINATE_LIMIT: f64 = 30_000_000.0;

/// Java 抛 `IllegalArgumentException` 的两种情况。`Display` 是 Java 的异常消息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlastFieldError {
    NonFinite,
    OutsideWorld,
}

impl std::fmt::Display for BlastFieldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NonFinite => "Non-finite field coordinates",
            Self::OutsideWorld => "Field outside supported world coordinates",
        })
    }
}

impl std::error::Error for BlastFieldError {}

fn finite(at: [f64; 3]) -> Result<(), BlastFieldError> {
    if at.iter().all(|axis| axis.is_finite()) {
        Ok(())
    } else {
        Err(BlastFieldError::NonFinite)
    }
}

/// Java: `SmallBlastField`。不分配：最多 15 个点放在数组里。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmallBlastField {
    points: [[f64; 3]; SAMPLES],
    count: usize,
}

impl SmallBlastField {
    /// 从 `origin` 采样。`blocked(x, y, z)` 回答那一格挡不挡（不是空气，或者没加载）。
    /// Java: `new SmallBlastField(x, y, z, occupancy)`
    pub fn new(
        origin: [f64; 3],
        mut blocked: impl FnMut(i32, i32, i32) -> bool,
    ) -> Result<Self, BlastFieldError> {
        finite(origin)?;
        if origin.iter().any(|axis| axis.abs() > COORDINATE_LIMIT) {
            return Err(BlastFieldError::OutsideWorld);
        }
        let mut field = Self {
            points: [[0.0; 3]; SAMPLES],
            count: 0,
        };
        for latitude in 0..LATITUDES {
            for longitude in 0..LONGITUDES {
                // Java: `theta = latitude * 2 * Math.PI / 5, phi = longitude * 2 * Math.PI / 5`
                let theta = f64::from(latitude) * 2.0 * std::f64::consts::PI / 5.0;
                let phi = f64::from(longitude) * 2.0 * std::f64::consts::PI / 5.0;
                let step = [
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ];
                let mut point = origin;
                let mut stopped = false;
                // 位置是一步一步累加出来的（Java 的注释：换成 `origin + 4 * step` 会改变恰好在
                // 边界上的结果）。
                for _ in 0..STEPS {
                    for axis in 0..3 {
                        point[axis] += step[axis];
                    }
                    let cell = point.map(|axis| axis.floor() as i32);
                    if blocked(cell[0], cell[1], cell[2]) {
                        stopped = true;
                        break;
                    }
                }
                if !stopped {
                    field.points[field.count] = point;
                    field.count += 1;
                }
            }
        }
        Ok(field)
    }

    /// 没被挡住的方向数。
    pub fn open_directions(&self) -> usize {
        self.count
    }

    /// 站在 `at` 的实体受的伤害。只对 13 格宽的查询盒子里的实体调用。Java: `damageAt(x, y, z)`
    pub fn damage_at(&self, at: [f64; 3]) -> Result<i32, BlastFieldError> {
        finite(at)?;
        let mut damage = 0;
        for point in &self.points[..self.count] {
            let squared: f64 = (0..3).map(|axis| (at[axis] - point[axis]).powi(2)).sum();
            if squared <= REACH_SQUARED {
                damage += DAMAGE_PER_POINT;
            }
        }
        Ok(damage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: [f64; 3] = [0.5, 64.5, 0.5];

    // Java: SmallBlastField 构造函数：15 个方向（3 × 5）；纬度 0 的 5 个方向都是正上方
    //   （sin 0 = 0，方向 (0, 1, 0)），所以空旷处正上方 4 格有 5 个重合的点。
    //   damageAt：离点 5 格以内每个点 2 点。站在爆心：15 个点都在 4 格处 → 15 × 2 = 30。
    //   正上方 9 格（离那 5 个点 5 格、离别的点更远）：别的 10 个点的 y 分量是
    //   4 × cos(72°) ≈ 1.24 和 4 × cos(144°) ≈ −3.24，离 (0, 9, 0) 都超过 5 格 → 5 × 2 = 10。
    #[test]
    fn an_open_field_has_fifteen_points_four_blocks_out() {
        let field = SmallBlastField::new(CENTER, |_, _, _| false).unwrap();
        assert_eq!(field.open_directions(), 15);
        assert_eq!(field.damage_at(CENTER), Ok(30));
        assert_eq!(field.damage_at([0.5, 73.5, 0.5]), Ok(10));
        // 远处：一个点都够不着。
        assert_eq!(field.damage_at([40.5, 64.5, 0.5]), Ok(0));
    }

    // Java: 构造函数里 `if (occupancy.blocked(floor(px), floor(py), floor(pz))) { blocked = true; break; }`：
    //   四步里任何一步落在被挡的格子里，这个方向就没有点。把爆心正上方那一格（y = 65）挡住：
    //   纬度 0 的 5 个方向第一步就停；纬度 1 的方向第一步的 y 是 64.5 + cos(72°) ≈ 64.81（还在 y = 64
    //   这一层），不受影响；纬度 2 的方向往下走。剩 10 个点 → 站在爆心 20。
    //   全部挡住：没有点，伤害 0。
    #[test]
    fn blocked_directions_leave_no_point() {
        let capped = SmallBlastField::new(CENTER, |x, y, z| (x, y, z) == (0, 65, 0)).unwrap();
        assert_eq!(capped.open_directions(), 10);
        assert_eq!(capped.damage_at(CENTER), Ok(20));
        let sealed = SmallBlastField::new(CENTER, |_, _, _| true).unwrap();
        assert_eq!(sealed.open_directions(), 0);
        assert_eq!(sealed.damage_at(CENTER), Ok(0));
    }

    // Java: `finite(x, y, z)` → "Non-finite field coordinates"；
    //   `Math.abs(x) > 30_000_000` → "Field outside supported world coordinates"。
    #[test]
    fn invalid_coordinates_are_rejected_like_java() {
        let open = |_: i32, _: i32, _: i32| false;
        let nan = SmallBlastField::new([f64::NAN, 0.0, 0.0], open).unwrap_err();
        assert_eq!(nan.to_string(), "Non-finite field coordinates");
        let far = SmallBlastField::new([30_000_001.0, 0.0, 0.0], open).unwrap_err();
        assert_eq!(far.to_string(), "Field outside supported world coordinates");
        assert!(SmallBlastField::new([30_000_000.0, 0.0, 0.0], open).is_ok());
        let field = SmallBlastField::new(CENTER, open).unwrap();
        assert_eq!(
            field.damage_at([0.0, f64::INFINITY, 0.0]),
            Err(BlastFieldError::NonFinite)
        );
    }
}
