//! 按原版 `CompoundTag` 取值方法的规则读 NBT。
//!
//! Java 版的读档代码写的是 `tag.getLong("energy")`、`tag.getInt("Size")`、
//! `tag.getList("Items", TAG_COMPOUND)`。这些方法在键不存在或类型不对时不报错，而是给出 0 或空
//! 列表。旧存档要读出同样的结果，所以这里照着这些规则写，不依赖 host。
//!
//! 来源：Minecraft 1.21.1 的 `net.minecraft.nbt.CompoundTag` / `NumericTag`。本仓库不能带反编译
//! 代码，下面的规则没有对照源码逐行核对：
//! - 整数标签（byte / short / int / long）之间的转换是 Java 的基本类型转换，确定。
//! - 浮点标签的转换（`FloatTag.getAsLong` 是强制转换，`DoubleTag.getAsLong` 先 `Math.floor`，
//!   两者的 `getAsInt` 都是 `Mth.floor`）是凭对原版的了解写的。Java 版自己从不把这些键存成浮点，
//!   只有被外部工具改过的存档会走到。

use mod_api::{Compound, Tag};

/// Java: `NumericTag.getAsLong()`。不是数值标签时为 `None`。
#[inline]
pub fn numeric_as_long(tag: &Tag) -> Option<i64> {
    Some(match *tag {
        Tag::Byte(value) => i64::from(value),
        Tag::Short(value) => i64::from(value),
        Tag::Int(value) => i64::from(value),
        Tag::Long(value) => value,
        // Java: `(long) this.data`。Rust 的 `as` 和 Java 的强制转换一样：NaN 得 0，越界饱和。
        Tag::Float(bits) => f32::from_bits(bits) as i64,
        // Java: `(long) Math.floor(this.data)`
        Tag::Double(bits) => f64::from_bits(bits).floor() as i64,
        _ => return None,
    })
}

/// Java: `NumericTag.getAsInt()`。不是数值标签时为 `None`。
#[inline]
pub fn numeric_as_int(tag: &Tag) -> Option<i32> {
    Some(match *tag {
        Tag::Byte(value) => i32::from(value),
        Tag::Short(value) => i32::from(value),
        Tag::Int(value) => value,
        // Java: `(int) (this.data & -1L)`：取低 32 位。
        Tag::Long(value) => value as i32,
        // Java: `Mth.floor(float)` / `Mth.floor(double)`：先强制转换成 int，比原值大就减一。
        Tag::Float(bits) => mth_floor(f64::from(f32::from_bits(bits))),
        Tag::Double(bits) => mth_floor(f64::from_bits(bits)),
        _ => return None,
    })
}

/// Java: `Mth.floor`：`int i = (int) value; return value < i ? i - 1 : i;`
#[inline]
fn mth_floor(value: f64) -> i32 {
    let truncated = value as i32;
    if value < f64::from(truncated) {
        truncated.wrapping_sub(1)
    } else {
        truncated
    }
}

/// Java: `CompoundTag.getLong(key)`：是数值标签就取 long，否则 0。
#[inline]
pub fn get_long(tag: &Compound, key: &str) -> i64 {
    tag.get(&key.into()).and_then(numeric_as_long).unwrap_or(0)
}

/// Java: `CompoundTag.getInt(key)`：是数值标签就取 int，否则 0。
#[inline]
pub fn get_int(tag: &Compound, key: &str) -> i32 {
    tag.get(&key.into()).and_then(numeric_as_int).unwrap_or(0)
}

/// Java: `CompoundTag.contains(key, Tag.TAG_ANY_NUMERIC)`
#[inline]
pub fn contains_numeric(tag: &Compound, key: &str) -> bool {
    tag.get(&key.into())
        .is_some_and(|value| numeric_as_long(value).is_some())
}

/// Java: `CompoundTag.getCompound(key)`。Java 在键不存在或不是 compound 时给一个空 compound；
/// 这里用 `None` 表示，调用方按空 compound 处理。
#[inline]
pub fn get_compound<'a>(tag: &'a Compound, key: &str) -> Option<&'a Compound> {
    match tag.get(&key.into()) {
        Some(Tag::Compound(value)) => Some(value),
        _ => None,
    }
}

