//! 物品的材料性质，来自数据包（`data/<命名空间>/si_materials/*.json`）。现在只有一项：Bond 功指数
//! `work_index`（kWh/t），一种材料有多难磨；打粉机一次操作的能量和它成正比。
//! Java: common/processing/SiMaterials.java
//!
//! 文件格式：`{"entries": [{"item": "minecraft:glass", "work_index": 3.1},
//! {"tag": "c:ores/iron", "work_index": 12.7}]}`。物品条目比标签条目优先；标签条目之间后加载的赢
//! （数据包的文件覆盖本模组的）。
//!
//! 两步，和 Java 一样分开：
//! 1. 数据加载时（Horizon 的服务器 reload 监听器 [`Listener`]，Java 的 `SimpleJsonResourceReloadListener`）
//!    按文件 id 的顺序读出全部条目（[`parse_file`]），只记 id，不查注册表和标签。
//! 2. 标签就绪后（`tags_updated`，Java 每次查的时候 `stack.is(tag)`）把条目解析成“物品 → 功指数”
//!    的表（[`MaterialTable::resolve`]）。tick 里只查这张表（一次哈希查找）。
//!
//! 和 Java 的差别：Java 第一次查某种物品时才算它的功指数（按物品缓存，标签变了清缓存）；这里在
//! 标签就绪时把所有条目展开好。结果相同。没搬：未知键的警告、发给客户端的同步（`Sync`，界面和
//! JEI 显示能量用，跟界面一起做）。

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use mod_api::serde_json::{self, Value};
use mod_api::{
    FileToIdConverter, Host, Identifier, ItemKey, ReloadApply, ReloadResourceError,
    ServerReloadContext, ServerReloadListener, ServerReloadListeners,
};

use super::consts::{DEFAULT_WORK_INDEX, SI_MATERIALS_DIRECTORY, SI_MATERIALS_LISTENER};

/// 文件里的一条。Java: `SiMaterials.RawEntry`
#[derive(Clone, Debug, PartialEq)]
pub struct RawEntry {
    /// 真：`id` 是物品标签；假：是物品。
    pub tag: bool,
    /// 物品或标签的 id。
    pub id: Identifier,
    /// 功指数，有限的正数。
    pub work_index: f64,
}

/// 读一个文件的条目。整个文件不对（不是 JSON、没有 `entries` 数组）时给 `Err`，调用方跳过这个
/// 文件；一条不对（没有 `work_index`、不是正数、id 不合法、物品和标签都没写）只跳过这一条。
/// Java: `SiMaterials.apply` 里对一个文件的处理
pub fn parse_file(bytes: &[u8]) -> Result<Vec<RawEntry>, String> {
    let root: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let entries = root
        .get("entries")
        .and_then(Value::as_array)
        .ok_or("needs an \"entries\" array")?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let Some(work_index) = entry.get("work_index") else {
            continue;
        };
        // Java: `o.get("work_index").getAsDouble()`（数字，或者能解析成数的字符串），失败是 NaN；
        //       `!(wi > 0) || !Double.isFinite(wi)` 的条目丢掉。
        let work_index = work_index
            .as_f64()
            .or_else(|| {
                work_index
                    .as_str()
                    .and_then(|text| text.trim().parse().ok())
            })
            .unwrap_or(f64::NAN);
        if !(work_index.is_finite() && work_index > 0.0) {
            continue;
        }
        // Java: 有 `item` 就当物品（`ResourceLocation.parse`，不合法的条目跳过），否则看 `tag`。
        let (tag, text) = match (entry.get("item"), entry.get("tag")) {
            (Some(item), _) => (false, item.as_str()),
            (None, Some(tag)) => (true, tag.as_str()),
            (None, None) => continue,
        };
        if let Some(id) = text.and_then(|text| Identifier::parse(text).ok()) {
            out.push(RawEntry {
                tag,
                id,
                work_index,
            });
        }
    }
    Ok(out)
}

/// 解析好的“物品 → 功指数”。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaterialTable {
    items: HashMap<ItemKey, f64>,
}

