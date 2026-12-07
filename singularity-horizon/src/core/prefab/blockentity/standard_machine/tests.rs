//! 从 `standard_machine.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use super::*;

// Java: common/blockentity/producer/mio_icif_extrator_elc.java 的默认值：
//   DEFAULT_CAPACITY = 600，DEFAULT_MAX_RECEIVE = 32，DEFAULT_MAX_EXTRACT = 0，
//   DEFAULT_WORK_TIME = 300，DEFAULT_ENERGY_PER_TICK = 2，CableTier.LV。
const EXTRACTOR: StandardMachineSpec = StandardMachineSpec {
    capacity: 600,
    max_receive: 32,
    max_extract: 0,
    duration: 300,
    energy_per_tick: 2,
    cable_tier: CableTier::Lv,
    network_controlled: true,
};

/// 一台只数数的“机器”：有 `inputs` 份输入，每次操作用掉一份。
struct Counter {
    inputs: u32,
    outputs: u32,
    cost: Option<ProcessCost>,
}

impl Counter {
    fn with(inputs: u32) -> Self {
        Self {
            inputs,
            outputs: 0,
            cost: None,
        }
    }
}

impl StandardWork for Counter {
    fn can_work(&mut self) -> bool {
        self.inputs > 0
    }
    fn finish_operation(&mut self) -> bool {
        self.inputs -= 1;
        self.outputs += 1;
        true
    }
    fn process_cost(&self, spec: &StandardMachineSpec) -> ProcessCost {
        self.cost.unwrap_or(spec.base_cost())
    }
}

fn charged(spec: StandardMachineSpec, energy: i64) -> StandardMachine {
    let mut machine = StandardMachine::new(spec);
    assert_eq!(machine.energy.generate_energy(energy, false), energy);
    machine
}

fn idle(now: i64) -> TickInput {
    TickInput {
        now,
        powered: false,
    }
}

// Java: 构造函数 + 第一次 recalculateUpgradeStats()（没有升级，按源码手算）：
//   timing = (300 tick, 1 次, 2 EU/t)；容量 = bufferWithStorage(600, 0) = 2 × 300 + 600 = 1200；
//   输入速率 = max(32, LV 的额定 32) = 32；是用电器（setAsConsumer）。
#[test]
fn a_new_machine_has_room_for_one_cycle_more() {
    let machine = StandardMachine::new(EXTRACTOR);
    assert_eq!(machine.max_progress(), 300);
    assert_eq!(machine.timing().operations, 1);
    assert_eq!(machine.effective_energy_per_tick(), 2);
    assert_eq!(machine.energy.storage.capacity(), 1200);
    assert_eq!(machine.energy.storage.max_receive(), 32);
    assert_eq!(machine.energy.storage.max_extract(), 0);
    assert!(!machine.energy.is_power_source());
    assert_eq!((machine.progress(), machine.is_working()), (0, false));
    assert_eq!(machine.work_progress(), 0);
}

// Java: tickProduction 的正常路径（按源码手算）：每 tick 扣 2 EU、进度加 1；第 300 个 tick
//   做一次操作，进度回 0，机器仍算在工作（finally 里 `isWorking = true`、`setChanged()`）。
//   一次操作共 600 EU（提取机源码注释："2 EU/t × 300 ticks = 600 EU"）。
//   工作声每 40 个工作 tick 一次（WORK_SOUND_INTERVAL），300 tick 里是第 40、80…280 个，共 7 次。
#[test]
fn one_operation_takes_the_whole_cycle() {
    let mut machine = charged(EXTRACTOR, 1200);
    let mut work = Counter::with(2);
    let mut sounds = 0;
    for tick in 1..=299 {
        let output = machine.tick(&mut work, idle(tick));
        assert_eq!(output.finished, 0);
        assert!(!output.set_changed && !output.completion_cue);
        assert_eq!(output.work_sound, tick % 40 == 0, "tick {tick}");
        sounds += u32::from(output.work_sound);
        assert_eq!(machine.progress(), tick as i32);
        assert!(machine.is_working());
    }
    assert_eq!(sounds, 7);
    assert_eq!(machine.energy.storage.amount(), 1200 - 2 * 299);
    assert_eq!(machine.work_progress(), 99);
    assert_eq!(work.outputs, 0);

    let output = machine.tick(&mut work, idle(300));
    assert_eq!(
        output,
        TickOutput {
            work_sound: false,
            completion_cue: true,
            finished: 1,
            set_changed: true
        }
    );
    assert_eq!((work.inputs, work.outputs), (1, 1));
    assert_eq!((machine.progress(), machine.is_working()), (0, true));
    assert_eq!(machine.energy.storage.amount(), 600);
    // 刚做完的那两个 tick，界面上的进度是满的（getDisplayProgress）。
    assert_eq!(machine.display_progress(300), 300);
    assert_eq!(machine.display_progress(301), 300);
    assert_eq!(machine.display_progress(302), 0);
}

