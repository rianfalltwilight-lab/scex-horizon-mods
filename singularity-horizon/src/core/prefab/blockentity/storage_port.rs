//! 储能方块对外的能量端口：[`EnergyPortAccess`] 的正式实现（第一个），和 capability 的注册。
//! Java: core/prefab/blockentity/AbstractEnergyBlockEntity.java `LedgerEuPort`（`live()`、`accepts()`、
//!       `emits()`）、`scexFeCapability`、core/platform/neoforge/CoreCapabilityRegistration.java
//!
//! # 状态放在哪
//!
//! - **余额**（`energy`、`scex_energy_fraction`）：方块实体的存档数据，是唯一的真相。端口每次调用
//!   从存档数据读、改完用 `merge_data` 写回；`merge_data` 在事务里，中止时会恢复。方块实体自己的
//!   tick 开头再从存档数据读（“端点要守的规矩”第 1 步），所以端口改的余额下一个 tick 就进了电网的账。
//! - **每 tick 的额度计数**（`FeLedger`：这个 tick 收了多少、送了多少）：Java 里是方块实体对象的
//!   字段，不进存档。这里放在一张全局表里（按维度和位置），**不在事务里**：一次被中止的模拟传输
//!   （别的模组先试着插入、再撤销）也会用掉这个 tick 的额度。只影响“同一个 tick 里最多收 / 送多少”，
//!   不会凭空多出或丢掉能量。更好的做法是 `BlockEntityPartState`（游戏管、在事务里），但它要求
//!   `host.dimension()` 是方块实体所在的维度，capability 调用里是不是这样没有文档，见 PORTING.md。
//!   账本里唯一进存档的是 `scex_fe_uncertain_output`：第一次用到时从存档读，不为 0 时写回。
//! - **朝向**：方块状态的 `facing`。
//!
//! 这个文件里调 Horizon 的部分（[`StoragePortAccess`]）只过了编译：`testing::FakeHost` 不支持
//! `BlockEntityRef::data` / `merge_data` 和 `should_tick_blocks_at`。纯函数部分有测试。

use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use mod_api::{
    BlockEntityTypeKey, BlockSide, Compound, Host, HostBlockStates, LevelRef, Registrar,
    ServerHost, Tag, Transaction,
};

use crate::core::platform::energy::hooks;
use crate::core::platform::energy::independent::parts::face_of;
use crate::core::platform::nbt;
use crate::core::runtime::energy::FeLedger;
use crate::core::runtime::energy::consts::NBT_FE_UNCERTAIN_OUTPUT;
use crate::core::runtime::energy::energy_port::{
    EnergyPortAccess, EnergyPortState, register_energy_ports,
};
use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::engine::hash::FastMap;

use super::energy_block::EnergyKeys;
use super::energy_storage::{EnergyStorageBlock, StorageSpec};

/// 方块状态里朝向属性的名字。Java: `BlockStateProperties.FACING` / `HORIZONTAL_FACING`（都叫 `facing`）
pub const STATE_FACING: &str = "facing";

/// 每个（维度，位置）一个账本。
type Ledgers = FastMap<(LevelRef, [i32; 3]), FeLedger>;

static LEDGERS: LazyLock<Mutex<Ledgers>> = LazyLock::new(Mutex::default);

fn ledgers() -> MutexGuard<'static, Ledgers> {
    // 账本是普通数据；上一次持锁的代码 panic 了也照常用。
    LEDGERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 这个位置的账本（一份拷贝）。第一次用到时新建，并从存档读 `scex_fe_uncertain_output`。
pub fn ledger(level: LevelRef, pos: [i32; 3], saved: &Compound) -> FeLedger {
    ledgers()
        .entry((level, pos))
        .or_insert_with(|| {
            let mut ledger = FeLedger::new();
            ledger.load(saved);
            ledger
        })
        .clone()
}

/// 把改过的账本放回去。
pub fn put_ledger(level: LevelRef, pos: [i32; 3], ledger: FeLedger) {
    ledgers().insert((level, pos), ledger);
}

/// 方块实体不在了（被拆、区块卸载）：丢掉它的账本。
pub fn forget_ledger(level: LevelRef, pos: [i32; 3]) {
    ledgers().remove(&(level, pos));
}

/// 电网在方块实体 tick 里记进来的 `amount` EU 占用同一个输入额度。
/// Java: `FeLedger.countNativeInput(amount)`（引擎提交时调用；这里在对账时调用）
pub fn count_native_input(
    level: LevelRef,
    pos: [i32; 3],
    saved: &Compound,
    block: &mut EnergyStorageBlock,
    amount: EnergyAmount,
) {
    if amount.is_zero() {
        return;
    }
    let mut ledgers = ledgers();
    let ledger = ledgers.entry((level, pos)).or_insert_with(|| {
        let mut ledger = FeLedger::new();
        ledger.load(saved);
        ledger
    });
    ledger
        .at(&mut block.energy.storage, hooks::server_ticks(), true)
        .count_native_input(amount);
}

