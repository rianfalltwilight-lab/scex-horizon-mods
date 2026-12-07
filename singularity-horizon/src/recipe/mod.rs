//! Java: common/recipe（配方）。按机器做：现在只有打粉机的 `mio_icif:powder`。
//!
//! 本模组的 21 种配方类型在 `src/registry/recipe_types.rs` 登记成“原样保留 JSON、由模组自己读”的
//! 类型；游戏不匹配它们。每种机器的配方在服务器数据加载完（`tags_updated`，原因是
//! `ServerDataLoad`）时用 `Host::recipes_of_type` 读一次，配料和产物交给游戏自己的解析
//! （`Host::recipe_ingredient` / `recipe_result`，标签、组件、别的模组的配料种类都由它管），
//! 再按物品建索引；tick 里只查内存里的表，不碰 JSON、不跨 host。
//! 写法照 horizon `docs/modding/src/how-to/items/reload-stable-recipes.md`。

pub mod consts;
pub mod powder;

use mod_api::{HostSide, TagsUpdateCause, TagsUpdatedEvent};

use crate::processing::si_materials;

/// 标签就绪：服务器数据加载完（首次开世界和 `/reload` 都是）时重建材料表和打粉配方表。
/// 客户端收到标签（`ClientPacketReceived`）不管：机器只在服务端干活。
/// Java: `SiMaterials` 的 `TagsUpdatedEvent` 监听（清缓存）+ `RecipeLookupCache`（配方变了重新找）
pub fn tags_updated(host: HostSide, event: &TagsUpdatedEvent) {
    if let (HostSide::Server(host), TagsUpdateCause::ServerDataLoad { .. }) = (host, &event.cause) {
        si_materials::resolve(&*host);
        powder::publish(&*host);
    }
}

/// 服务器启动前、关服后：清掉上一个世界的表。
pub fn clear() {
    si_materials::clear();
    powder::clear();
}