// Java: tickProduction 开头的 `if (!available)`：不能工作时进度清零、停工，
//   只在真的有变化时 setChanged()。
#[test]
fn losing_the_input_clears_the_progress() {
    let mut machine = charged(EXTRACTOR, 1200);
    let mut work = Counter::with(1);
    for tick in 1..=10 {
        machine.tick(&mut work, idle(tick));
    }
    assert_eq!((machine.progress(), machine.is_working()), (10, true));
    work.inputs = 0;
    let output = machine.tick(&mut work, idle(11));
    assert!(output.set_changed);
    assert_eq!((machine.progress(), machine.is_working()), (0, false));
    // 已经停着：不再 setChanged，也不扣电。
    let output = machine.tick(&mut work, idle(12));
    assert_eq!(output, TickOutput::default());
    assert_eq!(machine.energy.storage.amount(), 1200 - 2 * 10);
}

// Java: tickProduction 的 `if (!hasEnoughEnergy())`：配方成立只是没电时进度保留；
//   只在从工作变成停工的那个 tick setChanged()。来电后接着做。
#[test]
fn running_out_of_power_keeps_the_progress() {
    let mut machine = charged(EXTRACTOR, 21);
    let mut work = Counter::with(1);
    for tick in 1..=10 {
        let output = machine.tick(&mut work, idle(tick));
        assert!(!output.set_changed);
    }
    assert_eq!(machine.energy.storage.amount(), 1);
    let output = machine.tick(&mut work, idle(11));
    assert!(output.set_changed);
    assert_eq!((machine.progress(), machine.is_working()), (10, false));
    let output = machine.tick(&mut work, idle(12));
    assert!(!output.set_changed);
    assert_eq!(machine.energy.storage.amount(), 1);

    machine.energy.generate_energy(100, false);
    machine.tick(&mut work, idle(13));
    assert_eq!((machine.progress(), machine.is_working()), (11, true));
}

// Java: tick 里的 `if (!canWorkRedstone()) stopWork()`：有红石信号、或者被能源管理终端远程断开
//   时停工，进度保留，不扣电；信号没了接着做。
#[test]
fn redstone_and_the_remote_switch_pause_the_machine() {
    let mut machine = charged(EXTRACTOR, 1200);
    let mut work = Counter::with(1);
    for tick in 1..=5 {
        machine.tick(&mut work, idle(tick));
    }
    let powered = TickInput {
        now: 6,
        powered: true,
    };
    assert_eq!(machine.tick(&mut work, powered), TickOutput::default());
    assert_eq!((machine.progress(), machine.is_working()), (5, false));
    assert_eq!(machine.energy.storage.amount(), 1190);

    machine.energy.set_remotely_disabled(true);
    machine.tick(&mut work, idle(7));
    assert_eq!((machine.progress(), machine.is_working()), (5, false));
    machine.energy.set_remotely_disabled(false);
    machine.tick(&mut work, idle(8));
    assert_eq!((machine.progress(), machine.is_working()), (6, true));
}

// Java: 工作声计数在停工时清零（`else blockEntity.workSoundTick = 0`）：
//   工作 39 tick、停 1 tick、再工作，要重新数满 40 个 tick 才响。
#[test]
fn the_work_sound_counter_restarts_after_a_pause() {
    let mut machine = charged(EXTRACTOR, 1200);
    let mut work = Counter::with(1);
    for tick in 1..=39 {
        assert!(!machine.tick(&mut work, idle(tick)).work_sound);
    }
    let powered = TickInput {
        now: 40,
        powered: true,
    };
    assert!(!machine.tick(&mut work, powered).work_sound);
    for tick in 41..=79 {
        assert!(
            !machine.tick(&mut work, idle(tick)).work_sound,
            "tick {tick}"
        );
    }
    assert!(machine.tick(&mut work, idle(80)).work_sound);
}

