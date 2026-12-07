//! 独立变压器和特殊导线接到 Horizon 上的那一层：两种方块实体的 Part，和潜行空手右键换模式。
//! Java: core/mixin/energy/IndependentChunkMixin.java（`newBlockEntity` 的包装和取消 ticker）、
//!       IndependentTransformerFactory.java / IndependentCableFactory.java、
//!       IndependentSiEnergy.java `interact`
//!
//! **这个文件只过了编译**：`testing::FakeHost` 跑不了它调用的读数，而且这些方块（6 个变压器、4 种
//! 特殊导线）还没有声明（阶段 3.1 做方块时连同 `BlockPart` 一起注册），所以 [`register`] 现在没有
//! 调用方。逻辑都在 `tiles.rs`（有测试）；这里每个方法只是“读世界、调胶水、把结果写回方块实体”。
//!
//! Java 的 mixin 把这些方块的方块实体换成独立实现并去掉 ticker。Horizon 上：
//! - 不用换：方块实体类型是本模组声明的，初始数据由 `block_entity` 给。工厂不看方块状态
//!   （Java 的 `create` 只按方块查表），所以不需要 `stateful_block_entity`。
//! - 要 tick：没有存档钩子（PORTING.md 缺口 13），状态靠 tick 写进存档数据；没变的 tick 回答
//!   `Unchanged`，区块不变脏。

use mod_api::{
    BlockEntityEvent, BlockEntityPart, BlockEntityPartError, BlockEntityTickEvent,
    BlockEntityTickReply, BlockEntityTicksEvent, BlockEntityTypeKey, BlockEntityUpdateTagEvent,
    BlockPart, Compound, Flow, Hand, Host, HostBlockStates, HostSide, InteractionResult, LevelSide,
    LogicalSide, Registrar, RightClickBlockEvent, ServerHost, Tag, Text,
};

use super::consts::{
    INITIAL_MODE, MODE_NAME_PREFIX, MODE_SWITCHED_MESSAGE, NBT_MODE, STATE_FACING,
};
use super::transformer::mode_name;
use super::{CableKind, IndependentSpecialCable, IndependentTransformer, TransformerInput};
use crate::core::platform::energy::hooks;

/// 朝向属性的值 → 面序号（`Direction.ordinal()`：下、上、北、南、西、东）。
pub fn face_of(name: &str) -> Option<u8> {
    Some(match name {
        "down" => 0,
        "up" => 1,
        "north" => 2,
        "south" => 3,
        "west" => 4,
        "east" => 5,
        _ => return None,
    })
}

/// 一种独立变压器的方块实体。Java: `IndependentTransformerBlockEntity` + `IndependentTransformerFactory`
pub struct TransformerPart {
    /// 低压侧的包大小（EU）。
    pub low_packet: i64,
}

impl TransformerPart {
    fn fresh(&self) -> Option<IndependentTransformer> {
        IndependentTransformer::new(self.low_packet, INITIAL_MODE).ok()
    }
}

/// 方块本身的行为（外形、红石、右键开界面）在阶段 3.1 的方块类里；这里只有方块实体。
#[mod_api::horizon_part]
impl BlockPart for TransformerPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for TransformerPart {
    /// 新放下的变压器：空缓冲、降压。Java: `IndependentTransformerFactory.create`（模式 1）
    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        self.fresh()?.write(&mut tag);
        Some(tag)
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        // 朝向从方块状态借出来，不分配。Java: `saved.state().getValue(getProperty("facing"))`
        let facing = level.block_state(&*host, event.pos).and_then(|state| {
            let states = host.block_states();
            let name = state.property(&states, STATE_FACING).ok().flatten();
            name.and_then(face_of)
        });
        let signal = level.has_neighbor_signal(&*host, event.pos);
        let input = TransformerInput {
            low_packet: self.low_packet,
            facing,
            signal,
        };
        let done = hooks::transformer_tick(&*host, level, event.pos, input, &event.entity.nbt);
        let wrote = done.is_some_and(|done| {
            if let Some(active) = done.active {
                hooks::queue_active(level, event.pos, active, true);
            }
            // 先比较过，真的不同才碰方块实体（写会让 Horizon 复制整份数据）。
            done.write && done.state.write(&mut event.entity.nbt)
        });
        if !wrote {
            *event.reply = BlockEntityTickReply::Unchanged;
        }
    }

    /// 客户端只拿到模式和升压标志。Java: `getUpdateTag`
    fn block_entity_update_tag(
        &self,
        event: &mut BlockEntityUpdateTagEvent<'_>,
    ) -> Option<Compound> {
        let mut state = self.fresh()?;
        state.load(&event.entity.nbt);
        Some(state.update_tag())
    }
}

/// 一种特殊导线的方块实体。Java: `IndependentSpecialCableBlockEntity` + `IndependentCableFactory`
pub struct SpecialCablePart {
    pub kind: CableKind,
}