/// Java: `CompoundTag.getList(key, Tag.TAG_COMPOUND)`：键不存在、不是列表、或者列表非空但元素
/// 类型不是 compound 时，得到空列表。
///
/// 1.21.1 的列表只有一种元素类型，所以这里看第一个元素。26.3 的列表可以混合类型；混在 compound
/// 中间的其他元素由 [`list_compound`] 按空 compound 处理（和 `ListTag.getCompound` 一样）。
#[inline]
pub fn get_compound_list<'a>(tag: &'a Compound, key: &str) -> &'a [Tag] {
    match tag.get(&key.into()) {
        Some(Tag::List(items)) if matches!(items.first(), Some(Tag::Compound(_))) => items,
        _ => &[],
    }
}

/// Java: `ListTag.getCompound(index)`：该元素不是 compound 时给空 compound，这里是 `None`。
#[inline]
pub fn list_compound(item: &Tag) -> Option<&Compound> {
    match item {
        Tag::Compound(value) => Some(value),
        _ => None,
    }
}

// ---------------------------------------------------------------- 预先编码的键（tick 热路径用）

/// 取出 map 的键类型。只为了给 [`NbtKey`] 起名字：`mod_api` 没有导出 compound 的键类型。
pub trait MapKey {
    /// 键类型。
    type Key;
}

impl<K, V> MapKey for std::collections::BTreeMap<K, V> {
    type Key = K;
}

/// compound 的键（Java 字符串，UTF-16）。
///
/// 上面的 `get_long(tag, "energy")` 这类函数每次调用都把 `&str` 编码成一个新的键，会分配内存。
/// 每 tick 都要读写的键先用 [`key`] 编码一次存起来，之后用下面带 `_at` 的函数，就不再分配。
pub type NbtKey = <Compound as MapKey>::Key;

/// 把键名编码成 [`NbtKey`]。分配一次，结果要存起来复用。
#[inline]
pub fn key(name: &str) -> NbtKey {
    name.into()
}

/// [`get_long`]，用预先编码的键，不分配。
#[inline]
pub fn get_long_at(tag: &Compound, key: &NbtKey) -> i64 {
    tag.get(key).and_then(numeric_as_long).unwrap_or(0)
}

/// [`get_int`]，用预先编码的键，不分配。
#[inline]
pub fn get_int_at(tag: &Compound, key: &NbtKey) -> i32 {
    tag.get(key).and_then(numeric_as_int).unwrap_or(0)
}

/// Java: `CompoundTag.getBoolean(key)` = `getByte(key) != 0`：是数值标签就看它转成 byte 后是不是 0，
/// 否则 false。用预先编码的键，不分配。
#[inline]
pub fn get_bool_at(tag: &Compound, key: &NbtKey) -> bool {
    // Java 的 `NumericTag.getAsByte()` 对整数标签是取低 8 位。
    tag.get(key)
        .and_then(numeric_as_long)
        .is_some_and(|value| value as i8 != 0)
}

/// Java: `NumericTag.getAsDouble()`。不是数值标签时为 `None`。
#[inline]
pub fn numeric_as_double(tag: &Tag) -> Option<f64> {
    Some(match *tag {
        Tag::Byte(value) => f64::from(value),
        Tag::Short(value) => f64::from(value),
        Tag::Int(value) => f64::from(value),
        // Java: `(double) this.data`
        Tag::Long(value) => value as f64,
        Tag::Float(bits) => f64::from(f32::from_bits(bits)),
        Tag::Double(bits) => f64::from_bits(bits),
        _ => return None,
    })
}

/// Java: `CompoundTag.getDouble(key)`：是数值标签就取 double，否则 0。用预先编码的键，不分配。
#[inline]
pub fn get_double_at(tag: &Compound, key: &NbtKey) -> f64 {
    tag.get(key).and_then(numeric_as_double).unwrap_or(0.0)
}

/// Java: `CompoundTag.getLongArray(key)`：是 long 数组就给它，否则空数组。不分配。
#[inline]
pub fn get_long_array_at<'a>(tag: &'a Compound, key: &NbtKey) -> &'a [i64] {
    match tag.get(key) {
        Some(Tag::LongArray(values)) => values,
        _ => &[],
    }
}