// Java: playCompletionCue()：`now - lastCompleteSound < COMPLETE_SOUND_COOLDOWN (60)` 时不响。
//   一台 10 tick 一次的机器：第 10 tick 响，20…60 不响，第 70 tick 再响。
#[test]
fn the_completion_cue_has_a_cooldown() {
    let fast = StandardMachineSpec {
        duration: 10,
        ..EXTRACTOR
    };
    let mut machine = charged(fast, 600);
    let mut work = Counter::with(100);
    let mut cues = Vec::new();
    for tick in 1..=100 {
        let output = machine.tick(&mut work, idle(tick));
        assert_eq!(output.finished, u32::from(tick % 10 == 0));
        if output.completion_cue {
            cues.push(tick);
        }
    }
    assert_eq!(cues, [10, 70]);
    assert_eq!(work.outputs, 10);
    // 10 次操作 × 10 tick × 2 EU = 200 EU。
    assert_eq!(machine.energy.storage.amount(), 400);
}

// Java: updateProcessingParameters()：开销跟着输入变时重新计时，已有进度按比例换算
//   `min(maxProgress - 1, (long) ((double) progress * maxProgress / previousLength))`。
//   开销用提取机配方的常见值（mio_icif_extrator_elc.costOf 的注释：100 t × 10 EU/t）。
//   容量不跟着变：Java 只在 recalculateUpgradeStats() 里设容量。
#[test]
fn a_recipe_with_its_own_cost_retimes_the_operation() {
    let mut machine = charged(EXTRACTOR, 1200);
    let mut work = Counter::with(5);
    for tick in 1..=150 {
        machine.tick(&mut work, idle(tick));
    }
    assert_eq!(machine.progress(), 150);
    assert_eq!(machine.energy.storage.amount(), 900);

    work.cost = Some(ProcessCost::fixed(100, 10));
    machine.tick(&mut work, idle(151));
    // 150 × 100 / 300 = 50，然后这个 tick 加 1，扣 10 EU。
    assert_eq!(machine.max_progress(), 100);
    assert_eq!(machine.effective_energy_per_tick(), 10);
    assert_eq!(machine.progress(), 51);
    assert_eq!(machine.energy.storage.amount(), 890);
    assert_eq!(machine.energy.storage.capacity(), 1200);

    // 换算结果最多是周期长度减一：进度 299 / 300 换到 100 tick 的周期是 99。
    let mut nearly = charged(EXTRACTOR, 1200);
    let mut work = Counter::with(5);
    for tick in 1..=299 {
        nearly.tick(&mut work, idle(tick));
    }
    work.cost = Some(ProcessCost::fixed(100, 10));
    let output = nearly.tick(&mut work, idle(300));
    // 99 + 1 = 100：这个 tick 就做完了。
    assert_eq!(output.finished, 1);
    assert_eq!(nearly.progress(), 0);
}

// Java: saveAdditional：能量基类的键 + progress（int）、is_working（boolean = byte）、
//   scex_operation_ticks（int，= maxProgress）；scex_oc_throttle 只在不是 100 时写。
#[test]
fn saves_under_the_java_keys() {
    let mut machine = charged(EXTRACTOR, 1200);
    let mut work = Counter::with(1);
    for tick in 1..=7 {
        machine.tick(&mut work, idle(tick));
    }
    let mut tag = Compound::new();
    assert!(machine.differs_from(&tag).unwrap());
    assert!(machine.save(&mut tag).unwrap());
    let expected: Compound = [
        ("energy", Tag::Long(1186)),
        ("scex_energy_fraction", Tag::Long(0)),
        ("cable_tier", Tag::String("lv".into())),
        ("is_power_source", Tag::Byte(0)),
        ("power_output", Tag::Long(0)),
        ("progress", Tag::Int(7)),
        ("is_working", Tag::Byte(1)),
        ("scex_operation_ticks", Tag::Int(300)),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), value))
    .collect();
    assert_eq!(tag, expected);
    assert!(!machine.differs_from(&tag).unwrap());
    assert!(!machine.save(&mut tag).unwrap());

    // 再走一个 tick：只有 energy 和 progress 两个键变。
    machine.tick(&mut work, idle(8));
    assert!(machine.differs_from(&tag).unwrap());
    assert!(machine.save(&mut tag).unwrap());
    assert_eq!(tag.get(&"energy".into()), Some(&Tag::Long(1184)));
    assert_eq!(tag.get(&"progress".into()), Some(&Tag::Int(8)));
    assert_eq!(tag.len(), 8);
}

