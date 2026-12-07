//! 储能对外的端口：回答 EU capability 和 Horizon 的 FE capability（`mod_api::ENERGY`）。
//! Java: core/prefab/component/EnergyComponent.java（`EuPort`、`fePort`）、
//!       core/prefab/blockentity/AbstractEnergyBlockEntity.java（`LedgerEuPort`、`scexFeCapability`）、
//!       core/runtime/energy/FeLedger.java（`port`）、
//!       core/platform/neoforge/CoreCapabilityRegistration.java
//!
//! 所有端口共用同一个余额和同一个账本（每 tick 的输入、输出额度），所以从哪个面、用 EU 还是 FE
//! 进出，加起来都不超过储能的速率。
//!
//! Horizon 的 capability 处理器不持有游戏状态：每次调用拿到 `host`，状态放在方块实体那边，写操作
//! 在事务里做（`docs/modding/src/concepts/capabilities.md`）。所以端口每次调用都是
//! “读出状态 → 用纯函数算 → 写回”。状态放在哪、怎么读写，由 [`EnergyPortAccess`] 的实现决定：
//! 那是方块实体基类（`core/prefab`）的事，这里不规定。实现必须把状态放在事务日志管得到的地方
//! （方块实体的存档数据或附件），否则事务回滚时余额回不去。
//!
//! Java 的端口在每次调用前检查“方块实体还在、区块在 tick”（`active()` / `live()`）。这里
//! [`EnergyPortAccess::load`] 返回 `None` 就是不在：所有读数为 0，进出都是 0。

use mod_api::{
    BlockEntityTypeKey, BlockSide, ENERGY, EnergyHandler, Registrar, ServerHost, Transaction,
};

use crate::core::api::energy::storage::CableTier;
use crate::core::api::energy::storage::eu_api::{EuEnergyHandler, LONG_BLOCK, SIDED};

use super::custom_eu_energy_storage::CustomEuEnergyStorage;
use super::fe_ledger::{self, FeLedger};

/// 一个面的朝向策略。
/// Java: `EnergyPortPolicy.accepts(side)` / `emits(side)`；基类里是 `LedgerEuPort.accepts()` /
/// `emits()` 和 `FeMachineBridge.input(side)` / `output(side)` 去掉“还在不在”的部分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortFaces {
    /// 这个面收电。
    pub accepts: bool,
    /// 这个面送电。
    pub emits: bool,
}

/// 端口一次调用看到的全部状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnergyPortState {
    /// 储能：余额、容量、速率、等级、输出开关。
    pub storage: CustomEuEnergyStorage,
    /// 每 tick 的额度计数。
    pub ledger: FeLedger,
    /// 服务器的 tick 计数。Java: `level.getServer().getTickCount()`
    pub now: i64,
    /// 被访问的那个面的朝向策略。
    pub faces: PortFaces,
}

/// 端口背后的状态怎么读写。每个（位置，面）一个，由 capability 提供者创建。
pub trait EnergyPortAccess: Send + Sync {
    /// 读出这一刻的状态。方块实体不在了、区块不在 tick 时为 `None`。
    fn load(&self, host: &mut dyn ServerHost) -> Option<EnergyPortState>;

    /// 在事务 `tx` 里把 `state` 的储能和账本写回去。写不进去时返回 `false`，端口就当这次没动。
    fn store(&self, host: &mut dyn ServerHost, tx: &Transaction, state: &EnergyPortState) -> bool;
}

/// 读出状态，让 `transfer` 在上面改，改了就写回。返回 `transfer` 的结果；没动或写不回去时为 0。
fn transact<A: EnergyPortAccess, N: Copy + Default + PartialOrd>(
    access: &A,
    host: &mut dyn ServerHost,
    tx: &Transaction,
    transfer: impl FnOnce(&mut EnergyPortState) -> N,
) -> N {
    let Some(mut state) = access.load(host) else {
        return N::default();
    };
    let moved = transfer(&mut state);
    if moved > N::default() && access.store(host, tx, &state) {
        moved
    } else {
        N::default()
    }
}

/// EU 端口。Java: `EnergyComponent.EuPort` / `AbstractEnergyBlockEntity.LedgerEuPort`
pub struct EuPort<A>(pub A);

