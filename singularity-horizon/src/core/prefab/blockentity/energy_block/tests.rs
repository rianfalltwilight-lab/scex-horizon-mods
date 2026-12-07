//! 从 `energy_block.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use super::*;

fn compound(entries: impl IntoIterator<Item = (&'static str, Tag)>) -> Compound {
    entries
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
}

fn keys_of(tag: &Compound) -> Vec<String> {
    tag.keys().map(|key| key.to_string_lossy()).collect()
}

// Java: AbstractEnergyBlockEntity 的三参数构造函数：10000 EU、100 / 100 EU/t、LV；
//   字段初值：不是电源、输出 0、没有远程断开、优先级 NORMAL。
#[test]
fn defaults_match_the_java_constructor() {
    let block = EnergyBlock::with_defaults(true);
    assert_eq!(block.storage.capacity(), 10_000);
    assert_eq!(block.storage.max_receive(), 100);
    assert_eq!(block.storage.max_extract(), 100);
    assert_eq!(block.storage.cable_tier(), CableTier::Lv);
    assert!(block.storage.network_controlled());
    assert_eq!(block.storage.amount(), 0);
    assert!(!block.is_power_source());
    assert_eq!(block.power_output(), 0);
    assert!(!block.is_remotely_disabled());
    assert_eq!(block.load_priority(), LoadPriority::Normal);
    assert!(
        !EnergyBlock::with_defaults(false)
            .storage
            .network_controlled()
    );
}

// Java: saveAdditional：energy（long）、scex_energy_fraction（long）、cable_tier（等级名）、
//   is_power_source（boolean = byte）、power_output（long）；remote_disabled 只在为真时写，
//   load_priority 只在不是 NORMAL 时写。
// Java GameTest: MachineRecoveryGameTests（扳手拆下的机器数据里 `getLong("energy") == 1234`）。
#[test]
fn saves_under_the_java_keys() {
    let mut block = EnergyBlock::new(4000, 32, 0, CableTier::Lv, true);
    assert_eq!(block.generate_energy(1234, false), 1234);
    let mut tag = Compound::new();
    assert!(block.save(&mut tag).unwrap());
    assert_eq!(
        tag,
        compound([
            ("energy", Tag::Long(1234)),
            ("scex_energy_fraction", Tag::Long(0)),
            ("cable_tier", Tag::String("lv".into())),
            ("is_power_source", Tag::Byte(0)),
            ("power_output", Tag::Long(0)),
        ])
    );
    // 没变的时候再存一次：什么都不改。
    assert!(!block.differs_from(&tag).unwrap());
    assert!(!block.save(&mut tag).unwrap());
    assert!(block.differs_from(&Compound::new()).unwrap());

    block.set_as_power_source(32);
    assert!(block.set_remotely_disabled(true));
    assert!(block.set_load_priority(LoadPriority::Critical));
    assert!(block.save(&mut tag).unwrap());
    assert_eq!(tag.get(&"is_power_source".into()), Some(&Tag::Byte(1)));
    assert_eq!(tag.get(&"power_output".into()), Some(&Tag::Long(32)));
    assert_eq!(tag.get(&"remote_disabled".into()), Some(&Tag::Byte(1)));
    assert_eq!(
        tag.get(&"load_priority".into()),
        Some(&Tag::String("CRITICAL".into()))
    );

    // 改回默认值：两个“只在非默认时才写”的键被删掉。
    assert!(block.set_remotely_disabled(false));
    assert!(!block.set_remotely_disabled(false));
    assert!(block.set_load_priority(LoadPriority::Normal));
    assert!(!block.set_load_priority(LoadPriority::Normal));
    assert!(block.save(&mut tag).unwrap());
    assert_eq!(
        keys_of(&tag),
        [
            "cable_tier",
            "energy",
            "is_power_source",
            "power_output",
            "scex_energy_fraction"
        ]
    );
}

// Java: saveAdditional 之后 loadAdditional：所有字段原样回来。别的键（这里是
//   scex_fe_uncertain_output 和物品栏）不被碰。
#[test]
fn round_trips_and_leaves_other_keys_alone() {
    let mut block = EnergyBlock::new(4000, 32, 32, CableTier::Mv, true);
    block.set_as_power_source(128);
    block.set_remotely_disabled(true);
    block.set_load_priority(LoadPriority::Deferrable);
    block.generate_energy(777, false);
    block.produce(0.25).unwrap();
    let mut tag = compound([
        ("scex_fe_uncertain_output", Tag::Int(12)),
        ("inventory", Tag::Compound(Compound::new())),
    ]);
    block.save(&mut tag).unwrap();
    assert_eq!(
        tag.get(&"scex_fe_uncertain_output".into()),
        Some(&Tag::Int(12))
    );
    assert!(tag.contains_key(&"inventory".into()));

    let mut loaded = EnergyBlock::new(4000, 32, 32, CableTier::Mv, true);
    loaded.load(&tag).unwrap();
    // 储能里的电源标志不进存档（Java 也是这样），由机器的构造函数重新设。
    loaded.storage.set_as_power_source(128);
    // “余额变过”的标志不属于状态本身。
    block.storage.take_dirty();
    loaded.storage.take_dirty();
    assert_eq!(loaded, block);
    assert_eq!(loaded.storage.amount(), 777);
    assert_eq!(
        loaded.storage.exact_amount().fraction(),
        EnergyAmount::UNITS / 4
    );
}

// Java: loadAdditional 的各个条件（按源码）：
//   energy 只认 TAG_LONG 和 TAG_INT；is_power_source 有键才读；power_output 只认 TAG_LONG；
//   load_priority 用 valueOf，不认识的名字（包括小写、不是字符串）保持 NORMAL；
//   remote_disabled 是 getBoolean（没有键 → false）。
#[test]
fn loading_follows_the_java_conditions() {
    let mut block = EnergyBlock::new(4000, 32, 32, CableTier::Lv, true);
    block.set_as_power_source(32);
    block.generate_energy(50, false);

    // 更早的存档：energy 是 int。
    block.load(&compound([("energy", Tag::Int(1500))])).unwrap();
    assert_eq!(block.storage.amount(), 1500);
    // 没有 is_power_source / power_output 键：保持原值。
    assert!(block.is_power_source());
    assert_eq!(block.power_output(), 32);

    // short 的 energy 不认：余额不动。int 的 power_output 不认。
    block
        .load(&compound([
            ("energy", Tag::Short(7)),
            ("power_output", Tag::Int(999)),
            ("is_power_source", Tag::Byte(1)),
        ]))
        .unwrap();
    assert_eq!(block.storage.amount(), 1500);
    assert_eq!(block.power_output(), 32);

    block
        .load(&compound([
            ("is_power_source", Tag::Byte(0)),
            ("power_output", Tag::Long(64)),
            ("remote_disabled", Tag::Byte(1)),
            ("load_priority", Tag::String("DEFERRABLE".into())),
        ]))
        .unwrap();
    assert!(!block.is_power_source());
    // getPowerOutput() 在不是电源时是 0，字段本身读成了 64。
    assert_eq!(block.power_output(), 0);
    assert!(block.is_remotely_disabled());
    assert_eq!(block.load_priority(), LoadPriority::Deferrable);

    for bad in [
        Tag::String("deferrable".into()),
        Tag::String("URGENT".into()),
        Tag::Int(2),
    ] {
        block.load(&compound([("load_priority", bad)])).unwrap();
        assert_eq!(block.load_priority(), LoadPriority::Normal);
    }
    // 每次读档 remote_disabled 都按存档来：没有键就是 false。
    assert!(!block.is_remotely_disabled());
}

// Java: apiSetEnergy → CustomEUEnergyStorage.setEnergy：不归电网管的储能把读回的余额夹到容量，
//   归电网管的不夹。
#[test]
fn only_storages_outside_the_network_clamp_on_load() {
    let saved = compound([("energy", Tag::Long(9000))]);
    let mut owned = EnergyBlock::new(4000, 32, 32, CableTier::Lv, true);
    owned.load(&saved).unwrap();
    assert_eq!(owned.storage.amount(), 9000);
    let mut standalone = EnergyBlock::new(4000, 32, 32, CableTier::Lv, false);
    standalone.load(&saved).unwrap();
    assert_eq!(standalone.storage.amount(), 4000);
}

// Java: getUpdateTag：energy、cable_tier、is_power_source、power_output；
//   scex_energy_fraction 只在 scexNetworkControlled() 时发。
#[test]
fn the_update_tag_carries_what_clients_read() {
    let mut block = EnergyBlock::new(4000, 32, 32, CableTier::Hv, true);
    block.set_as_power_source(512);
    block.set_remotely_disabled(true);
    block.generate_energy(40, false);
    let mut tag = Compound::new();
    block.write_update_tag(&mut tag).unwrap();
    assert_eq!(
        tag,
        compound([
            ("energy", Tag::Long(40)),
            ("scex_energy_fraction", Tag::Long(0)),
            ("cable_tier", Tag::String("hv".into())),
            ("is_power_source", Tag::Byte(1)),
            ("power_output", Tag::Long(512)),
        ])
    );

    let standalone = EnergyBlock::new(4000, 32, 32, CableTier::Lv, false);
    let mut tag = Compound::new();
    standalone.write_update_tag(&mut tag).unwrap();
    assert!(!tag.contains_key(&"scex_energy_fraction".into()));
    assert_eq!(tag.len(), 4);
}

// Java: setAsPowerSource 设基类和储能两份；setAsConsumer 只清基类那一份；
//   getPowerOutput() = isPowerSource ? powerOutput : 0。
#[test]
fn source_and_consumer_flags() {
    let mut block = EnergyBlock::with_defaults(true);
    block.set_as_power_source(32);
    assert!(block.is_power_source() && block.storage.is_power_source());
    assert_eq!(
        (block.power_output(), block.storage.power_output()),
        (32, 32)
    );
    block.set_as_consumer();
    assert!(!block.is_power_source());
    assert_eq!(block.power_output(), 0);
    assert!(block.storage.is_power_source());
}

// Java: LedgerEuPort.accepts() / emits()：能接线的面上，用电器收电、电源送电；
//   canConnect(side) 为假的面两个都是 false。
// Java GameTest: CoreGameTests.sharedOutputBudgetAndChangingFaces（"Wrong-side output was accepted"）。
#[test]
fn consumers_accept_and_sources_emit() {
    let mut block = EnergyBlock::with_defaults(true);
    assert_eq!(
        block.port_faces(true),
        PortFaces {
            accepts: true,
            emits: false
        }
    );
    block.set_as_power_source(32);
    assert_eq!(
        block.port_faces(true),
        PortFaces {
            accepts: false,
            emits: true
        }
    );
    assert_eq!(
        block.port_faces(false),
        PortFaces {
            accepts: false,
            emits: false
        }
    );
}

// Java: apiUseEnergy 不受 maxExtract 限制；IUpgradableBlock.useEnergy(amount) 在不够时
//   仍然扣掉现有的并返回 false；apiGenerateEnergy 不受 maxReceive 限制、受容量限制；
//   produce(eu) 对不大于 0 的值和 NaN 返回 0。
#[test]
fn internal_energy_use_and_generation() {
    let mut block = EnergyBlock::new(1000, 32, 0, CableTier::Lv, true);
    assert_eq!(block.generate_energy(1500, false), 1000);
    assert_eq!(block.use_energy(300, true), 300);
    assert_eq!(block.storage.amount(), 1000);
    assert!(block.use_energy_fully(300));
    assert!(!block.use_energy_fully(900));
    assert_eq!(block.storage.amount(), 0);

    assert_eq!(block.produce(0.0).unwrap(), 0.0);
    assert_eq!(block.produce(-3.0).unwrap(), 0.0);
    assert_eq!(block.produce(f64::NAN).unwrap(), 0.0);
    assert_eq!(block.produce(2.5).unwrap(), 2.5);
    assert_eq!(block.storage.amount(), 2);
    // 不归电网管的储能不能带小数发电（Java 抛 IllegalStateException）。
    let mut standalone = EnergyBlock::new(1000, 32, 0, CableTier::Lv, false);
    assert_eq!(
        standalone.produce(1.0),
        Err(EuStorageError::NotNetworkControlled)
    );
}

// Java: machineStatus() = runFlag() ? RUNNING : OFF
#[test]
fn the_default_lamp_follows_the_run_flag() {
    assert_eq!(EnergyBlock::machine_status(true), MachineStatus::Running);
    assert_eq!(EnergyBlock::machine_status(false), MachineStatus::Off);
}
