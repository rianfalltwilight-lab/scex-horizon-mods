//! 引擎内部用的快速哈希。标准库默认的 SipHash 防碰撞攻击但慢；这里的键是方块坐标、区块坐标和
//! 小整数，全部来自服务器自己，用乘法混合 + MurmurHash3 的 64 位收尾就够了。
//!
//! Java 版在 0.1.10.44（P-7）遇到过同样的问题：`Long.hashCode(x << 32 | z)` 是 `x ^ z`，8 × 8 个区块
//! 落进 8 个桶，于是 `ConductorRegistry.chunkKey` 改用 MurmurHash3 的 64 位收尾函数。这里用的是
//! 同一个收尾函数。

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// 不分配、无状态种子的哈希器。只在引擎内部的表上用。
#[derive(Clone, Copy, Default)]
pub struct FastHasher(u64);

impl FastHasher {
    #[inline]
    fn add(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for FastHasher {
    /// MurmurHash3 的 64 位收尾函数（双射）。
    // Java: core/runtime/energy/engine/ConductorRegistry.java chunkKey
    #[inline]
    fn finish(&self) -> u64 {
        let mut key = self.0;
        key = (key ^ (key >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        key = (key ^ (key >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        key ^ (key >> 33)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.add(byte as u64);
        }
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.add(value as u64);
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.add(value as u64);
    }

    #[inline]
    fn write_i32(&mut self, value: i32) {
        self.add(value as u32 as u64);
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }

    #[inline]
    fn write_i64(&mut self, value: i64) {
        self.add(value as u64);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }
}

pub type FastBuildHasher = BuildHasherDefault<FastHasher>;
pub type FastMap<K, V> = HashMap<K, V, FastBuildHasher>;
pub type FastSet<K> = HashSet<K, FastBuildHasher>;

#[cfg(test)]
mod tests {
    use super::*;

    // 不写 `use std::hash::Hash;`：`cargo horizon-mod check` 看到它会把整个模组的 `#[derive(Hash)]`
    // 当成可能不是标准库的 derive（见 PORTING.md）。
    fn hash_of<T: std::hash::Hash>(value: T) -> u64 {
        let mut hasher = FastHasher::default();
        value.hash(&mut hasher);
        hasher.finish()
    }

    // Java: ConductorRegistry.java chunkKey 的注释（0.1.10.44 P-7）：8 × 8 个区块以前落进 8 个桶。
    // 这里检查同样的输入不再挤在一起：64 个相邻区块坐标的哈希低 6 位至少占 32 个不同的值。
    #[test]
    fn neighbouring_chunk_keys_spread_over_buckets() {
        let mut low_bits = FastSet::default();
        let mut all = FastSet::default();
        for x in 0..8i32 {
            for z in 0..8i32 {
                let hash = hash_of((x, z));
                low_bits.insert(hash & 63);
                all.insert(hash);
            }
        }
        assert_eq!(all.len(), 64);
        assert!(low_bits.len() >= 32, "only {} buckets", low_bits.len());
    }

    #[test]
    fn equal_keys_hash_equal() {
        assert_eq!(hash_of((1i32, -2i32, 3i32)), hash_of((1i32, -2i32, 3i32)));
        assert_ne!(hash_of((1i32, -2i32, 3i32)), hash_of((3i32, -2i32, 1i32)));
    }
}