/// 方块状态的朝向（面序号）；没有朝向属性是 `None`。
pub fn facing_at(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<u8> {
    let state = level.block_state(host, pos)?;
    let states = host.block_states();
    let name = state.property(&states, STATE_FACING).ok().flatten();
    name.and_then(face_of)
}

/// 端口一次调用要从世界读的东西。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortView {
    /// 方块状态的朝向（面序号）。
    pub facing: Option<u8>,
    /// 被访问的面；`None` 是不分面的访问。
    pub side: Option<u8>,
    /// 有没有红石信号（只在红石模式 5–7 有用）。
    pub signal: bool,
    /// 服务器 tick 计数。
    pub now: i64,
}

/// 从存档数据和账本拼出端口一次调用看到的状态。存档数据读不成储能时为 `None`。
/// 输出开关不进存档（Java 里是上一个 tick 由红石模式定的字段），这里按现在的红石信号重算一遍。
/// Java: `LedgerEuPort` 的构造和 `accepts()` / `emits()`
pub fn port_state(
    spec: StorageSpec,
    saved: &Compound,
    view: PortView,
    ledger: FeLedger,
) -> Option<EnergyPortState> {
    let mut block = EnergyStorageBlock::from_saved(spec, saved).ok()?;
    block.update_redstone_input(view.signal);
    block.update_energy_output();
    let (facing, side, now) = (view.facing, view.side, view.now);
    let output = EnergyStorageBlock::output_face(facing);
    Some(EnergyPortState {
        faces: EnergyStorageBlock::port_faces(output, side),
        storage: block.energy.storage,
        ledger,
        now,
    })
}

/// 端口改完之后要并回存档数据的键：余额的两个键，加上账本里不确定的 FE（不为 0，或者存档里本来就
/// 有这个键时）。Java: `AbstractEnergyBlockEntity.saveAdditional` 里这三个键的写法
pub fn port_patch(state: &EnergyPortState, saved: &Compound) -> Option<Compound> {
    let keys = EnergyKeys::get();
    let mut patch = Compound::new();
    patch.insert(keys.energy.clone(), Tag::Long(state.storage.amount()));
    let fraction = state.storage.saved_fraction().ok()?;
    patch.insert(keys.energy_fraction.clone(), Tag::Long(fraction));
    let uncertain = state.ledger.uncertain_output();
    if uncertain != 0 || nbt::contains_numeric(saved, NBT_FE_UNCERTAIN_OUTPUT) {
        state.ledger.save(&mut patch);
    }
    Some(patch)
}

/// 一个储能方块的一个面上的端口。由 capability 提供者在每次查询时造出来。
#[derive(Clone, Copy, Debug)]
pub struct StoragePortAccess {
    pub spec: StorageSpec,
    pub at: BlockSide,
}

impl StoragePortAccess {
    fn pos(&self) -> [i32; 3] {
        self.at.pos
    }

    /// 方块实体还在、区块在 tick 时它的存档数据。Java: `LedgerEuPort.live()`（还要求“归电网管”和
    /// “还是同一个方块实体”：储能方块总是归电网管；Horizon 的句柄按位置现查，拿到的就是现在那个）
    fn live_data(&self, host: &dyn Host) -> Option<Compound> {
        let level = self.at.level;
        if level.should_tick_blocks_at(host, self.pos()) != Some(true) {
            return None;
        }
        host.block_entity(level, self.pos())?.data(host)
    }
}

impl EnergyPortAccess for StoragePortAccess {
    fn load(&self, host: &mut dyn ServerHost) -> Option<EnergyPortState> {
        let host: &dyn Host = &*host;
        let saved = self.live_data(host)?;
        let (level, pos) = (self.at.level, self.pos());
        let view = PortView {
            facing: facing_at(host, level, pos),
            // `Direction` 的次序和 Java 的 `ordinal()` 相同。
            side: self.at.side.map(|side| side as u8),
            signal: level.has_neighbor_signal(host, pos),
            now: hooks::server_ticks(),
        };
        let ledger = ledger(level, pos, &saved);
        port_state(self.spec, &saved, view, ledger)
    }

    fn store(&self, host: &mut dyn ServerHost, _: &Transaction, state: &EnergyPortState) -> bool {
        let (level, pos) = (self.at.level, self.pos());
        let Some(entity) = host.block_entity(level, pos) else {
            return false;
        };
        let Some(saved) = entity.data(&*host) else {
            return false;
        };
        let Some(patch) = port_patch(state, &saved) else {
            return false;
        };
        // 余额没变（比如只是额度计数变了）时 `merge_data` 返回 false，也算写成了。
        if entity.merge_data(host, patch).is_err() {
            return false;
        }
        put_ledger(level, pos, state.ledger.clone());
        true
    }
}

/// 给一种储能方块的方块实体类型注册 EU、long 能量和 FE 三个 capability。在 `Hooks::register` 里调用。
/// Java: CoreCapabilityRegistration 对 `AbstractEnergyBlockEntity` 的 `registerEntity`
pub fn register_storage_ports(
    registrar: &mut dyn Registrar,
    kind: &BlockEntityTypeKey,
    spec: StorageSpec,
) {
    register_energy_ports(registrar, kind, true, move |_, at| {
        Some(StoragePortAccess { spec, at })
    });
}

#[cfg(test)]
mod tests;
