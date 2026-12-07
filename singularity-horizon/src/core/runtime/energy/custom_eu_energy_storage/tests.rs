//! 从 `custom_eu_energy_storage.rs` 拆出来的测试（每个文件不超过 600 行），内容没有变。

use mod_api::{Compound, Tag};

use crate::core::runtime::energy::fe_ledger;

use super::*;

fn eu(whole: i64) -> EnergyAmount {
    EnergyAmount::of(whole).unwrap()
}

fn compound(entries: impl IntoIterator<Item = (&'static str, Tag)>) -> Compound {
    entries
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
}

// 性能要求：一个缓存行以内的值，进出电不分配。
#[test]
fn fits_in_a_cache_line() {
    assert!(std::mem::size_of::<CustomEuEnergyStorage>() <= 64);
}

// Java: CustomEUEnergyStorage 构造函数：余额 0，不是电源，输出开着，不归电网管。
// Java GameTest: Round1144GameTests.ledgerSharesOneInputBudget 用的
//   `new CustomEUEnergyStorage(10_000, 100, 100, CableTier.LV)`。
#[test]
fn a_new_storage_is_empty_with_the_given_limits() {
    let storage = CustomEuEnergyStorage::new(10_000, 100, 100, CableTier::Lv);
    assert_eq!(storage.amount(), 0);
    assert_eq!(storage.exact_amount(), EnergyAmount::ZERO);
    assert_eq!(storage.capacity(), 10_000);
    assert_eq!(storage.max_receive(), 100);
    assert_eq!(storage.max_extract(), 100);
    assert_eq!(storage.cable_tier(), CableTier::Lv);
    assert_eq!(storage.power_rating(), 32);
    assert!(!storage.is_power_source());
    assert_eq!(storage.power_output(), 0);
    assert!(storage.is_output_enabled());
    assert!(!storage.network_controlled());
    assert!(storage.can_receive() && storage.can_extract());
    // Java: 三个参数的构造函数 `this(capacity, maxTransfer, maxTransfer, cableTier)`。
    assert_eq!(
        CustomEuEnergyStorage::with_max_transfer(10_000, 100, CableTier::Lv),
        storage
    );
}

// Java: receive = min(scexWholeRoom(), min(this.maxReceive, maxReceive))，simulate 不改余额；
//   请求量 <= 0 时为 0。按源码手算：容量 1024、每次最多收 32（InheritedSink 的参数）。
#[test]
fn receive_is_limited_by_rate_and_room() {
    let mut sink = CustomEuEnergyStorage::new(1024, 32, 0, CableTier::Lv);
    assert_eq!(sink.receive(100, true), 32);
    assert_eq!(sink.amount(), 0);
    assert_eq!(sink.receive(100, false), 32);
    assert_eq!(sink.receive(10, false), 10);
    assert_eq!(sink.amount(), 42);
    assert_eq!(sink.receive(0, false), 0);
    assert_eq!(sink.receive(-5, false), 0);
    // 只剩 8 EU 的空间。
    sink.set_energy(1016).unwrap();
    assert_eq!(sink.receive(32, false), 8);
    assert_eq!(sink.receive(32, false), 0);
    assert_eq!(sink.amount(), 1024);
    // Java: canReceive() = maxReceive > 0；canExtract() = maxExtract > 0。
    assert!(sink.can_receive() && !sink.can_extract());
    assert_eq!(sink.extract(32, false), 0);
}

// Java: extract = min(energy, min(this.maxExtract, maxExtract))；outputEnabled 为 false 时为 0。
//   按源码手算：容量 1024、每次最多送 32（InheritedSource 的参数）。
#[test]
fn extract_is_limited_by_rate_balance_and_the_output_switch() {
    let mut source = CustomEuEnergyStorage::new(1024, 0, 32, CableTier::Lv);
    source.set_energy(40).unwrap();
    assert_eq!(source.extract(100, true), 32);
    assert_eq!(source.amount(), 40);
    assert_eq!(source.extract(100, false), 32);
    assert_eq!(source.extract(100, false), 8);
    assert_eq!(source.extract(100, false), 0);
    assert_eq!(source.extract(-1, false), 0);

    source.set_energy(40).unwrap();
    source.set_output_enabled(false);
    assert!(!source.is_output_enabled());
    assert_eq!(source.extract(32, false), 0);
    // Java: consumeEnergyInternal 不看 outputEnabled，也不看 maxExtract。
    assert_eq!(source.consume_energy_internal(40, false), 40);
}

// Java: extractPowerForConsumer：`if (!isPowerSource) return 0; return extract(amount, simulate);`
//   getPowerOutput：`isPowerSource ? powerOutput : 0`。
#[test]
fn only_a_power_source_feeds_consumers() {
    let mut storage = CustomEuEnergyStorage::new(1024, 0, 32, CableTier::Lv);
    storage.set_energy(100).unwrap();
    assert_eq!(storage.extract_power_for_consumer(32, false), 0);
    storage.set_as_power_source(16);
    assert!(storage.is_power_source());
    assert_eq!(storage.power_output(), 16);
    assert_eq!(storage.extract_power_for_consumer(32, false), 32);
    assert_eq!(storage.amount(), 68);
}

// Java: consumeEnergyInternal = min(energy, amount)；generateEnergyInternal = min(scexWholeRoom(), amount)；
//   两者都不受 maxExtract / maxReceive 限制（这里都是 0）。按源码手算。
// Java GameTest: EnergyMeterGameTests（`consumeEnergyInternal(1024, false)`）。
#[test]
fn internal_use_and_generation_ignore_the_transfer_rates() {
    let mut storage = CustomEuEnergyStorage::new(1000, 0, 0, CableTier::Lv);
    assert_eq!(storage.generate_energy_internal(300, true), 300);
    assert_eq!(storage.amount(), 0);
    assert_eq!(storage.generate_energy_internal(300, false), 300);
    assert_eq!(storage.generate_energy_internal(900, false), 700);
    assert_eq!(storage.amount(), 1000);
    assert_eq!(storage.consume_energy_internal(1024, true), 1000);
    assert_eq!(storage.consume_energy_internal(1024, false), 1000);
    assert_eq!(storage.amount(), 0);
    assert_eq!(storage.consume_energy_internal(0, false), 0);
    assert_eq!(storage.generate_energy_internal(-1, false), 0);
}

// Java: setEnergy：`Math.max(0, scexNetworkControlled ? energy : Math.min(capacity, energy))`。
//   不归电网管的夹到容量；归电网管的不夹；负数是 0。按源码手算。
#[test]
fn set_energy_clamps_only_storages_outside_the_network() {
    let mut local = CustomEuEnergyStorage::new(1000, 32, 32, CableTier::Lv);
    local.set_energy(2500).unwrap();
    assert_eq!(local.amount(), 1000);
    local.set_energy(-7).unwrap();
    assert_eq!(local.amount(), 0);

    let mut owned = CustomEuEnergyStorage::new(1000, 32, 32, CableTier::Lv);
    owned.set_network_controlled(true).unwrap();
    owned.set_energy(2500).unwrap();
    assert_eq!(owned.amount(), 2500);
    owned.set_energy(-7).unwrap();
    assert_eq!(owned.amount(), 0);
}

// Java: setCapacity 的注释：容量变小不删掉已有的 EU（和 IC2 一样），机器可以暂时 energy > capacity。
//   这时 scexWholeRoom() 是 0，不再收电，但电还能用。
#[test]
fn shrinking_the_capacity_keeps_the_energy() {
    let mut storage = CustomEuEnergyStorage::new(10_000, 100, 100, CableTier::Lv);
    storage.set_energy(9_000).unwrap();
    storage.set_capacity(4_000);
    assert_eq!(storage.amount(), 9_000);
    assert_eq!(storage.capacity(), 4_000);
    assert_eq!(storage.receive(100, false), 0);
    assert_eq!(storage.generate_energy_internal(100, false), 0);
    assert_eq!(storage.consume_energy_internal(6_000, false), 6_000);
    assert_eq!(storage.receive(100, false), 100);
    // Java: `this.capacity = Math.max(0, capacity)`；setMaxReceive / setMaxExtract 同样夹到 0。
    storage.set_capacity(-1);
    assert_eq!(storage.capacity(), 0);
    storage.set_max_receive(-1);
    storage.set_max_extract(-1);
    assert_eq!((storage.max_receive(), storage.max_extract()), (0, 0));
}

// Java GameTest: Round111294GameTests.shrunkBufferKeepsItsEnergy
//   存档里的 energy = 容量 × 1000 + 7：`storage.getAmount() == saved`、容量还是原来的、
//   `storage.receive(1_000_000L, true) == 0`。
#[test]
fn a_save_above_the_buffer_keeps_its_energy_and_takes_no_more() {
    let capacity = 1_000;
    let saved = capacity * 1000 + 7;
    let mut storage = CustomEuEnergyStorage::new(capacity, 32, 0, CableTier::Lv);
    let tag = compound([("energy", Tag::Long(saved))]);
    storage.load_balance_keeping_excess(&tag).unwrap();
    assert_eq!(storage.amount(), saved);
    assert_eq!(storage.capacity(), capacity);
    assert_eq!(storage.receive(1_000_000, true), 0);
    // 不超过容量时就是普通的 setEnergy。
    storage
        .load_balance_keeping_excess(&compound([("energy", Tag::Int(500))]))
        .unwrap();
    assert_eq!(storage.amount(), 500);
}

// Java: getEnergyStored = (int) Math.min(energy, Integer.MAX_VALUE)；getMaxEnergyStored 同理。
#[test]
fn the_int_view_saturates() {
    let mut storage = CustomEuEnergyStorage::new(i64::MAX, 0, 0, CableTier::Max);
    storage.set_energy(5_000_000_000).unwrap();
    assert_eq!(storage.energy_stored(), i32::MAX);
    assert_eq!(storage.max_energy_stored(), i32::MAX);
    storage.set_energy(1234).unwrap();
    assert_eq!(storage.energy_stored(), 1234);
}

// Java: canConnect(tier) = `cableTier.powerRating <= this.cableTier.powerRating`；
//   IEUEnergyStorage.canConnect(String) 按名字查，不认识的名字是 false。
#[test]
fn connects_to_cables_up_to_its_own_tier() {
    let storage = CustomEuEnergyStorage::new(10_000, 128, 128, CableTier::Mv);
    assert!(storage.can_connect(CableTier::Lv));
    assert!(storage.can_connect(CableTier::Mv));
    assert!(!storage.can_connect(CableTier::Hv));
    assert!(!storage.can_connect(CableTier::Unlimited));
    assert!(storage.can_connect_name("lv"));
    assert!(storage.can_connect_name("mv"));
    assert!(!storage.can_connect_name("hv"));
    assert!(!storage.can_connect_name("LV"));
    assert!(!storage.can_connect_name("copper"));
    // Java: isOverloaded(gridPower) = `gridPower > getPowerRating()`
    assert!(!storage.is_overloaded(128));
    assert!(storage.is_overloaded(129));
}

// Java: calculateExplosionPower = (float) Math.min(powerRating / 1024.0, 2.0 + tierIndex * 0.5)。
//   手算：LV min(32/1024, 2.0) = 0.03125；HV min(0.5, 3.0) = 0.5；EV min(2.0, 3.5) = 2.0；
//   IV min(8.0, 4.0) = 4.0；MAX min(2097151.99…, 8.5) = 8.5。
#[test]
fn explosion_power_follows_the_java_formula() {
    let power = |tier| CustomEuEnergyStorage::new(0, 0, 0, tier).explosion_power();
    assert_eq!(power(CableTier::Lv), 0.03125);
    assert_eq!(power(CableTier::Hv), 0.5);
    assert_eq!(power(CableTier::Ev), 2.0);
    assert_eq!(power(CableTier::Iv), 4.0);
    assert_eq!(power(CableTier::Max), 8.5);
}

// Java: 整数接口都走 scexSetWholePreservingFraction：小数部分不变。
//   scexWholeRoom() = roomBelow(capacity).whole()：余额 10.5、容量 32 时还能放 21 个整数 EU。
#[test]
fn whole_eu_operations_keep_the_fraction() {
    let mut storage = CustomEuEnergyStorage::new(32, 100, 100, CableTier::Lv);
    storage.set_energy(10).unwrap();
    storage.load_fraction(EnergyAmount::UNITS / 2).unwrap();
    assert_eq!(
        storage.exact_amount(),
        EnergyAmount::from_double(10.5).unwrap()
    );
    assert_eq!(storage.receive(100, false), 21);
    assert_eq!(
        storage.exact_amount(),
        EnergyAmount::from_double(31.5).unwrap()
    );
    assert_eq!(storage.receive(100, false), 0);
    assert_eq!(storage.extract(31, false), 31);
    assert_eq!(
        storage.exact_amount(),
        EnergyAmount::from_double(0.5).unwrap()
    );
    assert_eq!(storage.amount(), 0);
    // Java: setEnergy 用 `EnergyAmount.of(updated)`：小数部分清零。
    storage.set_energy(5).unwrap();
    assert_eq!(storage.exact_amount(), eu(5));
}

// Java: scexLoadFraction：`fraction >= 0 && fraction < EnergyAmount.UNITS ? fraction : 0`
//   （“malformed fractional tags cannot create EU”）。
#[test]
fn malformed_fractions_load_as_zero() {
    let mut storage = CustomEuEnergyStorage::new(100, 0, 0, CableTier::Lv);
    storage.set_energy(7).unwrap();
    storage.load_fraction(123).unwrap();
    assert_eq!(storage.saved_fraction(), Ok(123));
    storage.load_fraction(-1).unwrap();
    assert_eq!(storage.saved_fraction(), Ok(0));
    storage.load_fraction(EnergyAmount::UNITS).unwrap();
    assert_eq!(storage.saved_fraction(), Ok(0));
    assert_eq!(storage.amount(), 7);
}

// Java: scexGenerateEnergy / scexConsumeEnergy：不归电网管时抛 IllegalStateException；
//   generated = amount.min(roomBelow(capacity))，paid = amount.min(balance)。按源码手算。
#[test]
fn exact_generation_and_consumption_need_network_ownership() {
    let mut storage = CustomEuEnergyStorage::new(2, 0, 0, CableTier::Lv);
    let half = EnergyAmount::from_double(0.5).unwrap();
    assert_eq!(
        storage.generate_energy_exact(half, false),
        Err(EuStorageError::NotNetworkControlled)
    );
    assert_eq!(
        storage.consume_energy_exact(half, false),
        Err(EuStorageError::NotNetworkControlled)
    );
    storage.set_network_controlled(true).unwrap();
    assert_eq!(storage.generate_energy_exact(half, true), Ok(half));
    assert_eq!(storage.exact_amount(), EnergyAmount::ZERO);
    assert_eq!(storage.generate_energy_exact(half, false), Ok(half));
    // 容量 2，已有 0.5：再发 5 只能存下 1.5。
    let rest = EnergyAmount::from_double(1.5).unwrap();
    assert_eq!(storage.generate_energy_exact(eu(5), false), Ok(rest));
    assert_eq!(storage.exact_amount(), eu(2));
    assert_eq!(storage.consume_energy_exact(half, false), Ok(half));
    assert_eq!(storage.consume_energy_exact(eu(5), false), Ok(rest));
    assert_eq!(storage.exact_amount(), EnergyAmount::ZERO);
}

// Java: scexTransferFe 用 FeLedger.eu（4 FE = 1 EU）精确加减；扣成负数抛 "Negative EU result"，
//   负的 FE 抛 "Negative FE"。
// Java GameTest: CoreGameTests.mixedInputSimulationPersistenceAndRemoval：32 EU 再收 1 FE，
//   `scex_energy_fraction > 0`，FE 读数 129（= 32.25 EU）。
#[test]
fn fe_transfers_are_exact_quarters() {
    let mut storage = CustomEuEnergyStorage::new(1024, 32, 32, CableTier::Lv);
    storage.set_network_controlled(true).unwrap();
    storage.set_energy(32).unwrap();
    storage.transfer_fe(1, true).unwrap();
    assert_eq!(storage.amount(), 32);
    assert_eq!(storage.saved_fraction(), Ok(EnergyAmount::UNITS / 4));
    assert_eq!(fe_ledger::fe(storage.exact_amount()), 129);
    storage.transfer_fe(129, false).unwrap();
    assert_eq!(storage.exact_amount(), EnergyAmount::ZERO);
    assert_eq!(
        storage.transfer_fe(1, false),
        Err(EuStorageError::Amount(EnergyAmountError::NegativeResult))
    );
    assert_eq!(
        storage.transfer_fe(-1, true),
        Err(EuStorageError::NegativeFe)
    );
}

// Java: InternalPaymentLedger：reserve 只在余额够时成功（`available < amount` 返回 null）；
//   托管期间 getCapacity() = capacity - reserved；commit 花掉，cancel 全额退回。
//   按源码手算：容量 1000，余额 600，托管 200。
#[test]
fn escrow_holds_capacity_until_it_is_settled() {
    let mut storage = CustomEuEnergyStorage::new(1000, 1000, 1000, CableTier::Lv);
    storage.set_energy(600).unwrap();
    assert_eq!(
        storage.reserve_internal(0),
        Err(EuStorageError::NonPositivePayment)
    );
    assert_eq!(storage.reserve_internal(601), Ok(None));

    let payment = storage.reserve_internal(200).unwrap().unwrap();
    assert_eq!(payment.amount(), 200);
    assert_eq!(storage.amount(), 400);
    assert_eq!(storage.reserved(), 200);
    // “Escrow still occupies capacity; reentrant input cannot steal its refund room.”
    assert_eq!(storage.capacity(), 800);
    assert_eq!(storage.receive(1000, false), 400);
    assert_eq!(storage.amount(), 800);

    // 托管期间不能直接设余额、存档、读小数、改归属（Java 抛 IllegalStateException）。
    assert_eq!(
        storage.set_energy(0),
        Err(EuStorageError::PendingPayment(
            GuardedOperation::AbsoluteBalanceReplacement
        ))
    );
    assert_eq!(
        storage.saved_fraction(),
        Err(EuStorageError::PendingPayment(GuardedOperation::Save))
    );
    assert_eq!(
        storage.load_fraction(0),
        Err(EuStorageError::PendingPayment(
            GuardedOperation::FractionLoad
        ))
    );
    assert_eq!(
        storage.set_network_controlled(true),
        Err(EuStorageError::PendingPayment(
            GuardedOperation::OwnershipChange
        ))
    );
    assert_eq!(
        EuStorageError::PendingPayment(GuardedOperation::Save).to_string(),
        "Save during pending internal payment"
    );

    // 退回：余额 800 + 200 = 1000，容量恢复。
    assert!(storage.cancel_payment(payment));
    assert_eq!(
        (storage.amount(), storage.reserved(), storage.capacity()),
        (1000, 0, 1000)
    );

    // 花掉：余额不回来。
    let payment = storage.reserve_internal(300).unwrap().unwrap();
    assert!(storage.commit_payment(payment));
    assert_eq!(
        (storage.amount(), storage.reserved(), storage.capacity()),
        (700, 0, 1000)
    );
}

// Java: InternalPayment.cancel 的注释：容量变小不删掉已有的 EU，退托管时也一样全额退回。
#[test]
fn a_cancelled_payment_comes_back_even_after_the_capacity_shrank() {
    let mut storage = CustomEuEnergyStorage::new(1000, 0, 0, CableTier::Lv);
    storage.set_energy(1000).unwrap();
    let payment = storage.reserve_internal(400).unwrap().unwrap();
    storage.set_capacity(500);
    assert!(storage.cancel_payment(payment));
    assert_eq!(storage.amount(), 1000);
    assert_eq!(storage.capacity(), 500);
}

// Java: scexTransferFe：有托管时，FE 收电不能占用托管留的退款空间
//   （"FE input would consume internal payment escrow"）。
#[test]
fn fe_input_cannot_use_the_escrow_room() {
    let mut storage = CustomEuEnergyStorage::new(100, 100, 100, CableTier::Lv);
    storage.set_energy(100).unwrap();
    let payment = storage.reserve_internal(10).unwrap().unwrap();
    // 余额 90，对外容量 90：没有空间。
    assert_eq!(
        storage.transfer_fe(4, true),
        Err(EuStorageError::EscrowRoom)
    );
    assert!(storage.commit_payment(payment));
    storage.transfer_fe(4, true).unwrap();
    assert_eq!(storage.amount(), 91);
}

// 另一个储能的托管不能在这里结算。
#[test]
fn a_payment_of_another_storage_is_refused() {
    let mut a = CustomEuEnergyStorage::new(100, 0, 0, CableTier::Lv);
    let mut b = CustomEuEnergyStorage::new(100, 0, 0, CableTier::Lv);
    a.set_energy(50).unwrap();
    let payment = a.reserve_internal(50).unwrap().unwrap();
    assert!(!b.cancel_payment(payment));
    assert_eq!((b.amount(), b.reserved()), (0, 0));
}

// Java: AbstractEnergyBlockEntity.saveAdditional：`putLong("energy", …)`、
//   `putLong("scex_energy_fraction", …)`、`putString("cable_tier", tier.name)`。
// Java GameTest: MachineRecoveryGameTests：`setEnergy(1234)` 后方块实体数据里
//   `getLong("energy") == 1234`。
#[test]
fn saves_under_the_java_keys() {
    let mut storage = CustomEuEnergyStorage::new(10_000, 32, 0, CableTier::Mv);
    storage.set_energy(1234).unwrap();
    storage.load_fraction(5).unwrap();
    let mut tag = Compound::new();
    storage.save_balance(&mut tag).unwrap();
    storage.save_cable_tier(&mut tag);
    assert_eq!(
        tag,
        compound([
            ("energy", Tag::Long(1234)),
            ("scex_energy_fraction", Tag::Long(5)),
            ("cable_tier", Tag::String("mv".into())),
        ])
    );

    let mut restored = CustomEuEnergyStorage::new(10_000, 32, 0, CableTier::Mv);
    restored
        .load_balance(&tag, SavedEnergyTag::LongOrInt)
        .unwrap();
    assert_eq!(restored.exact_amount(), storage.exact_amount());
}

// Java: AbstractEnergyBlockEntity.loadAdditional：energy 是 long 或 int 才读（int 是旧存档）；
//   没有 energy 键时余额不动；没有 scex_energy_fraction 键时小数部分是 0（getLong 给 0）。
//   EnergyComponent.load 用 TAG_ANY_NUMERIC。
#[test]
fn loads_long_and_legacy_int_energy() {
    let mut storage = CustomEuEnergyStorage::new(10_000, 32, 0, CableTier::Lv);
    storage
        .load_balance(
            &compound([("energy", Tag::Int(1000))]),
            SavedEnergyTag::LongOrInt,
        )
        .unwrap();
    assert_eq!(storage.exact_amount(), eu(1000));

    // short 不是 long 也不是 int：基类不读，余额不动；EnergyComponent 的读法会读。
    let short = compound([("energy", Tag::Short(7))]);
    storage
        .load_balance(&short, SavedEnergyTag::LongOrInt)
        .unwrap();
    assert_eq!(storage.amount(), 1000);
    storage
        .load_balance(&short, SavedEnergyTag::AnyNumeric)
        .unwrap();
    assert_eq!(storage.amount(), 7);

    // 没有 energy 键：余额不动，小数部分按 0 读回。
    storage.load_fraction(9).unwrap();
    storage
        .load_balance(&Compound::new(), SavedEnergyTag::LongOrInt)
        .unwrap();
    assert_eq!(storage.exact_amount(), eu(7));

    // 不归电网管的储能读档时夹到容量（setEnergy 的规则）。
    storage
        .load_balance(
            &compound([("energy", Tag::Long(99_999))]),
            SavedEnergyTag::LongOrInt,
        )
        .unwrap();
    assert_eq!(storage.amount(), 10_000);
}

// Java: scexReplaceEnergy 只在余额真的变了时标记区块未保存。
#[test]
fn dirty_is_set_only_by_real_changes() {
    let mut storage = CustomEuEnergyStorage::new(100, 10, 10, CableTier::Lv);
    assert!(!storage.take_dirty());
    assert_eq!(storage.receive(10, true), 10);
    assert!(!storage.take_dirty());
    assert_eq!(storage.receive(10, false), 10);
    assert!(storage.take_dirty());
    assert!(!storage.take_dirty());
    storage.set_energy(10).unwrap();
    assert!(!storage.take_dirty());
    storage.set_capacity(50);
    assert!(!storage.take_dirty());
}
