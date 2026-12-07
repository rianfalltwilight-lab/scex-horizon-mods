//! 独立变压器状态的测试。期望值的来源写在每条测试上。

use mod_api::{Compound, Tag};

use super::*;
use crate::core::platform::energy::independent::consts::INITIAL_MODE;
use crate::core::platform::nbt;

/// `Direction.WEST.ordinal()` / `Direction.EAST.ordinal()`
const WEST: u8 = 4;
const EAST: u8 = 5;
/// HV/EV 变压器低压侧的包。
// Java: common/energy/BuiltinIndependentSubstitutions.java
//       `registerTransformer("mio_icif:wiring/transformer_hv_ev", "mio_icif:transformer_hv_ev", 512)`
const HV: i64 = 512;

fn compound(entries: impl IntoIterator<Item = (&'static str, Tag)>) -> Compound {
    entries
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
}

fn double(value: f64) -> Tag {
    Tag::Double(value.to_bits())
}

fn hv() -> IndependentTransformer {
    IndependentTransformer::new(HV, INITIAL_MODE).unwrap()
}

fn amount(value: f64) -> EnergyAmount {
    EnergyAmount::from_double(value).unwrap()
}

/// Java 的 `saveWithoutMetadata` → `loadWithComponents`：存进一个新的 compound 再读回来。
fn reload(transformer: &mut IndependentTransformer) {
    let mut tag = Compound::new();
    transformer.write(&mut tag);
    transformer.load(&tag);
}

// Java GameTest: EnergyEngineAuditGameTests.characterizeBoostThroughputAndPacketAllocation（legacyFractionAudit）
//   旧存档 `buffer_long = 100`、`buffer_fraction = 0.75`、`mode = 0`：
//   `snapshot(true).energy().exactAmount().equals(EnergyAmount.fromDouble(100.75))`（"Legacy transformer
//   fraction was lost"），存了再读还是它（"Transformer fraction changed on second save/load"）；
//   小数取 {0, 0.125, 0.75, nextDown(1.0), -0.5, NaN, +Inf} 时期望 `100 + (有限且在 [0, 1) 里 ? 小数 : 0)`，
//   存了再读不变。
#[test]
fn a_legacy_fraction_survives_loading_and_saving() {
    let mut transformer = hv();
    let legacy = |fraction: f64| {
        compound([
            ("buffer_long", Tag::Long(100)),
            ("buffer_fraction", double(fraction)),
            ("mode", Tag::Int(0)),
        ])
    };
    transformer.load(&legacy(0.75));
    assert_eq!(transformer.balance(), Some(amount(100.75)));
    reload(&mut transformer);
    assert_eq!(transformer.balance(), Some(amount(100.75)));

    let next_down = f64::from_bits(1.0f64.to_bits() - 1);
    for fraction in [0.0, 0.125, 0.75, next_down, -0.5, f64::NAN, f64::INFINITY] {
        transformer.load(&legacy(fraction));
        let valid = fraction.is_finite() && (0.0..1.0).contains(&fraction);
        let part = if valid {
            amount(fraction)
        } else {
            EnergyAmount::ZERO
        };
        let expected = EnergyAmount::of(100).unwrap().try_add(part).unwrap();
        assert_eq!(transformer.balance(), Some(expected), "fraction {fraction}");
        reload(&mut transformer);
        assert_eq!(transformer.balance(), Some(expected), "reload {fraction}");
    }
}

// Java GameTest: EnergyEngineRegressionGameTests.transformerOffThreadSaveAndReadMatchActiveCellBalance
//   读入 `buffer = whole(123.75)`、`scex_energy_fraction = fraction(123.75)`、`mode = 0`，缓冲再记入 50.5；
//   存档 `getDouble("buffer") == (double) expected.whole()`、`getLong("scex_energy_fraction") ==
//   expected.fraction()`、`getInt("mode") == 0`；`storedEnergy() == (double) expected.whole()`。
#[test]
fn the_saved_buffer_is_the_whole_and_fraction_of_the_balance() {
    let initial = amount(123.75);
    let mut transformer = hv();
    transformer.load(&compound([
        ("buffer", double(initial.whole() as f64)),
        ("scex_energy_fraction", Tag::Long(initial.fraction())),
        ("mode", Tag::Int(0)),
    ]));
    assert_eq!(transformer.balance(), Some(initial));
    let expected = initial.try_add(amount(50.5)).unwrap();
    transformer.set_balance(expected);

    let mut saved = Compound::new();
    assert!(transformer.write(&mut saved));
    assert_eq!(saved.get(&"buffer".into()), Some(&double(174.0)));
    assert_eq!(
        nbt::get_long(&saved, "scex_energy_fraction"),
        expected.fraction()
    );
    assert_eq!(saved.get(&"mode".into()), Some(&Tag::Int(0)));
    assert_eq!(transformer.stored_energy(), expected.whole() as f64);
    // 写过一次之后没有不同；再写不改任何键。
    assert!(!transformer.differs_from(&saved) && !transformer.write(&mut saved));
}

// Java GameTest: FairGridGameTests.stepDownPassesFourLowPacketsPerTick（朝西的 HV/EV 变压器、模式 1：
//   西边朝东的 MFSU 从高压侧送进来，东边的 MFE 每 tick 收 4 × 512 = 2048）和
//   stepUpRelaysWithoutPacketBursts（朝东、模式 0：西边的 MFE 从低压侧送进来，东边的 EESU 每 tick 收 512）。
// Java: IndependentSiEnergy.ports “high: the facing side only. low: the other five sides”、
//   `input = stepUp ? low : high`、包 `limits.outputPacket()` × `limits.outputPackets()`、可以不满一包；
//   ratedInput：`outputPacket * outputPackets`；isStorage：变压器不是储能。
#[test]
fn faces_and_packets_follow_the_facing_and_the_direction() {
    let mut down = hv();
    assert_eq!(down.saved_mode(), 1);
    let spec = down.port_spec(WEST, false).unwrap();
    assert_eq!((spec.inputs, spec.outputs), (1 << WEST, 63 ^ (1 << WEST)));
    assert_eq!(
        (spec.policy.packet_size(), spec.policy.packet_count()),
        (512, 4)
    );
    assert!(spec.policy.partial_packets() && !spec.storage && !spec.dispatchable);
    assert_eq!(
        (spec.capacity, spec.max_receive, spec.tier),
        (4096, 2048, 1)
    );

    down.set_saved_mode(0);
    let spec = down.port_spec(EAST, false).unwrap();
    assert_eq!((spec.inputs, spec.outputs), (63 ^ (1 << EAST), 1 << EAST));
    assert_eq!(
        (spec.policy.packet_size(), spec.policy.packet_count()),
        (2048, 1)
    );
    assert_eq!((spec.capacity, spec.max_receive), (4096, 2048));
    // Java: `lowPacket()`、`highPacket()` = 低压 × 4、`bufferCapacity()` = 低压 × 8。
    assert_eq!(
        (
            down.low_packet(),
            down.high_packet(),
            down.buffer_capacity()
        ),
        (512, 2048, 4096.0)
    );
}

// Java: IndependentSiEnergy.interact（`Math.floorMod(savedMode + 1, 3)`，越界的存档模式也拉回 [0, 3)）、
//   `stepUpNow()`（模式 0，或者模式 2 且有红石信号）、`routingSignature()` = `savedMode * 2 + (stepUpNow ? 1 : 0)`、
//   `validMode()`（0..=2）。数字按这几条手算。
// Java GameTest: Round28GameTests.wrenchPickUpKeepsTheTransformerMode 断言重新放下后 `savedMode == 2`
//   （按 docs/gametests.md 的摘要；这条 GameTest 的原文这次没读，这里只验模式经存档往返不变）。
#[test]
fn modes_cycle_and_sign_the_routing() {
    let mut transformer = hv();
    assert_eq!(transformer.routing_signature(false), 2);
    assert!(!transformer.step_up_now(true));
    assert_eq!(transformer.cycle_mode(), 2);
    assert_eq!(
        (
            transformer.routing_signature(false),
            transformer.routing_signature(true)
        ),
        (4, 5)
    );
    assert!(transformer.step_up_now(true) && !transformer.step_up_now(false));
    reload(&mut transformer);
    assert_eq!(transformer.saved_mode(), 2);
    assert_eq!(transformer.cycle_mode(), 0);
    assert_eq!(transformer.routing_signature(false), 1);
    assert_eq!(transformer.cycle_mode(), 1);
    assert_eq!(mode_name(0), ("step_up", "Step-Up Mode"));
    assert_eq!(mode_name(2), ("redstone_control", "Redstone Control"));

    transformer.load(&compound([("mode", Tag::Int(-5))]));
    assert!(!transformer.valid_mode() && transformer.port_spec(EAST, false).is_none());
    // floorMod(-5 + 1, 3) == 2
    assert_eq!(transformer.cycle_mode(), 2);
    assert!(transformer.valid_mode());
}

// Java: refreshMode：`changed = modeObserved && observedStepUp != stepUp`。读档后的第一次只记下，
//   之后红石信号翻转才算变化；存档的 `active` 是上次观察到的升压标志，旧键 `redstone_signal` 也认。
#[test]
fn a_mode_change_is_reported_once_per_flip() {
    let mut transformer = hv();
    transformer.set_saved_mode(2);
    assert!(!transformer.refresh_mode(true));
    assert!(transformer.observed_step_up());
    assert!(!transformer.refresh_mode(true));
    assert!(transformer.refresh_mode(false));
    assert!(!transformer.refresh_mode(false));
    assert!(transformer.refresh_mode(true));
    let tag = transformer.update_tag();
    assert_eq!(tag.len(), 2);
    assert_eq!(tag.get(&"active".into()), Some(&Tag::Byte(1)));
    assert_eq!(tag.get(&"mode".into()), Some(&Tag::Int(2)));

    let mut loaded = hv();
    loaded.load(&compound([("redstone_signal", Tag::Byte(1))]));
    assert!(loaded.observed_step_up());
    // 没有 `mode` 键时保留构造时的模式。Java: `if (tag.contains("mode")) savedMode = tag.getInt("mode")`
    assert_eq!(loaded.saved_mode(), 1);
    // 读档后的第一次观察不算变化，即使方向和存档里记的不一样。
    assert!(!loaded.refresh_mode(false));
    assert!(!loaded.observed_step_up());
}

// Java: snapshot()：`!Double.isFinite(savedBuffer) || savedBuffer < 0 || savedBuffer > 2^53` 时不报价
//   （“Unsupported numeric saves are preserved, not truncated into an energy quote”）；
//   非整数的 `buffer` 用 `EnergyAmount.fromDouble`；范围外的小数键当成 0；构造函数拒绝非法的等级。
#[test]
fn unsupported_buffers_are_kept_and_not_quoted() {
    let mut transformer = hv();
    for buffer in [f64::NAN, f64::INFINITY, -1.0, 9_007_199_254_740_994.0] {
        transformer.load(&compound([("buffer", double(buffer))]));
        assert_eq!(transformer.balance(), None, "{buffer}");
        assert!(transformer.port_spec(EAST, false).is_none());
        assert!(transformer.materialize().is_none());
        let mut saved = Compound::new();
        transformer.write(&mut saved);
        assert_eq!(saved.get(&"buffer".into()), Some(&double(buffer)));
    }
    transformer.load(&compound([
        ("buffer", double(100.75)),
        ("scex_energy_fraction", Tag::Long(7)),
    ]));
    assert_eq!(transformer.materialize(), Some(amount(100.75)));
    transformer.load(&compound([
        ("buffer", double(8.0)),
        ("scex_energy_fraction", Tag::Long(-3)),
    ]));
    assert_eq!(transformer.balance(), EnergyAmount::of(8).ok());
    assert!(IndependentTransformer::new(0, 1).is_err());
}