// Java: loadAdditional 整条继承链：存进去的状态读回来相同；不进存档的字段是新机器的初值。
#[test]
fn a_saved_machine_loads_back() {
    let mut machine = charged(EXTRACTOR, 1000);
    let mut work = Counter::with(1);
    for tick in 1..=123 {
        machine.tick(&mut work, idle(tick));
    }
    machine
        .energy
        .set_load_priority(crate::core::api::energy::grid::LoadPriority::Critical);
    let mut tag = Compound::new();
    machine.save(&mut tag).unwrap();

    let mut loaded = StandardMachine::new(EXTRACTOR);
    loaded.load(&tag).unwrap();
    assert_eq!(loaded.progress(), 123);
    assert!(loaded.is_working());
    assert_eq!(loaded.energy.storage.amount(), 1000 - 2 * 123);
    assert_eq!(loaded.energy.storage.capacity(), 1200);
    assert_eq!(
        loaded.energy.load_priority(),
        crate::core::api::energy::grid::LoadPriority::Critical
    );
    // 读回来的机器再存一次，和原来的存档相同。
    assert!(!loaded.differs_from(&tag).unwrap());
    // 接着做：还要 177 个 tick。
    for tick in 124..=299 {
        assert_eq!(loaded.tick(&mut work, idle(tick)).finished, 0);
    }
    assert_eq!(loaded.tick(&mut work, idle(300)).finished, 1);
}

// Java: restoreTaggedProgress：有 scex_operation_ticks（int）的存档，进度按
//   `max(0, progress) * maxProgress / max(1, savedDuration)` 换算，最多 maxProgress - 1；
//   没有这个键的旧存档进度原样用。scex_oc_throttle 夹到 0..=100，没有就是 100。
#[test]
fn saved_progress_is_rescaled_to_the_current_cycle() {
    let saved = |entries: &[(&str, Tag)]| -> Compound {
        entries
            .iter()
            .map(|(key, value)| ((*key).into(), value.clone()))
            .collect()
    };
    let load = |tag: &Compound| {
        let mut machine = StandardMachine::new(EXTRACTOR);
        machine.load(tag).unwrap();
        machine
    };
    // 进度 50 属于 100 tick 的周期 → 300 tick 的周期里是 150。
    let scaled = load(&saved(&[
        ("progress", Tag::Int(50)),
        ("scex_operation_ticks", Tag::Int(100)),
    ]));
    assert_eq!(scaled.progress(), 150);
    // 换算结果最多 299。
    let capped = load(&saved(&[
        ("progress", Tag::Int(100)),
        ("scex_operation_ticks", Tag::Int(100)),
    ]));
    assert_eq!(capped.progress(), 299);
    // 负的进度按 0，周期长度小于 1 按 1。
    let negative = load(&saved(&[
        ("progress", Tag::Int(-5)),
        ("scex_operation_ticks", Tag::Int(0)),
    ]));
    assert_eq!(negative.progress(), 0);
    // 没有 scex_operation_ticks（或者不是 int）：进度原样。
    let legacy = load(&saved(&[("progress", Tag::Int(250))]));
    assert_eq!(legacy.progress(), 250);
    let wrong_type = load(&saved(&[
        ("progress", Tag::Int(250)),
        ("scex_operation_ticks", Tag::Long(100)),
    ]));
    assert_eq!(wrong_type.progress(), 250);

    let mut tag = Compound::new();
    load(&saved(&[("scex_oc_throttle", Tag::Int(250))]))
        .save(&mut tag)
        .unwrap();
    assert!(!tag.contains_key(&"scex_oc_throttle".into()));
    load(&saved(&[("scex_oc_throttle", Tag::Int(40))]))
        .save(&mut tag)
        .unwrap();
    assert_eq!(tag.get(&"scex_oc_throttle".into()), Some(&Tag::Int(40)));
    load(&saved(&[("scex_oc_throttle", Tag::Int(-3))]))
        .save(&mut tag)
        .unwrap();
    assert_eq!(tag.get(&"scex_oc_throttle".into()), Some(&Tag::Int(0)));
}