impl<A: EnergyPortAccess> EuEnergyHandler for EuPort<A> {
    /// Java: `getAmount()`
    fn amount(&self, host: &mut dyn ServerHost) -> i64 {
        self.0.load(host).map_or(0, |state| state.storage.amount())
    }

    /// Java: `getCapacity()`
    fn capacity(&self, host: &mut dyn ServerHost) -> i64 {
        self.0
            .load(host)
            .map_or(0, |state| state.storage.capacity())
    }

    /// Java: `canConnect(tier)` = `active() && (accepts(side) || emits(side)) && storage.canConnect(tier)`
    fn can_connect(&self, host: &mut dyn ServerHost, cable_tier: CableTier) -> bool {
        self.0.load(host).is_some_and(|state| {
            (state.faces.accepts || state.faces.emits) && state.storage.can_connect(cable_tier)
        })
    }

    /// Java: `canReceive()` = `active() && accepts(side) && storage.getMaxReceive() > 0`
    fn can_receive(&self, host: &mut dyn ServerHost) -> bool {
        self.0
            .load(host)
            .is_some_and(|state| state.faces.accepts && state.storage.max_receive() > 0)
    }

    /// Java: `canExtract()` = `active() && emits(side) && storage.isOutputEnabled()
    /// && storage.getMaxExtract() > 0 && ledger.uncertainOutput() == 0`
    fn can_extract(&self, host: &mut dyn ServerHost) -> bool {
        self.0.load(host).is_some_and(|state| {
            state.faces.emits
                && state.storage.is_output_enabled()
                && state.storage.max_extract() > 0
                && state.ledger.uncertain_output() == 0
        })
    }

    /// Java: `receive(amount, false)` = `accepts(side) ? ledger.receiveWholeEu(amount, false) : 0`
    fn insert(&self, host: &mut dyn ServerHost, tx: &Transaction, amount: i64) -> i64 {
        transact(&self.0, host, tx, |state| {
            if !state.faces.accepts {
                return 0;
            }
            state
                .ledger
                .at(&mut state.storage, state.now, true)
                .receive_whole_eu(amount, false)
        })
    }

    /// Java: `extract(amount, false)` = `emits(side) ? ledger.extractWholeEu(amount, false) : 0`
    fn extract(&self, host: &mut dyn ServerHost, tx: &Transaction, amount: i64) -> i64 {
        transact(&self.0, host, tx, |state| {
            if !state.faces.emits {
                return 0;
            }
            state
                .ledger
                .at(&mut state.storage, state.now, true)
                .extract_whole_eu(amount, false)
        })
    }
}

/// FE 端口：4 FE = 1 EU，精确到 1/4 EU。Java: `FeLedger.port(input, output)`
///
/// Horizon 的 FE 数量是 `u32`，Java 是 `int`。读数和 Java 一样在 `Integer.MAX_VALUE` 饱和；
/// 超过 `Integer.MAX_VALUE` 的请求量按 `Integer.MAX_VALUE` 处理。
pub struct FePort<A>(pub A);

/// 请求量夹到 Java `int` 的范围。
#[inline]
fn requested_fe(amount: u32) -> i32 {
    i32::try_from(amount).unwrap_or(i32::MAX)
}

impl<A: EnergyPortAccess> EnergyHandler for FePort<A> {
    /// Java: `getEnergyStored()` = `fe(storage.scexExactAmount())`
    fn amount(&self, host: &mut dyn ServerHost) -> u32 {
        self.0.load(host).map_or(0, |state| {
            fe_ledger::fe(state.storage.exact_amount()).unsigned_abs()
        })
    }

    /// Java: `getMaxEnergyStored()` = `fe(EnergyAmount.of(storage.getCapacity()))`
    fn capacity(&self, host: &mut dyn ServerHost) -> u32 {
        self.0.load(host).map_or(0, |mut state| {
            state
                .ledger
                .at(&mut state.storage, state.now, true)
                .max_energy_stored()
                .unsigned_abs()
        })
    }

    /// Java: `receiveEnergy(amount, false)` = `input.getAsBoolean() ? receive(amount, false) : 0`
    fn insert(&self, host: &mut dyn ServerHost, tx: &Transaction, amount: u32) -> u32 {
        transact(&self.0, host, tx, |state| {
            if !state.faces.accepts {
                return 0;
            }
            state
                .ledger
                .at(&mut state.storage, state.now, true)
                .receive(requested_fe(amount), false)
        })
        .unsigned_abs()
    }

