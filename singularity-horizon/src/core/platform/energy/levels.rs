//! 维度的统一写法。Horizon 的 hook 用三种方式说“哪个维度”，这里把它们对到同一个键 [`LevelId`] 上：
//!
//! | hook | 给的东西 | 入口 |
//! |---|---|---|
//! | `block_changed`、`neighbor_notify` | `LevelDimension`（枚举，自定义维度带 `LevelKey`） | [`Levels::of_dimension`] |
//! | `chunk_load`、`chunk_unload`、`level_unload` | `&str`（`minecraft:the_nether`） | [`Levels::of_name`] |
//! | `level_tick_pre` / `post`、`chunk_ticket_level_updated`、方块实体 tick | `LevelRef`（句柄） | [`Levels::of_ref`] |
//!
//! Java 版没有这个问题：三处拿到的都是同一个 `ServerLevel` 对象，直接当键用。
//!
//! [`LevelId`] 是表里的下标（2 字节），引擎的表和拓扑队列的键都带着它，所以它要便宜：哈希一个整数，
//! 不是一个字符串。三个原版维度的下标是固定的（0、1、2），认它们不比较字符串、不问 host。
//! 表只增不减，游戏进程里同一个维度始终是同一个下标；句柄（带着这次开世界的 epoch）每次见到都换新。

use mod_api::{DimensionKey, LevelDimension, LevelKey, LevelRef};

/// 一个维度在 [`Levels`] 里的下标。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LevelId(u16);

impl LevelId {
    pub const OVERWORLD: Self = Self(0);
    pub const NETHER: Self = Self(1);
    pub const END: Self = Self(2);
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    key: LevelKey,
    /// 游戏给这个维度的编号（进程里不变）。原版三个一开始就有，别的第一次从句柄见到时记下。
    dimension: Option<DimensionKey>,
    /// 最近一次见到的句柄。服务器停止时清掉。
    handle: Option<LevelRef>,
    /// 建筑高度：（最低的 y，高度）。跟着句柄一起清。
    height: Option<(i32, i32)>,
    /// 这个维度最近一次 tick 结束（END）时引擎的帧号。
    ended: i64,
    /// 最近一次 END 之后还没有把没对账的进出写回过。
    unflushed: bool,
}

impl Entry {
    const fn new(key: LevelKey, dimension: Option<DimensionKey>) -> Self {
        Self {
            key,
            dimension,
            handle: None,
            height: None,
            ended: i64::MIN,
            unflushed: false,
        }
    }
}

/// 见过的维度。
#[derive(Clone, Debug)]
pub struct Levels {
    entries: Vec<Entry>,
}

impl Default for Levels {
    fn default() -> Self {
        Self::new()
    }
}

impl Levels {
    /// 一张只有三个原版维度的表。
    pub fn new() -> Self {
        Self {
            entries: vec![
                Entry::new(LevelKey::OVERWORLD, Some(DimensionKey::OVERWORLD)),
                Entry::new(LevelKey::NETHER, Some(DimensionKey::NETHER)),
                Entry::new(LevelKey::END, Some(DimensionKey::END)),
            ],
        }
    }

    fn of_key(&mut self, key: LevelKey) -> Option<LevelId> {
        if let Some(index) = self.entries.iter().position(|entry| entry.key == key) {
            return Some(LevelId(index as u16));
        }
        let index = u16::try_from(self.entries.len()).ok()?;
        self.entries.push(Entry::new(key, None));
        Some(LevelId(index))
    }

    /// `block_changed`、`neighbor_notify` 的写法。原版三个维度不查表。
    pub fn of_dimension(&mut self, dimension: LevelDimension) -> Option<LevelId> {
        match dimension {
            LevelDimension::Overworld => Some(LevelId::OVERWORLD),
            LevelDimension::Nether => Some(LevelId::NETHER),
            LevelDimension::End => Some(LevelId::END),
            LevelDimension::Custom(key) => self.of_key(key),
        }
    }

