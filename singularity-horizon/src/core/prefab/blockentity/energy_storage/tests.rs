use mod_api::{Compound, Tag};

use super::*;

/// BatBox 的参数。Java: common/blockentity/…/mio_icif_batbox_entity 构造函数
/// `super(pos, state, type, 40000, 32, 32, CableTier.LV)`，`usesClassicRedstoneThresholds()` 为真。
const BATBOX: StorageSpec = StorageSpec {
    capacity: 40_000,
    max_receive: 32,
    max_extract: 32,
    tier: CableTier::Lv,
    classic_thresholds: true,
};

const NORTH: u8 = 2;
const EAST: u8 = 5;

fn eu(whole: i64) -> EnergyAmount {
    EnergyAmount::of(whole).unwrap()
}

fn credit(whole: i64) -> Delta {
    Delta {
        credit: eu(whole),
        debit: EnergyAmount::ZERO,
    }
}

// Java: IndependentSiEnergy.ports() 对储能方块：输入面是 `canConsumePowerFromSide`（除输出面外五面），
//   输出面是 `canProvidePowerFromSide`（朝向那一面）。CompatEnergyGameTests.gtNetworkFeedsSiStorage：
//   “BatBox 输入面收电，输出面拒收”。FairGridGameTests.seriesFurnacesGetEqualShares：一个 BatBox
//   每 tick 送 32 EU（包 32、1 包）；Round111276GameTests.storageGetsItsShareBeforeALoadsBuffer：
//   BatBox 的额定输入 32。
#[test]
fn a_batbox_sends_from_its_front_and_takes_from_the_other_faces() {
    let mut batbox = EnergyStorageBlock::new(BATBOX);
    batbox.update_energy_output();
    let spec = batbox.port_spec(Some(EAST)).unwrap();
    assert_eq!(spec.outputs, 1 << EAST);
    assert_eq!(spec.inputs, ALL_FACES & !(1 << EAST));
    assert_eq!(spec.capacity, 40_000);
    assert_eq!(spec.max_receive, 32);
    assert_eq!(spec.policy, EnergyPacketPolicy::new(32, 1, true).unwrap());
    assert_eq!(spec.packet_limit, 32);
    assert!(spec.storage);
    assert!(!spec.dispatchable);
    // 普通负荷优先级的序号是 1。Java: `LoadPriority.NORMAL.ordinal()`
    assert_eq!(spec.tier, 1);

    // 没有朝向属性时输出面是北。Java: `getOutputSide()` 的 `return Direction.NORTH`
    assert_eq!(batbox.port_spec(None).unwrap().outputs, 1 << NORTH);

    // 对外端口按面：输出面只送不收，别的面只收不送，不分面的访问两样都行。
    let front = EnergyStorageBlock::port_faces(EAST, Some(EAST));
    assert!(front.emits && !front.accepts);
    let side = EnergyStorageBlock::port_faces(EAST, Some(NORTH));
    assert!(side.accepts && !side.emits);
    let any = EnergyStorageBlock::port_faces(EAST, None);
    assert!(any.accepts && any.emits);
}

// Java: ports() 的 `if (!quote.outputEnabled()) outputs = 0;` 和
//   `if (remote.isRemotelyDisabled()) { inputs = 0; outputs = 0; }`
#[test]
fn output_switch_and_remote_switch_close_faces() {
    let mut batbox = EnergyStorageBlock::new(BATBOX);
    assert!(batbox.set_redstone_mode(7));
    batbox.update_redstone_input(false);
    batbox.update_energy_output();
    let spec = batbox.port_spec(Some(EAST)).unwrap();
    assert_eq!(spec.outputs, 0);
    assert_eq!(spec.inputs, ALL_FACES & !(1 << EAST));

    assert!(batbox.energy.set_remotely_disabled(true));
    let spec = batbox.port_spec(Some(EAST)).unwrap();
    assert_eq!((spec.inputs, spec.outputs), (0, 0));
}

