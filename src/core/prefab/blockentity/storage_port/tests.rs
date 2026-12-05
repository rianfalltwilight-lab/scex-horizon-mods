use mod_api::{Compound, Tag};

use super::*;
use crate::core::api::energy::storage::CableTier;

/// BatBox 的参数。Java: mio_icif_batbox_entity `super(pos, state, type, 40000, 32, 32, CableTier.LV)`
const BATBOX: StorageSpec = StorageSpec {
    capacity: 40_000,
    max_receive: 32,
    max_extract: 32,
    tier: CableTier::Lv,
    classic_thresholds: true,
};

const EAST: u8 = 5;
const WEST: u8 = 4;

fn view(facing: Option<u8>, side: Option<u8>) -> PortView {
    PortView {
        facing,
        side,
        signal: false,
        now: 7,
    }
}

fn saved(energy: i64) -> Compound {
    let mut tag = Compound::new();
    tag.insert("energy".into(), Tag::Long(energy));
    tag.insert("scex_energy_fraction".into(), Tag::Long(0));
    tag
}

// Java GameTest: CompatEnergyGameTests.gtNetworkFeedsSiStorage：BatBox 的输入面收 32 EU（32 V × 1 A
//   记 +32 EU），输出面拒收。Java: LedgerEuPort.accepts / emits 对储能方块按面。
#[test]
fn the_port_takes_on_an_input_face_and_refuses_on_the_output_face() {
    let mut input = port_state(
        BATBOX,
        &saved(0),
        view(Some(EAST), Some(WEST)),
        FeLedger::new(),
    )
    .unwrap();
    assert!(input.faces.accepts && !input.faces.emits);
    let taken = input
        .ledger
        .at(&mut input.storage, input.now, true)
        .receive_whole_eu(32, false);
    assert_eq!(taken, 32);
    // 同一个 tick 的额度用完了（输入速率 32 EU/t）。Java: FeLedger 的每 tick 输入上限
    let more = input
        .ledger
        .at(&mut input.storage, input.now, true)
        .receive_whole_eu(32, false);
    assert_eq!(more, 0);

    let patch = port_patch(&input, &saved(0)).unwrap();
    assert_eq!(patch.get(&"energy".into()), Some(&Tag::Long(32)));
    assert_eq!(
        patch.get(&"scex_energy_fraction".into()),
        Some(&Tag::Long(0))
    );
    // 没有不确定的 FE、存档里也没有这个键：不写。
    assert!(!patch.contains_key(&"scex_fe_uncertain_output".into()));

    let output = port_state(
        BATBOX,
        &saved(0),
        view(Some(EAST), Some(EAST)),
        FeLedger::new(),
    )
    .unwrap();
    assert!(output.faces.emits && !output.faces.accepts);
}

// Java: AbstractEnergyBlockEntity.saveAdditional 在 FE 桥建出来之后总写 `scex_fe_uncertain_output`；
//   存档里已经有这个键时端口照样写它（值来自账本）。
#[test]
fn an_existing_uncertain_output_key_is_kept() {
    let mut tag = saved(5);
    tag.insert("scex_fe_uncertain_output".into(), Tag::Int(0));
    let state = port_state(BATBOX, &tag, view(None, None), FeLedger::new()).unwrap();
    let patch = port_patch(&state, &tag).unwrap();
    assert_eq!(
        patch.get(&"scex_fe_uncertain_output".into()),
        Some(&Tag::Int(0))
    );
    assert_eq!(patch.get(&"energy".into()), Some(&Tag::Long(5)));
}

// Java: AbstractEnergyStorageBlockEntity.updateEnergyOutput（红石模式 7 没有信号时关掉输出）和
//   LedgerEuPort.canExtract 的 `storage.isOutputEnabled()`：存档里不存输出开关，端口按现在的信号重算。
#[test]
fn the_output_switch_follows_the_redstone_mode() {
    let mut tag = saved(100);
    tag.insert("RedstoneMode".into(), Tag::Byte(7));
    let off = port_state(BATBOX, &tag, view(Some(EAST), Some(EAST)), FeLedger::new()).unwrap();
    assert!(!off.storage.is_output_enabled());
    let mut lit = view(Some(EAST), Some(EAST));
    lit.signal = true;
    let on = port_state(BATBOX, &tag, lit, FeLedger::new()).unwrap();
    assert!(on.storage.is_output_enabled());
}