/// 把 `key` 的值设成 `value`。值本来就相同时什么都不做并返回 `false`；键已经存在时就地改写，
/// 不分配；只有第一次写入这个键时才复制一份键。
#[inline]
pub fn put_at(tag: &mut Compound, key: &NbtKey, value: Tag) -> bool {
    match tag.get_mut(key) {
        Some(held) if *held == value => false,
        Some(held) => {
            *held = value;
            true
        }
        None => {
            tag.insert(key.clone(), value);
            true
        }
    }
}

/// 删掉 `key`。本来就没有时返回 `false`。不分配。
#[inline]
pub fn remove_at(tag: &mut Compound, key: &NbtKey) -> bool {
    tag.remove(key).is_some()
}

/// 标签是不是内容为 `text` 的字符串。逐个 UTF-16 单元比较，不分配。
#[inline]
pub fn string_is(tag: &Tag, text: &str) -> bool {
    matches!(tag, Tag::String(held) if held.0.iter().copied().eq(text.encode_utf16()))
}

/// 把 `key` 设成字符串 `text`。已经是这个字符串时什么都不做并返回 `false`（不分配）。
#[inline]
pub fn put_string_at(tag: &mut Compound, key: &NbtKey, text: &str) -> bool {
    if tag.get(key).is_some_and(|held| string_is(held, text)) {
        return false;
    }
    tag.insert(key.clone(), Tag::String(text.into()));
    true
}

/// 存档内容的去向。同一段“把状态写成哪些键”的代码既能真的写（[`NbtWrite`]），也能只比较
/// （[`NbtDiff`]）。方块实体每 tick 先比较，只有真的不同才去写：Horizon 在 tick 里第一次改
/// 方块实体数据时会复制整份数据，没变的 tick 要避开它。
pub trait NbtSink {
    /// 键 `key` 的值应该是 `value`（数值标签，构造它不分配）。
    fn put(&mut self, key: &NbtKey, value: Tag);
    /// 键 `key` 的值应该是字符串 `text`。
    fn put_string(&mut self, key: &NbtKey, text: &str);
    /// 不应该有键 `key`。
    fn remove(&mut self, key: &NbtKey);
    /// 键 `key` 的值应该是 long 数组 `values`。内容相同时不分配。
    fn put_longs(&mut self, key: &NbtKey, values: &[i64]);
}

/// 标签是不是内容为 `values` 的 long 数组。
#[inline]
fn longs_are(tag: Option<&Tag>, values: &[i64]) -> bool {
    matches!(tag, Some(Tag::LongArray(held)) if held == values)
}

/// 真的写进 compound；`changed` 记下有没有任何键变了。值相同的键不动。
pub struct NbtWrite<'a> {
    /// 写到哪。
    pub tag: &'a mut Compound,
    /// 有没有任何键变了。
    pub changed: bool,
}

impl<'a> NbtWrite<'a> {
    /// 往 `tag` 里写。
    #[inline]
    pub fn new(tag: &'a mut Compound) -> Self {
        Self {
            tag,
            changed: false,
        }
    }
}

impl NbtSink for NbtWrite<'_> {
    #[inline]
    fn put(&mut self, key: &NbtKey, value: Tag) {
        self.changed |= put_at(self.tag, key, value);
    }
    #[inline]
    fn put_string(&mut self, key: &NbtKey, text: &str) {
        self.changed |= put_string_at(self.tag, key, text);
    }
    #[inline]
    fn remove(&mut self, key: &NbtKey) {
        self.changed |= remove_at(self.tag, key);
    }
    #[inline]
    fn put_longs(&mut self, key: &NbtKey, values: &[i64]) {
        if !longs_are(self.tag.get(key), values) {
            self.tag
                .insert(key.clone(), Tag::LongArray(values.to_vec()));
            self.changed = true;
        }
    }
}

/// 只比较，不写；`differs` 记下 compound 和要写的内容有没有不同。不分配。
pub struct NbtDiff<'a> {
    /// 和谁比。
    pub tag: &'a Compound,
    /// 有没有不同。
    pub differs: bool,
}