// Java: AbstractEnergyStorageBlockEntity.shouldEmitEnergy：模式 5 有信号停、模式 7 有信号才送、
//   模式 6 有信号时经典箱子在余额 > 容量 − 20 × baseExtract（40000 − 640 = 39360）时才送；
//   updateRedstoneInput 只在模式 5–7 读信号。
#[test]
fn redstone_modes_gate_the_output() {
    let mut batbox = EnergyStorageBlock::new(BATBOX);
    for mode in [0, 1, 2, 3, 4] {
        batbox.set_redstone_mode(mode);
        assert!(!batbox.needs_signal());
        batbox.update_redstone_input(true);
        assert!(!batbox.has_redstone_input());
        assert!(batbox.should_emit_energy());
    }

    batbox.set_redstone_mode(5);
    batbox.update_redstone_input(true);
    assert!(!batbox.should_emit_energy());
    batbox.update_redstone_input(false);
    assert!(batbox.should_emit_energy());

    batbox.set_redstone_mode(7);
    batbox.update_redstone_input(false);
    assert!(!batbox.should_emit_energy());
    batbox.update_redstone_input(true);
    assert!(batbox.should_emit_energy());

    batbox.set_redstone_mode(6);
    batbox.update_redstone_input(true);
    batbox.energy.storage.set_energy(39_360).unwrap();
    assert!(!batbox.should_emit_energy());
    batbox.energy.storage.set_energy(39_361).unwrap();
    assert!(batbox.should_emit_energy());
    batbox.update_redstone_input(false);
    batbox.energy.storage.set_energy(0).unwrap();
    assert!(batbox.should_emit_energy());

    // 不是经典箱子：要满了才送。
    let mut plain = EnergyStorageBlock::new(StorageSpec {
        classic_thresholds: false,
        ..BATBOX
    });
    plain.set_redstone_mode(6);
    plain.update_redstone_input(true);
    plain.energy.storage.set_energy(39_999).unwrap();
    assert!(!plain.should_emit_energy());
    plain.energy.storage.set_energy(40_000).unwrap();
    assert!(plain.should_emit_energy());
}

// Java: setRedstoneMode：`if (mode >= 0 && mode < REDSTONE_MODES && mode != this.redstoneMode)`
#[test]
fn only_eight_redstone_modes_exist() {
    let mut batbox = EnergyStorageBlock::new(BATBOX);
    assert!(!batbox.set_redstone_mode(0));
    assert!(!batbox.set_redstone_mode(8));
    assert!(!batbox.set_redstone_mode(-1));
    assert!(batbox.set_redstone_mode(3));
    assert_eq!(batbox.redstone_mode(), 3);
}

// 进出记进储能；放不下的进账、扣不动的出账退回给调用方（端点规矩第 1 步，PORTING.md“引擎胶水”）。
#[test]
fn grid_deltas_land_in_the_storage() {
    let mut batbox = EnergyStorageBlock::new(BATBOX);
    let rest = batbox.apply_delta(credit(32)).unwrap();
    assert!(rest.is_zero());
    assert_eq!(batbox.balance(), eu(32));

    let rest = batbox
        .apply_delta(Delta {
            credit: EnergyAmount::ZERO,
            debit: eu(40),
        })
        .unwrap();
    assert_eq!(batbox.balance(), EnergyAmount::ZERO);
    assert_eq!(rest.debit, eu(8));

    batbox.energy.storage.set_energy(39_990).unwrap();
    let rest = batbox.apply_delta(credit(32)).unwrap();
    assert_eq!(batbox.balance(), eu(40_000));
    assert_eq!(rest.credit, eu(22));
}

// 一次 tick：记进出 → 读红石 → 定输出开关 → 端口参数（Java tick 的 updateRedstoneInput、updateEnergyOutput）。
#[test]
fn a_tick_applies_the_delta_then_publishes_the_ports() {
    let mut batbox = EnergyStorageBlock::new(BATBOX);
    batbox.set_redstone_mode(5);
    let (spec, rest) = batbox
        .tick(StorageTickInput {
            facing: Some(NORTH),
            signal: true,
            delta: credit(32),
        })
        .unwrap();
    assert!(rest.is_zero());
    assert_eq!(batbox.balance(), eu(32));
    assert!(!batbox.energy.storage.is_output_enabled());
    assert_eq!(spec.unwrap().outputs, 0);
}

// Java: saveAdditional：基类的键 + `RedstoneMode`（byte）；loadAdditional 有这个键才读；
//   getUpdateTag 也带 `RedstoneMode`。物品栏（`Items`）没搬，不读不写。
#[test]
fn saved_data_round_trips_with_the_java_keys() {
    let mut batbox = EnergyStorageBlock::new(BATBOX);
    batbox.set_redstone_mode(6);
    batbox.energy.storage.set_energy(1234).unwrap();
    let mut tag = Compound::new();
    tag.insert("Items".into(), Tag::Compound(Compound::new()));
    assert!(batbox.save(&mut tag).unwrap());
    assert_eq!(tag.get(&"RedstoneMode".into()), Some(&Tag::Byte(6)));
    assert_eq!(tag.get(&"energy".into()), Some(&Tag::Long(1234)));
    assert!(tag.contains_key(&"Items".into()));
    assert!(!batbox.differs_from(&tag).unwrap());
    assert!(!batbox.save(&mut tag).unwrap());

    let loaded = EnergyStorageBlock::from_saved(BATBOX, &tag).unwrap();
    assert_eq!(loaded.redstone_mode(), 6);
    assert_eq!(loaded.balance(), eu(1234));

    let mut update = Compound::new();
    loaded.write_update_tag(&mut update).unwrap();
    assert_eq!(update.get(&"RedstoneMode".into()), Some(&Tag::Byte(6)));
    assert_eq!(update.get(&"energy".into()), Some(&Tag::Long(1234)));
}
