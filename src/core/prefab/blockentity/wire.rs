//! 普通线缆的方块实体状态：挡住的方向、颜色、伪装，以及电网要的面掩码。
//! Java: core/prefab/blockentity/AbstractWireBlockEntity.java（容量 0 的能量方块）、
//!       common/blockentity/mio_icif_wire.java（`CableColor` / `BlockedDirections` / `DisguisedBlockId`）、
//!       core/runtime/energy/IndependentSiEnergy.java `conductorFaces(tile)`、
//!       core/api/energy/IColoredEnergyTile.java `connects`
//!
//! 颜色和伪装在 Java 里是 `common` 的 `mio_icif_wire` 的字段，放在 core 是因为电网的面掩码（core 的
//! 胶水，`platform/energy/world.rs`）要读它们；Java 那边经接口 `ICableEnergyNode` /
//! `IColoredEnergyTile` 读，这里直接读存档键。
//!
//! 线缆的方块实体在这个移植里不 tick：Java 的 tick 只做“通电显示”的倒计时和电击检查
//! （`tickPoweredState`、`tickElectricCheck`），电击已经由电网的过压效果做（2.2 第八段），通电显示
//! 是客户端的事，没搬。所以线缆的存档数据只在放下时写一次（[`initial_data`]），之后只有改它的
//! 功能（染色、挡方向、伪装，都还没搬）才会动它。

use std::sync::LazyLock;

use mod_api::{Compound, Tag};

use crate::core::api::energy::storage::CableTier;
use crate::core::platform::nbt::{self, NbtKey, NbtSink, NbtWrite};
use crate::core::runtime::energy::engine::consts::ALL_FACES;

use super::consts::{
    DYE_BLACK, DYE_COLORS, NBT_BLOCKED_DIRECTIONS, NBT_CABLE_COLOR, NBT_DISGUISED_BLOCK,
};
use super::energy_block::EnergyBlock;

/// 线缆的存档键，预先编码好。
pub struct WireKeys {
    /// `CableColor`
    pub color: NbtKey,
    /// `BlockedDirections`
    pub blocked: NbtKey,
    /// `DisguisedBlockId`
    pub disguise: NbtKey,
}

impl WireKeys {
    /// 全局唯一的一份，第一次用到时编码。
    #[inline]
    pub fn get() -> &'static Self {
        static KEYS: LazyLock<WireKeys> = LazyLock::new(|| WireKeys {
            color: nbt::key(NBT_CABLE_COLOR),
            blocked: nbt::key(NBT_BLOCKED_DIRECTIONS),
            disguise: nbt::key(NBT_DISGUISED_BLOCK),
        });
        &KEYS
    }
}

/// 编号 → `DyeColor` 的编号：0..16 原样，别的值是 0（白色）。
/// Java: `DyeColor.byId(id)`（`ByIdMap.OutOfBoundsStrategy.ZERO`）
#[inline]
pub const fn dye_color(id: i32) -> u8 {
    if id >= 0 && id < DYE_COLORS {
        id as u8
    } else {
        0
    }
}

/// 面序号的反方向（下 ↔ 上、北 ↔ 南、西 ↔ 东）。Java: `Direction.getOpposite()`
#[inline]
pub const fn opposite(face: u8) -> u8 {
    face ^ 1
}

/// 一根普通线缆的方块实体自己的状态（能量那部分是容量 0 的 [`EnergyBlock`]，见 [`initial_data`]）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireState {
    /// `DyeColor` 的编号；[`DYE_BLACK`] 是没染色。Java: `cableColor`
    pub color: u8,
    /// 挡住的方向，位 n = 面序号 n。Java: `blockedDirections`
    pub blocked: u8,
    /// 伪装成的方块 id。Java: `disguisedBlockId`
    pub disguise: Option<String>,
}

impl Default for WireState {
    fn default() -> Self {
        Self::new()
    }
}

impl WireState {
    /// 新放下的线缆：黑色、六面都不挡、没有伪装。Java: `mio_icif_wire` 的字段初值
    pub const fn new() -> Self {
        Self {
            color: DYE_BLACK,
            blocked: 0,
            disguise: None,
        }
    }

    /// 这根线缆在 `side` 面上的电气颜色；黑色是 `None`（和任何颜色都连）。颜色不分面。
    /// Java: `mio_icif_wire.getEnergyColor(side)`
    #[inline]
    pub const fn energy_color(&self) -> Option<u8> {
        if self.color == DYE_BLACK {
            None
        } else {
            Some(self.color)
        }
    }

    /// Java: `isDirectionBlocked(dir)`
    #[inline]
    pub const fn is_direction_blocked(&self, face: u8) -> bool {
        face < 6 && self.blocked & (1 << face) != 0
    }