impl<'a> NbtDiff<'a> {
    /// 和 `tag` 比较。
    #[inline]
    pub fn new(tag: &'a Compound) -> Self {
        Self {
            tag,
            differs: false,
        }
    }
}

impl NbtSink for NbtDiff<'_> {
    #[inline]
    fn put(&mut self, key: &NbtKey, value: Tag) {
        self.differs |= self.tag.get(key) != Some(&value);
    }
    #[inline]
    fn put_string(&mut self, key: &NbtKey, text: &str) {
        self.differs |= !self.tag.get(key).is_some_and(|held| string_is(held, text));
    }
    #[inline]
    fn remove(&mut self, key: &NbtKey) {
        self.differs |= self.tag.contains_key(key);
    }
    #[inline]
    fn put_longs(&mut self, key: &NbtKey, values: &[i64]) {
        self.differs |= !longs_are(self.tag.get(key), values);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compound(entries: impl IntoIterator<Item = (&'static str, Tag)>) -> Compound {
        entries
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect()
    }

    // Java: CompoundTag.getLong / getInt：键不存在或不是数值标签时为 0。
    #[test]
    fn missing_or_non_numeric_reads_as_zero() {
        let tag = compound([("name", Tag::String("x".into()))]);
        assert_eq!(get_long(&tag, "energy"), 0);
        assert_eq!(get_int(&tag, "Size"), 0);
        assert_eq!(get_long(&tag, "name"), 0);
        assert_eq!(get_int(&tag, "name"), 0);
        assert!(!contains_numeric(&tag, "name"));
        assert!(!contains_numeric(&tag, "energy"));
    }

    // Java: NumericTag 的整数子类互相转换是基本类型转换；long → int 取低 32 位。
    #[test]
    fn integer_tags_convert_like_java_primitives() {
        let tag = compound([
            ("byte", Tag::Byte(-3)),
            ("short", Tag::Short(300)),
            ("int", Tag::Int(-70_000)),
            ("long", Tag::Long(0x1_0000_0005)),
        ]);
        assert_eq!(get_long(&tag, "byte"), -3);
        assert_eq!(get_long(&tag, "short"), 300);
        assert_eq!(get_long(&tag, "int"), -70_000);
        assert_eq!(get_long(&tag, "long"), 0x1_0000_0005);
        assert_eq!(get_int(&tag, "byte"), -3);
        assert_eq!(get_int(&tag, "short"), 300);
        assert_eq!(get_int(&tag, "int"), -70_000);
        // (int) (0x1_0000_0005L & -1L) == 5
        assert_eq!(get_int(&tag, "long"), 5);
        for key in ["byte", "short", "int", "long"] {
            assert!(contains_numeric(&tag, key));
        }
    }

    // 浮点标签的规则见本文件开头的说明（没有对照原版源码核对）。
    #[test]
    fn floating_tags_floor() {
        let tag = compound([
            ("float", Tag::Float((-1.5f32).to_bits())),
            ("double", Tag::Double((-1.5f64).to_bits())),
        ]);
        // (long) -1.5f == -1；(long) Math.floor(-1.5) == -2；Mth.floor(-1.5) == -2
        assert_eq!(get_long(&tag, "float"), -1);
        assert_eq!(get_long(&tag, "double"), -2);
        assert_eq!(get_int(&tag, "float"), -2);
        assert_eq!(get_int(&tag, "double"), -2);
    }

    // Java: CompoundTag.getCompound / getList(key, TAG_COMPOUND) / ListTag.getCompound。
    #[test]
    fn compounds_and_compound_lists() {
        let inner = compound([("Slot", Tag::Int(2))]);
        let tag = compound([
            ("inventory", Tag::Compound(inner.clone())),
            (
                "Items",
                Tag::List(vec![Tag::Compound(inner.clone()), Tag::Int(7)]),
            ),
            ("ints", Tag::List(vec![Tag::Int(1)])),
            ("empty", Tag::List(Vec::new())),
            ("energy", Tag::Long(1)),
        ]);
        assert_eq!(get_compound(&tag, "inventory"), Some(&inner));
        assert_eq!(get_compound(&tag, "energy"), None);
        assert_eq!(get_compound(&tag, "missing"), None);

        let items = get_compound_list(&tag, "Items");
        assert_eq!(items.len(), 2);
        assert_eq!(list_compound(&items[0]), Some(&inner));
        assert_eq!(list_compound(&items[1]), None);
        // 元素类型不是 compound 的列表、空列表、不是列表、不存在：都是空列表。
        assert!(get_compound_list(&tag, "ints").is_empty());
        assert!(get_compound_list(&tag, "empty").is_empty());
        assert!(get_compound_list(&tag, "energy").is_empty());
        assert!(get_compound_list(&tag, "missing").is_empty());
    }

    // 预先编码的键读出来的结果和按名字读相同；Java: CompoundTag.getBoolean = getByte != 0
    //   （256 的低 8 位是 0，所以是 false）。
    #[test]
    fn encoded_keys_read_like_names() {
        let tag = compound([
            ("energy", Tag::Long(7)),
            ("progress", Tag::Int(3)),
            ("is_working", Tag::Byte(1)),
            ("wide", Tag::Int(256)),
            ("name", Tag::String("x".into())),
        ]);
        assert_eq!(get_long_at(&tag, &key("energy")), 7);
        assert_eq!(get_int_at(&tag, &key("progress")), 3);
        assert_eq!(get_long_at(&tag, &key("missing")), 0);
        assert!(get_bool_at(&tag, &key("is_working")));
        assert!(!get_bool_at(&tag, &key("wide")));
        assert!(!get_bool_at(&tag, &key("name")));
        assert!(!get_bool_at(&tag, &key("missing")));
    }

    // put_at 只在值真的变了时返回 true；remove_at 只在键存在时返回 true。
    #[test]
    fn in_place_writes_report_real_changes() {
        let mut tag = compound([("energy", Tag::Long(7))]);
        let energy = key("energy");
        assert!(!put_at(&mut tag, &energy, Tag::Long(7)));
        assert!(put_at(&mut tag, &energy, Tag::Long(8)));
        assert_eq!(get_long(&tag, "energy"), 8);
        // 类型不同也算变了（long 7 和 int 7 在存档里不是同一个标签）。
        assert!(put_at(&mut tag, &energy, Tag::Int(8)));
        let progress = key("progress");
        assert!(put_at(&mut tag, &progress, Tag::Int(1)));
        assert!(remove_at(&mut tag, &progress));
        assert!(!remove_at(&mut tag, &progress));
        assert_eq!(tag.len(), 1);

        let tier = key("cable_tier");
        assert!(put_string_at(&mut tag, &tier, "lv"));
        assert!(!put_string_at(&mut tag, &tier, "lv"));
        assert!(put_string_at(&mut tag, &tier, "mv"));
        assert!(string_is(tag.get(&tier).unwrap(), "mv"));
        assert!(!string_is(tag.get(&tier).unwrap(), "m"));
        assert!(!string_is(&Tag::Long(1), "1"));
    }

    // NbtDiff 说“不同”当且仅当 NbtWrite 会改动。
    #[test]
    fn a_diff_predicts_a_write() {
        fn state<S: NbtSink>(sink: &mut S, energy: i64, tier: &str, flagged: bool) {
            sink.put(&key("energy"), Tag::Long(energy));
            sink.put_string(&key("cable_tier"), tier);
            if flagged {
                sink.put(&key("flag"), Tag::Byte(1));
            } else {
                sink.remove(&key("flag"));
            }
        }
        let mut tag = Compound::new();
        for (energy, tier, flagged) in [
            (5, "lv", false),
            (5, "lv", false),
            (6, "lv", false),
            (6, "mv", false),
            (6, "mv", true),
            (6, "mv", true),
            (6, "mv", false),
        ] {
            let mut diff = NbtDiff::new(&tag);
            state(&mut diff, energy, tier, flagged);
            let differs = diff.differs;
            let mut write = NbtWrite::new(&mut tag);
            state(&mut write, energy, tier, flagged);
            assert_eq!(write.changed, differs, "{energy} {tier} {flagged}");
            let mut after = NbtDiff::new(&tag);
            state(&mut after, energy, tier, flagged);
            assert!(!after.differs);
        }
    }
}
