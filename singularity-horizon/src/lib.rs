//! The native mod: the launcher compiles this crate against the pinned game and calls `hooks()`.
//! Each method of `Hooks` is one moment in the game; implement the ones the mod needs
//! (docs/modding/src/start/writing-hooks.md). Need a moment no hook covers? See
//! docs/modding/src/concepts/native-route.md.
//!
//! 这个文件只放 `Hooks` 的实现：每个方法一行，转给对应模块的入口。电网引擎的入口在
//! `core/platform/energy/hooks.rs`（一个服务器 tick 里的调用顺序写在同目录的 `glue.rs` 开头）。
use mod_api::{
    self, AddServerReloadListenersEvent, BlockChangedEvent, BlocksEvent, ChunkLoadEvent,
    ChunkTicketLevelUpdatedEvent, ChunkUnloadEvent, ComponentTypesEvent, Flow, Hooks, HostSide,
    LevelHost, LevelTickPostEvent, LevelTickPreEvent, LevelUnloadEvent, NeighborNotifyEvent,
    PlayerLoggedInEvent, Registrar, RegistrationContext, RightClickBlockEvent,
    ServerAboutToStartEvent, ServerHost, ServerStoppedEvent, ServerStoppingEvent, ServerTickEvent,
    TagsUpdatedEvent, Text,
};

pub mod block;
pub mod blockentity;
pub mod core;
pub mod energy;
pub mod ids;
pub mod processing;
pub mod recipe;
pub mod registry;
#[cfg(test)]
mod source_layout;

use crate::core::platform::energy::hooks as grid;
use crate::core::platform::energy::independent::parts as independent;

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    /// 用代码声明的方块（有自己状态属性和行为的方块；简单方块在 `data/mio_icif/horizon/block/`）。
    // Java: common/registry/mio_icif_blocks.java
    fn blocks(&self, _: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        registry::blocks(event);
    }

    /// 方块实体类型、Part、能量 capability，以及电网的方块登记表。
    // Java: common/registry/mio_icif_block_entities.java、CoreCapabilityRegistration、BuiltinEnergyProfiles
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        registry::register(r);
    }

    /// 注册模组自己的数据组件类型。
    // Java: core/platform/neoforge/CoreDataComponents.java
    //       `DATA_COMPONENTS.registerComponentType("battery_energy", …)`
    fn component_types(&self, _: &RegistrationContext, event: &mut ComponentTypesEvent<'_>) {
        event.types.push(ids::components::BATTERY_ENERGY.to_owned());
    }

    /// A player joined the server (NeoForge's `PlayerLoggedInEvent`): greet them.
    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        let line = format!("Singularity Iteration says hello, {}!", event.name);
        if let Some(player) = host.player(event.player) {
            let _ = player.tell(host, Text::literal(line));
        }
    }

    /// 服务器要启动了：冻结电网的方块登记表，建这个服务器的引擎。
    // Java: IndependentSiEnergy.install 的 `ServerAboutToStartEvent` 监听
    fn server_about_to_start(&self, _: &mut dyn ServerHost, _: &mut ServerAboutToStartEvent) {
        grid::server_about_to_start();
        recipe::clear();
    }

    /// 服务器数据加载时读 `si_materials/`（材料表）。
    // Java: SiMaterials.Events.onReloadListeners（AddReloadListenerEvent）
    fn add_server_reload_listeners(
        &self,
        _: &dyn mod_api::Host,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        processing::si_materials::register_listener(event.listeners);
    }

    /// 服务器数据加载完、标签就绪：重建材料表和打粉配方表。
    // Java: SiMaterials 的 TagsUpdatedEvent 监听、RecipeLookupCache
    fn tags_updated(&self, host: HostSide, event: &mut TagsUpdatedEvent) {
        recipe::tags_updated(host, event);
    }

    /// 潜行空手右键变压器：轮换它的模式。别的点击不拦。
    // Java: IndependentSiEnergy.interact(PlayerInteractEvent.RightClickBlock)，EventPriority.HIGHEST
    #[listener(priority = 100)]
    fn right_click_block(&self, host: HostSide, event: &mut RightClickBlockEvent<'_>) -> Flow {
        independent::right_click_block(host, event)
    }

    /// 一次方块状态写入。
    // Java: core/mixin 的 `setBlockState` 注入 → PlatformTopology.physicalBlockChanged
    fn block_changed(&self, level: &dyn LevelHost, event: &mut BlockChangedEvent) {
        grid::block_changed(level, event);
    }

    /// 邻居更新：只旁听，不取消。
    // Java: PlatformTopology.onNeighbours(BlockEvent.NeighborNotifyEvent)
    fn neighbor_notify(&self, level: &dyn LevelHost, event: &mut NeighborNotifyEvent) -> Flow {
        grid::neighbor_notify(level, event);
        Flow::Continue
    }

    // Java: PlatformTopology.onChunkLoad(ChunkEvent.Load)
    fn chunk_load(&self, host: &mut dyn ServerHost, event: &mut ChunkLoadEvent<'_>) {
        grid::chunk_load(host, event);
    }

    // Java: PlatformTopology.onChunkUnload(ChunkEvent.Unload)
    fn chunk_unload(&self, host: &mut dyn ServerHost, event: &mut ChunkUnloadEvent<'_>) {
        grid::chunk_unload(host, event);
    }

    // Java: PlatformTopology.onTicketLevel(ChunkTicketLevelUpdatedEvent)
    fn chunk_ticket_level_updated(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ChunkTicketLevelUpdatedEvent,
    ) {
        grid::chunk_ticket_level_updated(host, event);
    }

    // Java: PlatformTopology.onLevelUnload(LevelEvent.Unload)
    fn level_unload(&self, host: &mut dyn ServerHost, event: &mut LevelUnloadEvent<'_>) {
        grid::level_unload(host, event);
    }

    /// 维度 tick 开始（方块实体 tick 之前）：补结算上一个 tick 被暂停的端点。
    // Java: IndependentSiEnergy.beforeLevel(LevelTickEvent.Pre)
    fn level_tick_pre(&self, host: HostSide, event: &mut LevelTickPreEvent) {
        grid::level_tick_pre(host, event);
    }

    /// 维度 tick 结束（方块实体 tick 之后）：电网结算。负的优先级让它排在别的模组的监听之后
    /// （数值和 `core/platform/energy/consts.rs` 的 `SETTLE_LISTENER_PRIORITY` 相同，有测试盯着）。
    // Java: IndependentSiEnergy.afterLevel `@SubscribeEvent(priority = EventPriority.LOW)`
    #[listener(priority = -100)]
    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        grid::level_tick_post(host, event);
    }

    // Java: PlatformTopology.onTick + IndependentSiEnergy.tick（ServerTickEvent.Post）
    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        grid::server_tick(host, event);
    }

    /// 服务器开始停止（世界还没保存）：把电网还没对账的进出写回方块实体。Java 版不需要这一步
    /// （方块实体自己有 `saveAdditional`），见 PORTING.md 缺口 13。
    fn server_stopping(&self, host: &mut dyn ServerHost, _: &mut ServerStoppingEvent) {
        grid::server_stopping(host);
    }

    // Java: IndependentSiEnergy.stopped + PlatformTopology.onStopped（ServerStoppedEvent）
    fn server_stopped(&self, host: &mut dyn ServerHost, _: &mut ServerStoppedEvent) {
        grid::server_stopped(host);
        recipe::clear();
    }
}