    /// 区块事件和维度事件的写法（`minecraft:the_nether`）。见过的名字不分配；没见过的自定义维度
    /// 第一次要解析一遍。名字不合法给 `None`。
    pub fn of_name(&mut self, name: &str) -> Option<LevelId> {
        if let Some(index) = self.entries.iter().position(|entry| entry.key.id() == name) {
            return Some(LevelId(index as u16));
        }
        self.of_key(LevelKey::parse(name).ok()?)
    }

    /// tick 事件的写法（句柄），顺手把句柄记成这个维度现在的句柄。`name` 只在第一次见到一个自定义
    /// 维度时调用一次（问 host 它叫什么，要分配一个字符串）。
    pub fn of_ref(
        &mut self,
        level: LevelRef,
        name: impl FnOnce() -> Option<String>,
    ) -> Option<LevelId> {
        let id = match self.find(level) {
            Some(id) => id,
            None => {
                let id = self.of_name(&name()?)?;
                self.entries[id.0 as usize].dimension = Some(level.dimension());
                id
            }
        };
        self.set_handle(id, level);
        Some(id)
    }

    /// 句柄对应的下标；这个维度还没从句柄见过时是 `None`。不问 host，不改表。
    pub fn find(&self, level: LevelRef) -> Option<LevelId> {
        let dimension = Some(level.dimension());
        let index = self
            .entries
            .iter()
            .position(|entry| entry.dimension == dimension)?;
        Some(LevelId(index as u16))
    }

    /// 这个维度的名字。
    pub fn key(&self, id: LevelId) -> LevelKey {
        self.entries[id.0 as usize].key
    }

    /// 这个维度现在的句柄。
    pub fn handle(&self, id: LevelId) -> Option<LevelRef> {
        self.entries[id.0 as usize].handle
    }

    /// 记下这个维度现在的句柄。换了一次开世界（epoch 不同）时高度跟着作废。
    pub fn set_handle(&mut self, id: LevelId, level: LevelRef) {
        let entry = &mut self.entries[id.0 as usize];
        if entry.handle != Some(level) {
            entry.handle = Some(level);
            entry.height = None;
        }
    }

    /// 建筑高度（最低的 y，高度）；没记过时用 `read` 问一次。
    pub fn height(
        &mut self,
        id: LevelId,
        read: impl FnOnce() -> Option<(i32, i32)>,
    ) -> Option<(i32, i32)> {
        let entry = &mut self.entries[id.0 as usize];
        if entry.height.is_none() {
            entry.height = read();
        }
        entry.height
    }

    /// 这个维度在帧 `frame` 做了一次 END 结算。
    pub fn mark_ended(&mut self, id: LevelId, frame: i64) {
        let entry = &mut self.entries[id.0 as usize];
        entry.ended = frame;
        entry.unflushed = true;
    }

    /// 帧 `frame` 结束时，哪些维度“上次 END 之后没写回过、这一帧又没有 tick”：它们的方块实体停了，
    /// 最后一次结算的进出要由胶水写回。每个维度只报一次，直到它再 tick。
    pub fn stalled(&mut self, frame: i64, mut each: impl FnMut(LevelId)) {
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if entry.unflushed && entry.ended != frame {
                entry.unflushed = false;
                each(LevelId(index as u16));
            }
        }
    }

    /// 所有见过的维度。
    pub fn ids(&self) -> impl Iterator<Item = LevelId> + use<> {
        (0..self.entries.len() as u16).map(LevelId)
    }

    /// 这个维度关了：句柄作废。
    pub fn close(&mut self, id: LevelId) {
        let entry = &mut self.entries[id.0 as usize];
        entry.handle = None;
        entry.height = None;
        entry.unflushed = false;
    }

    /// 服务器停了：所有句柄作废（下一次开世界是另一个 epoch）。名字和下标留着。
    pub fn close_all(&mut self) {
        for id in self.ids() {
            self.close(id);
        }
    }
}