impl MaterialTable {
    /// 把条目解析成表。`item` 把物品 id 换成物品（不认识的物品是 `None`，这条不算），
    /// `tag_items` 列出标签里的物品（标签不可用是 `None`）。
    /// Java: `install`（物品条目按物品记，后写的覆盖先写的；标签条目按顺序记）+ `resolve`
    /// （物品条目优先；否则从最后一个标签条目往前找第一个含这种物品的）
    pub fn resolve(
        entries: &[RawEntry],
        mut item: impl FnMut(&Identifier) -> Option<ItemKey>,
        mut tag_items: impl FnMut(&Identifier) -> Option<Vec<ItemKey>>,
    ) -> Self {
        let mut items = HashMap::new();
        // 标签条目按顺序覆盖：后面的赢，等于 Java 从后往前找第一个。
        for entry in entries.iter().filter(|entry| entry.tag) {
            for key in tag_items(&entry.id).unwrap_or_default() {
                items.insert(key, entry.work_index);
            }
        }
        // 物品条目最后写，盖过任何标签条目。
        for entry in entries.iter().filter(|entry| !entry.tag) {
            if let Some(key) = item(&entry.id) {
                items.insert(key, entry.work_index);
            }
        }
        Self { items }
    }

    /// 这种物品的功指数，数据包给了的话。Java: `workIndex(stack)`
    #[inline]
    pub fn work_index(&self, item: ItemKey) -> Option<f64> {
        self.items.get(&item).copied()
    }

    /// 这种物品的功指数，没有条目时是 [`DEFAULT_WORK_INDEX`]。Java: `workIndexOrDefault(stack)`
    #[inline]
    pub fn work_index_or_default(&self, item: ItemKey) -> f64 {
        self.work_index(item).unwrap_or(DEFAULT_WORK_INDEX)
    }
}

/// 最近一次数据加载读出的条目（还没解析）。
static RAW: LazyLock<RwLock<Arc<[RawEntry]>>> = LazyLock::new(|| RwLock::new(Arc::from([])));

/// 现在生效的表。
static TABLE: LazyLock<RwLock<MaterialTable>> = LazyLock::new(RwLock::default);

/// 这种物品的功指数，没有条目时是默认值。tick 里调用：一次读锁、一次哈希查找。
pub fn work_index_or_default(item: ItemKey) -> f64 {
    TABLE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .work_index_or_default(item)
}

/// 清空（服务器启动前、关服后）。读出的条目留着：它们只在下一次数据加载时被换掉。
pub fn clear() {
    *TABLE.write().unwrap_or_else(PoisonError::into_inner) = MaterialTable::default();
}

/// 标签就绪（`tags_updated`，`ServerDataLoad`）：按最近读出的条目重建表。
/// Java: `TagsUpdatedEvent` 清 `CACHE`（之后每次查重新 `resolve`）
///
/// **只过了编译**：`testing::FakeHost` 的标签服务只有空实现。
pub fn resolve(host: &dyn Host) {
    let entries = RAW.read().unwrap_or_else(PoisonError::into_inner).clone();
    let tags = host.tags();
    let table = MaterialTable::resolve(
        &entries,
        |id| host.item_key(id),
        |id| tags.key(id).and_then(|key| tags.items(key)),
    );
    *TABLE.write().unwrap_or_else(PoisonError::into_inner) = table;
}

/// 服务器数据加载时读 `si_materials/` 的监听器。Java: `SiMaterials`（`SimpleJsonResourceReloadListener`）
pub struct Listener;

impl ServerReloadListener for Listener {
    /// 按文件 id 的顺序（`ServerReloadContext::list` 是确定的资源 id 顺序；Java 按 `ResourceLocation`
    /// 字符串排序）读出全部条目。不对的文件打到标准错误后跳过，不让整个数据加载失败（Java 记一条
    /// 警告后跳过）。
    fn prepare(
        &self,
        context: &ServerReloadContext,
    ) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let mut entries = Vec::new();
        for id in context.list() {
            let parsed = context
                .read(id)
                .ok_or_else(|| "unreadable".to_owned())
                .and_then(parse_file);
            match parsed {
                Ok(mut more) => entries.append(&mut more),
                Err(error) => eprintln!("[mio_icif] [Materials] {id}: {error}；跳过"),
            }
        }
        let entries: Arc<[RawEntry]> = entries.into();
        Ok(<dyn ReloadApply>::new(move || {
            *RAW.write().unwrap_or_else(PoisonError::into_inner) = entries;
        }))
    }
}

/// 在 `add_server_reload_listeners` 里登记 [`Listener`]。
/// Java: `SiMaterials.Events.onReloadListeners`（`AddReloadListenerEvent.addListener`）
pub fn register_listener(listeners: &mut dyn ServerReloadListeners) {
    let (Ok(id), Ok(converter)) = (
        Identifier::parse(SI_MATERIALS_LISTENER),
        FileToIdConverter::json(SI_MATERIALS_DIRECTORY),
    ) else {
        return;
    };
    if let Err(error) = listeners.add_listener(id, converter, Arc::new(Listener)) {
        eprintln!("[mio_icif] 注册失败：{SI_MATERIALS_LISTENER}：{error:?}");
    }
}

#[cfg(test)]
mod tests;