// Java: AbstractProcessingMachineBlockEntity.loadAdditional 末尾：存档里的余额超过现在的容量时
//   原样保留（机器先把它用掉，降到容量以下之前不再收电）；energy 是任何数值标签都认。
// Java GameTest: Round111294GameTests.shrunkBufferKeepsItsEnergy
#[test]
fn a_save_above_the_buffer_keeps_its_energy() {
    let mut tag = Compound::new();
    tag.insert("energy".into(), Tag::Long(5000));
    let mut machine = StandardMachine::new(EXTRACTOR);
    machine.load(&tag).unwrap();
    assert_eq!(machine.energy.storage.amount(), 5000);
    assert_eq!(machine.energy.storage.capacity(), 1200);
    assert_eq!(machine.energy.storage.receive(32, true), 0);

    // 加工机的读法认 short（能量基类只认 long 和 int）。
    let mut tag = Compound::new();
    tag.insert("energy".into(), Tag::Short(77));
    let mut machine = StandardMachine::new(EXTRACTOR);
    machine.load(&tag).unwrap();
    assert_eq!(machine.energy.storage.amount(), 77);
}

// Java: getUpdateTag 整条继承链：能量的 5 个键 + progress、is_working、scex_operation_ticks。
#[test]
fn the_update_tag_adds_the_progress() {
    let mut machine = charged(EXTRACTOR, 100);
    let mut work = Counter::with(1);
    machine.tick(&mut work, idle(1));
    let mut tag = Compound::new();
    machine.write_update_tag(&mut tag).unwrap();
    let keys: Vec<String> = tag.keys().map(|key| key.to_string_lossy()).collect();
    assert_eq!(
        keys,
        [
            "cable_tier",
            "energy",
            "is_power_source",
            "is_working",
            "power_output",
            "progress",
            "scex_energy_fraction",
            "scex_operation_ticks"
        ]
    );
    assert_eq!(tag.get(&"progress".into()), Some(&Tag::Int(1)));
    assert_eq!(tag.get(&"is_working".into()), Some(&Tag::Byte(1)));
    assert_eq!(
        tag.get(&"scex_operation_ticks".into()),
        Some(&Tag::Int(300))
    );
}

// Java: AbstractProcessingMachineBlockEntity.machineStatus()（按源码逐个分支）。
// Java GameTest: Round24GameTests.processingMachineLampFollowsItsState 用到这些状态
//   （这里的期望来自源码，没有逐条对照那个测试的断言）。
#[test]
fn the_lamp_follows_the_machine() {
    let empty = StandardMachine::new(EXTRACTOR);
    // 空着、没电：熄灭。空着、有电：红。
    assert_eq!(
        empty.machine_status(false, false, true, false),
        MachineStatus::Off
    );
    let powered_up = charged(EXTRACTOR, 100);
    assert_eq!(
        powered_up.machine_status(false, false, true, false),
        MachineStatus::Blocked
    );
    // 有输入、电不够一个 tick（2 EU）：琥珀色。
    let starving = charged(EXTRACTOR, 1);
    assert_eq!(
        starving.machine_status(false, false, true, true),
        MachineStatus::NoPower
    );
    // 有输入有电却没在工作（输出满、没配方）：红。
    assert_eq!(
        powered_up.machine_status(false, false, true, true),
        MachineStatus::Blocked
    );
    // 没有输入槽的机器按“有输入”算。
    assert_eq!(
        empty.machine_status(false, false, false, false),
        MachineStatus::NoPower
    );
    // 红石停掉：红。方块状态的运行标志或 isWorking：绿（先于红石判断）。
    assert_eq!(
        powered_up.machine_status(false, true, true, true),
        MachineStatus::Blocked
    );
    assert_eq!(
        empty.machine_status(true, true, true, false),
        MachineStatus::Running
    );
    let mut working = charged(EXTRACTOR, 100);
    working.tick(&mut Counter::with(1), idle(1));
    assert_eq!(
        working.machine_status(false, false, true, true),
        MachineStatus::Running
    );
}