    /// Java: `extractEnergy(amount, false)` = `output.getAsBoolean() ? extract(amount, false) : 0`
    fn extract(&self, host: &mut dyn ServerHost, tx: &Transaction, amount: u32) -> u32 {
        transact(&self.0, host, tx, |state| {
            if !state.faces.emits {
                return 0;
            }
            state
                .ledger
                .at(&mut state.storage, state.now, true)
                .extract(requested_fe(amount), false)
        })
        .unsigned_abs()
    }
}

/// 给一种方块实体注册三个能量 capability：EU（`mio_icif:sided_eu_energy_storage`）、long 能量
/// （`mio_icif:long_energy_storage`，和 EU 是同一个端口）和 FE（`horizon:energy`）。
/// 在 `Hooks::register` 里调用。
///
/// `access` 为某个位置的某个面造出状态读写器；返回 `None` 表示这个方块实体不提供这个 capability，
/// 让别的提供者回答。`fe` 为 `false` 时不注册 FE（Java 的导线、变压器等：
/// `scexFeCapability` 返回 `null`）。
// Java: core/platform/neoforge/CoreCapabilityRegistration.java registerEntity / registerComponent
pub fn register_energy_ports<A, F>(
    registrar: &mut dyn Registrar,
    kind: &BlockEntityTypeKey,
    fe: bool,
    access: F,
) where
    A: EnergyPortAccess + 'static,
    F: Fn(&mut dyn ServerHost, BlockSide) -> Option<A> + Clone + Send + Sync + 'static,
{
    let sided = access.clone();
    registrar.block_entity_capability(&SIDED, kind, move |host, at| {
        let port: Box<dyn EuEnergyHandler> = Box::new(EuPort(sided(host, at)?));
        Some(port)
    });
    let long = access.clone();
    registrar.block_entity_capability(&LONG_BLOCK, kind, move |host, at| {
        let port: Box<dyn EuEnergyHandler> = Box::new(EuPort(long(host, at)?));
        Some(port)
    });
    if fe {
        registrar.block_entity_capability(&ENERGY, kind, move |host, at| {
            let port: Box<dyn EnergyHandler> = Box::new(FePort(access(host, at)?));
            Some(port)
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

    use mod_api::testing::{FakeBattery, FakeHost};
    use mod_api::{AttachmentType, Compound, Holder, HostTransaction};

    use super::*;
    use crate::core::runtime::energy::custom_eu_energy_storage::SavedEnergyTag;

    /// 测试里状态放在 FakeHost 的附件里：附件在事务日志里，回滚时会恢复。
    #[derive(Clone)]
    struct Cell {
        storage: CustomEuEnergyStorage,
        ledger: FeLedger,
    }

    static CELL: AttachmentType<Cell> = AttachmentType {
        namespace: "mio_icif",
        name: "test_energy_cell",
        default: || Cell {
            storage: CustomEuEnergyStorage::new(0, 0, 0, CableTier::Lv),
            ledger: FeLedger::new(),
        },
        codec: None,
        copy_on_death: false,
        sync: false,
    };

    const POS: [i32; 3] = [0, 64, 0];

    /// 一个面上的读写器。`clock` 是服务器 tick，`present` 为假表示方块被拆了。
    #[derive(Clone)]
    struct CellAccess {
        faces: PortFaces,
        clock: Arc<AtomicI64>,
        present: Arc<AtomicBool>,
    }

    impl EnergyPortAccess for CellAccess {
        fn load(&self, host: &mut dyn ServerHost) -> Option<EnergyPortState> {
            if !self.present.load(Ordering::Relaxed) {
                return None;
            }
            let cell = CELL.get_existing(host, Holder::BlockEntity(POS)).ok()??;
            Some(EnergyPortState {
                storage: cell.storage,
                ledger: cell.ledger,
                now: self.clock.load(Ordering::Relaxed),
                faces: self.faces,
            })
        }

        fn store(
            &self,
            host: &mut dyn ServerHost,
            _: &Transaction,
            state: &EnergyPortState,
        ) -> bool {
            let cell = Cell {
                storage: state.storage.clone(),
                ledger: state.ledger.clone(),
            };
            CELL.set(host, Holder::BlockEntity(POS), cell).is_ok()
        }
    }

    const BOTH: PortFaces = PortFaces {
        accepts: true,
        emits: true,
    };
    const INPUT_ONLY: PortFaces = PortFaces {
        accepts: true,
        emits: false,
    };
    const OUTPUT_ONLY: PortFaces = PortFaces {
        accepts: false,
        emits: true,
    };

    /// 一个放着 `example.sicore.ComposedStorage` 的世界。
    /// Java: `new EnergyComponent(this, 1024, 32, 32, CableTier.LV, …)`，归电网管。
    struct World {
        host: FakeHost,
        clock: Arc<AtomicI64>,
        present: Arc<AtomicBool>,
    }

    impl World {
        fn new() -> Self {
            let mut host = FakeHost::new();
            let mut storage = CustomEuEnergyStorage::new(1024, 32, 32, CableTier::Lv);
            storage.set_network_controlled(true).unwrap();
            let cell = Cell {
                storage,
                ledger: FeLedger::new(),
            };
            let server: &mut dyn ServerHost = &mut host;
            CELL.set(server, Holder::BlockEntity(POS), cell).unwrap();
            Self {
                host,
                clock: Arc::new(AtomicI64::new(100)),
                present: Arc::new(AtomicBool::new(true)),
            }
        }

        fn access(&self, faces: PortFaces) -> CellAccess {
            CellAccess {
                faces,
                clock: self.clock.clone(),
                present: self.present.clone(),
            }
        }

        fn cell(&mut self) -> Cell {
            let server: &mut dyn ServerHost = &mut self.host;
            CELL.get_existing(server, Holder::BlockEntity(POS))
                .unwrap()
                .unwrap()
        }

        fn stored(&mut self) -> i64 {
            self.cell().storage.amount()
        }

        fn generate(&mut self, amount: i64) {
            let mut cell = self.cell();
            assert_eq!(cell.storage.generate_energy_internal(amount, false), amount);
            let server: &mut dyn ServerHost = &mut self.host;
            CELL.set(server, Holder::BlockEntity(POS), cell).unwrap();
        }

        /// 在事务里跑 `f` 并提交。
        fn commit<T>(&mut self, f: impl FnOnce(&mut dyn ServerHost, &Transaction) -> T) -> T {
            let server: &mut dyn ServerHost = &mut self.host;
            let done: Result<T, ()> = server.transaction(|host, tx| Ok(f(host, tx)));
            done.unwrap()
        }

        /// 在事务里跑 `f` 再回滚：Java 的 `simulate = true`。
        fn simulate<T>(&mut self, f: impl FnOnce(&mut dyn ServerHost, &Transaction) -> T) -> T {
            let server: &mut dyn ServerHost = &mut self.host;
            let aborted: Result<(), T> = server.transaction(|host, tx| Err(f(host, tx)));
            aborted.unwrap_err()
        }
    }

    // Java GameTest: CoreGameTests.mixedInputSimulationPersistenceAndRemoval
    //   （EU 走 `EUApi.SIDED` 的西面，FE 走 `Capabilities.EnergyStorage.BLOCK` 的北面）。
    #[test]
    fn mixed_input_simulation_persistence_and_removal() {
        let mut world = World::new();
        let eu = EuPort(world.access(BOTH));
        let fe = FePort(world.access(BOTH));

        // "Input simulation is incorrect" / "Simulation changed the balance"
        assert_eq!(world.simulate(|host, tx| eu.insert(host, tx, 32)), 32);
        assert_eq!(world.simulate(|host, tx| fe.insert(host, tx, 128)), 128);
        assert_eq!(world.stored(), 0);
        // "EU input failed" / "FE input failed"
        assert_eq!(world.commit(|host, tx| eu.insert(host, tx, 16)), 16);
        assert_eq!(world.commit(|host, tx| fe.insert(host, tx, 64)), 64);
        // "Input budget bypass across interfaces/faces"
        assert_eq!(world.commit(|host, tx| eu.insert(host, tx, 1)), 0);
        assert_eq!(world.commit(|host, tx| fe.insert(host, tx, 1)), 0);
        // "Input conservation failed"
        assert_eq!(world.stored(), 32);

        // 下一 tick。"Next-tick input budget did not reset"
        world.clock.fetch_add(1, Ordering::Relaxed);
        assert_eq!(world.commit(|host, tx| fe.insert(host, tx, 1)), 1);
        // "Fractional FE was lost"：存档里 scex_energy_fraction > 0。
        let cell = world.cell();
        let mut saved = Compound::new();
        cell.storage.save_balance(&mut saved).unwrap();
        cell.ledger.save(&mut saved);
        assert!(matches!(
            saved.get(&"scex_energy_fraction".into()),
            Some(mod_api::Tag::Long(fraction)) if *fraction > 0
        ));

        // 拆掉方块。"Removed owner's cached input remains active" /
        // "Removed capability still advertises input"
        world.present.store(false, Ordering::Relaxed);
        assert_eq!(world.commit(|host, tx| eu.insert(host, tx, 1)), 0);
        assert_eq!(world.commit(|host, tx| fe.insert(host, tx, 1)), 0);
        assert!(!eu.can_receive(&mut world.host));
        assert_eq!(fe.amount(&mut world.host), 0);

        // 放回去，从存档读回。"Whole saved EU changed" / "Fractional saved FE changed"
        let mut restored = CustomEuEnergyStorage::new(1024, 32, 32, CableTier::Lv);
        restored.set_network_controlled(true).unwrap();
        restored
            .load_balance(&saved, SavedEnergyTag::AnyNumeric)
            .unwrap();
        let mut ledger = FeLedger::new();
        ledger.load(&saved);
        let server: &mut dyn ServerHost = &mut world.host;
        CELL.set(
            server,
            Holder::BlockEntity(POS),
            Cell {
                storage: restored,
                ledger,
            },
        )
        .unwrap();
        world.present.store(true, Ordering::Relaxed);
        assert_eq!(world.stored(), 32);
        assert_eq!(fe.amount(&mut world.host), 129);
        assert_eq!(eu.amount(&mut world.host), 32);
    }

    // Java GameTest: CoreGameTests.sharedOutputBudgetAndChangingFaces
    //   （东面输出；西面不是输出面；`closePorts()` 之后哪个面都不输出）。
    #[test]
    fn shared_output_budget_and_changing_faces() {
        let mut world = World::new();
        world.generate(128);
        let eu = EuPort(world.access(OUTPUT_ONLY));
        let fe = FePort(world.access(OUTPUT_ONLY));
        let wrong_side = EuPort(world.access(INPUT_ONLY));

        // "Wrong-side output was accepted"
        assert_eq!(world.commit(|host, tx| wrong_side.extract(host, tx, 1)), 0);
        // "Output simulation changed balance"
        assert_eq!(world.simulate(|host, tx| eu.extract(host, tx, 32)), 32);
        assert_eq!(world.stored(), 128);
        // "Mixed output failed"
        assert_eq!(world.commit(|host, tx| eu.extract(host, tx, 16)), 16);
        assert_eq!(world.commit(|host, tx| fe.extract(host, tx, 64)), 64);
        // "Output budget bypass"
        assert_eq!(world.commit(|host, tx| eu.extract(host, tx, 1)), 0);
        assert_eq!(world.commit(|host, tx| fe.extract(host, tx, 1)), 0);
        // "Output conservation failed"
        assert_eq!(world.stored(), 96);

        // 下一 tick。"Output budget did not reset"
        world.clock.fetch_add(1, Ordering::Relaxed);
        assert_eq!(world.simulate(|host, tx| eu.extract(host, tx, 32)), 32);
        assert!(eu.can_extract(&mut world.host));
        // 关掉所有面。"Cached ports ignored a face change" / "Closed port advertised output"
        let closed = PortFaces {
            accepts: false,
            emits: false,
        };
        let eu = EuPort(world.access(closed));
        let fe = FePort(world.access(closed));
        assert_eq!(world.commit(|host, tx| eu.extract(host, tx, 1)), 0);
        assert_eq!(world.commit(|host, tx| fe.extract(host, tx, 4)), 0);
        assert!(!eu.can_extract(&mut world.host));
        assert!(!eu.can_connect(&mut world.host, CableTier::Lv));
        assert_eq!(world.stored(), 96);
    }

    // Java: EuPort / LedgerEuPort 的只读方法（按源码）：
    //   getAmount = stored，getCapacity = capacity；
    //   canConnect(tier) = (accepts || emits) && storage.canConnect(tier)（LV 储能不接 MV 线）；
    //   canReceive 要求 accepts 且 maxReceive > 0；canExtract 要求 emits、输出开着、maxExtract > 0、
    //   没有不确定的输出。FE 端口：getEnergyStored = fe(exact)，getMaxEnergyStored = fe(capacity)。
    #[test]
    fn ports_read_the_storage() {
        let mut world = World::new();
        world.generate(10);
        let eu = EuPort(world.access(BOTH));
        let fe = FePort(world.access(BOTH));
        let input = EuPort(world.access(INPUT_ONLY));
        let host = &mut world.host;

        assert_eq!(eu.amount(host), 10);
        assert_eq!(eu.capacity(host), 1024);
        assert_eq!(fe.amount(host), 40);
        assert_eq!(fe.capacity(host), 4096);
        assert!(eu.can_connect(host, CableTier::Lv));
        assert!(!eu.can_connect(host, CableTier::Mv));
        assert!(eu.can_connect_name(host, "lv"));
        assert!(!eu.can_connect_name(host, "mv"));
        assert!(!eu.can_connect_name(host, "nope"));
        assert!(eu.can_receive(host) && eu.can_extract(host));
        assert!(input.can_receive(host) && !input.can_extract(host));

        // 有不确定的输出时不再输出（Java: `ledger.uncertainOutput() == 0`）。
        let mut cell = world.cell();
        cell.ledger.load_uncertain_output(4);
        let server: &mut dyn ServerHost = &mut world.host;
        CELL.set(server, Holder::BlockEntity(POS), cell).unwrap();
        assert!(!eu.can_extract(&mut world.host));
        assert_eq!(world.commit(|host, tx| eu.extract(host, tx, 1)), 0);
        assert_eq!(world.commit(|host, tx| fe.extract(host, tx, 4)), 0);
    }

    // Horizon 的 FE 是 u32，Java 是 int：超过 Integer.MAX_VALUE 的请求按 Integer.MAX_VALUE 处理，
    //   结果仍受每 tick 额度限制（32 EU/t = 128 FE）。
    #[test]
    fn oversized_fe_requests_are_clamped_to_the_java_range() {
        let mut world = World::new();
        let fe = FePort(world.access(BOTH));
        assert_eq!(world.commit(|host, tx| fe.insert(host, tx, u32::MAX)), 128);
        assert_eq!(world.stored(), 32);
        assert_eq!(world.commit(|host, tx| fe.extract(host, tx, u32::MAX)), 128);
        assert_eq!(world.stored(), 0);
    }

    // 和游戏自己的 FE 储能（`mod_api::ENERGY` 的默认处理器）在同一个事务里对接：
    // 从端口取出的 FE 放进旁边的电池；事务回滚时两边都回到原样。
    // 数字按 Java 规则手算：储能 100 EU、输出 32 EU/t → 一个 tick 最多 128 FE。
    #[test]
    fn fe_moves_into_a_game_battery_inside_one_transaction() {
        let mut world = World::new();
        world.generate(100);
        let level = world.host.level.level();
        let battery_at = [1, 64, 0];
        world.host.level.block_entity(battery_at).energy = Some(FakeBattery::new(0, 1000));
        let fe = FePort(world.access(OUTPUT_ONLY));
        let battery = {
            let server: &mut dyn ServerHost = &mut world.host;
            level.capability(server, &ENERGY, battery_at, None).unwrap()
        };
        let push = |host: &mut dyn ServerHost, tx: &Transaction| {
            let out = fe.extract(host, tx, 1000);
            battery.insert(host, tx, out)
        };

        assert_eq!(world.simulate(push), 128);
        assert_eq!(world.stored(), 100);
        let held = |world: &World| {
            let entity = world.host.level.block_entity_at(battery_at).unwrap();
            entity.energy.as_ref().unwrap().amount
        };
        assert_eq!(held(&world), 0);

        assert_eq!(world.commit(push), 128);
        assert_eq!(world.stored(), 68);
        assert_eq!(held(&world), 128);
        // 同一个 tick 的输出额度用完了。
        assert_eq!(world.commit(push), 0);
    }
}