#[mod_api::horizon_part]
impl BlockPart for SpecialCablePart {}

#[mod_api::horizon_part]
impl BlockEntityPart for SpecialCablePart {
    /// 新放下的特殊导线。Java: `IndependentCableFactory.create`
    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        IndependentSpecialCable::new(self.kind).write(&mut tag, 0);
        Some(tag)
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let now = level.game_time(&*host).unwrap_or(0);
        let saved = &event.entity.nbt;
        let done = hooks::cable_tick(&*host, level, event.pos, self.kind, now, saved);
        let wrote = done.is_some_and(|done| {
            if let Some(active) = done.active {
                hooks::queue_active(level, event.pos, active, done.notify_neighbors);
            }
            let poll_age = done.poll_age;
            done.state
                .is_some_and(|mut state| state.write(&mut event.entity.nbt, poll_age))
        });
        if !wrote {
            *event.reply = BlockEntityTickReply::Unchanged;
        }
    }

    /// 客户端拿到开关状态；保护线另外拿到继电器的设置和状态。Java: `getUpdateTag`
    fn block_entity_update_tag(
        &self,
        event: &mut BlockEntityUpdateTagEvent<'_>,
    ) -> Option<Compound> {
        let mut state = IndependentSpecialCable::new(self.kind);
        state.load(&event.entity.nbt, None);
        Some(state.update_tag())
    }
}

/// 把 Part 挂到已经声明的方块实体类型上。方块实体类型和它的方块在阶段 3.1 声明
/// （`r.block_entity_type("transformer_lv_mv").blocks(&["wiring/transformer_lv_mv"]).build()`），
/// 同时要用 `hooks::register_node` 把方块登记成 `NodeProfile::transformer` / `special_cable`。
pub fn register_transformer(
    registrar: &mut dyn Registrar,
    kind: &BlockEntityTypeKey,
    low_packet: i64,
) -> Result<(), BlockEntityPartError> {
    registrar.block_entity_part(kind, TransformerPart { low_packet })
}

/// 同上，特殊导线。
pub fn register_cable(
    registrar: &mut dyn Registrar,
    kind: &BlockEntityTypeKey,
    cable: CableKind,
) -> Result<(), BlockEntityPartError> {
    registrar.block_entity_part(kind, SpecialCablePart { kind: cable })
}

/// 潜行、空着主手右键变压器：换到下一个模式（服务端决定），取消这次点击。普通右键不拦，方块自己
/// 的 `use_without_item` 去开界面。Java: `IndependentSiEnergy.interact`
/// （`@SubscribeEvent(priority = EventPriority.HIGHEST)`；`level.mayInteract` 那一项检查没搬）
pub fn right_click_block(host: HostSide<'_>, event: &mut RightClickBlockEvent<'_>) -> Flow {
    let HostSide::Server(host) = host else {
        return Flow::Continue;
    };
    let click = event.click;
    if click.side != LogicalSide::Server || click.hand != Hand::Main || click.stack.is_some() {
        return Flow::Continue;
    }
    let Some(player) = host.player(click.player) else {
        return Flow::Continue;
    };
    let allowed =
        player.is_spectator(&*host) == Some(false) && player.may_build(&*host) == Some(true);
    let sneaking = u32::try_from(click.player_entity_id)
        .ok()
        .and_then(|id| host.entity(id))
        .and_then(|entity| entity.is_shift_key_down(&*host));
    if !allowed || sneaking != Some(true) {
        return Flow::Continue;
    }
    let Some((level, next)) = hooks::cycle_transformer(&*host, click.dimension, click.pos) else {
        return Flow::Continue;
    };
    // 胶水的锁已经放开了：写方块实体会通知邻居，邻居更新要那把锁。
    // Java: `setSavedMode` 的 `setChanged()` + `sendBlockUpdated`
    if let Some(entity) = host.block_entity(level, click.pos) {
        let mut patch = Compound::new();
        patch.insert(NBT_MODE.into(), Tag::Int(next));
        let _ = entity.merge_data(host, patch);
    }
    let (name, _) = mode_name(next);
    let label = Text::translate(format!("{MODE_NAME_PREFIX}{name}"), Vec::new());
    let _ = player.action_bar(host, Text::translate(MODE_SWITCHED_MESSAGE, vec![label]));
    *event.cancellation_result = InteractionResult::Success;
    Flow::Cancel
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: `Direction.ordinal()`：DOWN 0、UP 1、NORTH 2、SOUTH 3、WEST 4、EAST 5；
    //   方块状态里朝向属性的值是它们的小写名字（`Direction.getSerializedName()`）。
    #[test]
    fn facing_names_map_to_direction_ordinals() {
        let names = ["down", "up", "north", "south", "west", "east"];
        for (ordinal, name) in names.into_iter().enumerate() {
            assert_eq!(face_of(name), Some(ordinal as u8));
        }
        assert_eq!(face_of("sideways"), None);
    }
}