    /// 从存档数据读。Java: `mio_icif_wire.loadAdditional`
    ///
    /// - `CableColor`：有这个键就按 int 读（不是数值是 0），再过 `DyeColor.byId`；没有是黑色。
    /// - `BlockedDirections`：只认 int 标签；高于第 6 位的位丢掉（Java 只看六个方向）。
    /// - `DisguisedBlockId`：Java 是 `ResourceLocation.tryParse(tag.getString(…))`。这里只认字符串
    ///   标签、原样保存，不校验格式（伪装还没搬，没有地方用它）。
    pub fn load(&mut self, tag: &Compound) {
        let keys = WireKeys::get();
        self.color = match tag.get(&keys.color) {
            Some(value) => dye_color(nbt::numeric_as_int(value).unwrap_or(0)),
            None => DYE_BLACK,
        };
        self.blocked = blocked_mask(tag);
        self.disguise = match tag.get(&keys.disguise) {
            Some(Tag::String(id)) => Some(String::from_utf16_lossy(&id.0)),
            _ => None,
        };
    }

    /// 从存档数据建一份。
    pub fn from_saved(tag: &Compound) -> Self {
        let mut state = Self::new();
        state.load(tag);
        state
    }

    /// 存档里有哪些键。Java: `mio_icif_wire.saveAdditional`（伪装为空时没有那个键）
    pub fn write<S: NbtSink>(&self, sink: &mut S) {
        let keys = WireKeys::get();
        sink.put(&keys.color, Tag::Int(i32::from(self.color)));
        sink.put(&keys.blocked, Tag::Int(i32::from(self.blocked)));
        match &self.disguise {
            Some(id) => sink.put_string(&keys.disguise, id),
            None => sink.remove(&keys.disguise),
        }
    }

    /// 发给客户端的那部分，和存档的三个键相同。Java: `mio_icif_wire.getUpdateTag`
    pub fn write_update_tag(&self, tag: &mut Compound) {
        self.write(&mut NbtWrite::new(tag));
    }
}

/// 存档数据里挡住的方向（只认 int 标签）。Java: `mio_icif_wire.loadAdditional` 的
/// `if (tag.contains("BlockedDirections", Tag.TAG_INT))`
pub fn blocked_mask(tag: &Compound) -> u8 {
    match tag.get(&WireKeys::get().blocked) {
        Some(Tag::Int(bits)) => (*bits as u8) & ALL_FACES,
        _ => 0,
    }
}

/// 存档数据里的电气颜色（黑色和没有这个键都是 `None`）。见 [`WireState::energy_color`]。
pub fn energy_color_of(tag: &Compound) -> Option<u8> {
    let color = match tag.get(&WireKeys::get().color) {
        Some(value) => dye_color(nbt::numeric_as_int(value).unwrap_or(0)),
        None => DYE_BLACK,
    };
    (color != DYE_BLACK).then_some(color)
}

/// 两个相邻方块之间的电气连接：任一边没有颜色，或者颜色相同。
/// Java: `IColoredEnergyTile.connects(first, second, side)`（`a == null || b == null || a == b`）
#[inline]
pub const fn colors_connect(own: Option<u8>, neighbour: Option<u8>) -> bool {
    match (own, neighbour) {
        (Some(own), Some(neighbour)) => own == neighbour,
        _ => true,
    }
}

/// 一根线缆在电网里的面掩码（位 n = 面序号 n）。从六面全开开始：挡住的方向关掉；有颜色的线缆，
/// 某一面的邻居已加载、又和它颜色不同时，那一面也关掉。没加载的邻居不关面（不加载区块）。
///
/// `neighbour(face)`：那一面的邻居没加载是 `None`；加载了是 `Some(颜色)`，颜色是邻居朝着这根线的
/// 那一面的电气颜色（邻居不是有颜色的方块实体时是 `None`）。只有自己有颜色时才会被调用。
/// Java: `IndependentSiEnergy.conductorFaces(tile)`
pub fn conductor_faces(
    blocked: u8,
    own: Option<u8>,
    mut neighbour: impl FnMut(u8) -> Option<Option<u8>>,
) -> u8 {
    let mut faces = ALL_FACES & !blocked;
    if own.is_some() {
        for face in 0..6u8 {
            if let Some(color) = neighbour(face)
                && !colors_connect(own, color)
            {
                faces &= !(1 << face);
            }
        }
    }
    faces
}

/// 新放下的线缆的存档数据：容量 0 的能量方块（归电网管）+ 线缆自己的三个键。
/// Java: `AbstractWireBlockEntity(pos, state, type, …)` 的 `super(pos, state, type, 0, 0, 0, cableTier)`
///       + `mio_icif_wire.saveAdditional`
pub fn initial_data(tier: CableTier) -> Compound {
    let mut tag = Compound::new();
    // 容量 0、没有托管，不会失败。
    let _ = EnergyBlock::new(0, 0, 0, tier, true).save(&mut tag);
    WireState::new().write(&mut NbtWrite::new(&mut tag));
    tag
}

/// 发给客户端的数据：能量方块的那几个键（从存档数据原样取）加上线缆的三个键。
/// Java: `mio_icif_wire.getUpdateTag` = `AbstractEnergyBlockEntity.getUpdateTag` + 三个键
pub fn update_tag(tier: CableTier, saved: &Compound) -> Compound {
    let mut energy = EnergyBlock::new(0, 0, 0, tier, true);
    let _ = energy.load(saved);
    let mut tag = Compound::new();
    let _ = energy.write_update_tag(&mut tag);
    WireState::from_saved(saved).write_update_tag(&mut tag);
    tag
}

#[cfg(test)]
mod tests;
