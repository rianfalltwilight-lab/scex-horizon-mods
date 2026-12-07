//! 打粉配方（`mio_icif:powder`）：JSON 字段、每次数据加载后的配方表、按输入查配方。
//! Java: common/recipe/mio_icif_PowderRecipe.java（`matches`、`getIngredientCount`、
//!       `processingTimeOverride`）、mio_icif_PowderRecipeSerializer.java（JSON 字段和默认值）、
//!       core/runtime/processing/RecipeLookupCache.java、RecipeProbe.java（查找的缓存）
//!
//! JSON：`{"type": "mio_icif:powder", "count": N, "ingredient": 物品 / 标签 / 列表,
//! "result": {"id", "count"}, "processingtime"?, "energypertick"?, "group"?}`。
//!
//! 配料是 1.21.1 的写法（`{"item": …}`、`{"tag": …}` 或它们的列表，133 个打粉配方全是这样），
//! 而 Horizon 的 `Host::recipe_ingredient` 只认新写法（`"物品"`、`"#标签"` 或字符串列表，
//! 对象形式直接答 `None`）。读之前先用 [`ingredient_text`] 换成新写法，意思不变。
//!
//! 一个配方匹配一堆输入：配料认这种物品，并且个数不少于 `count`（Java `matches`）。多个配方都匹配时
//! 取文件顺序里的第一个（Java `RecipeManager.getRecipeFor` 取 `byType` 里的第一个；Horizon 的
//! `recipes_of_type` 按文件顺序给）。
//!
//! 和 Java 的差别：Java 每台机器一个 `RecipeLookupCache`（按输入的快照记住上次的结果，没找到的结果
//! 记 20 tick），放入校验另有一个按物品的 `RecipeProbe`。这里换成一张全服共用的“物品 → 配方”索引，
//! 每次数据加载重建一次，查一次是一次哈希查找加几次比较，结果和 Java 的线性扫描相同，也没有“新配方
//! 最多 20 tick 后才被看到”的延迟（`/reload` 之后立刻生效）。配料是游戏认得出全部物品的（物品、
//! 标签、列表，`Ingredient::item_keys`）就进索引；带组件条件或别的模组自己的配料种类
//! （`NotEnumerable`）每次查都问游戏（`Ingredient::test`），本模组自己的配方里没有这种。

use std::collections::HashMap;
use std::sync::{LazyLock, PoisonError, RwLock};

use mod_api::serde_json::Value;
use mod_api::{Host, Ingredient, IngredientKeysError, ItemKey, ItemStack};

use super::consts::{
    DEFAULT_ENERGY_PER_TICK, DEFAULT_INGREDIENT_COUNT, NO_PROCESSING_TIME, POWDER_TYPE, PROBE_COUNT,
};

/// 配方文件里除了配料和产物以外的字段。Java: `mio_icif_PowderRecipe` 的构造参数
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowderFields {
    /// 一次操作吃几个输入。Java: `ingredientCount`（`count`，默认 1）
    pub count: i32,
    /// 配方自己定的时间（tick），没写是 -1。Java: `processingTime`（`processingtime`，默认 -1）
    pub processing_time: i32,
    /// Java: `energyPerTick`（`energypertick`，默认 10；打粉机不用）
    pub energy_per_tick: i32,
}

/// 读一个可选的整数字段。不是数的值让整个配方作废（Java 的 codec 解析失败，配方不加载）。
/// Java: `Codec.INT`（取 `Number.intValue()`：整数截成 int，小数向零截断）
fn optional_int(json: &Value, key: &str, default: i32) -> Result<i32, String> {
    match json.get(key) {
        None => Ok(default),
        Some(value) => {
            if let Some(int) = value.as_i64() {
                Ok(int as i32)
            } else if let Some(float) = value.as_f64() {
                Ok(float as i32)
            } else {
                Err(format!("{key} must be a number"))
            }
        }
    }
}

impl PowderFields {
    /// 从配方文件读。Java: mio_icif_PowderRecipeSerializer CODEC
    pub fn parse(json: &Value) -> Result<Self, String> {
        if let Some(group) = json.get("group")
            && !group.is_string()
        {
            return Err("group must be a string".to_owned());
        }
        Ok(Self {
            count: optional_int(json, "count", DEFAULT_INGREDIENT_COUNT)?,
            processing_time: optional_int(json, "processingtime", NO_PROCESSING_TIME)?,
            energy_per_tick: optional_int(json, "energypertick", DEFAULT_ENERGY_PER_TICK)?,
        })
    }

    /// 配方自己定的时间：只有写了正数时才有。Java: `processingTimeOverride()`
    #[inline]
    pub const fn processing_time_override(&self) -> Option<i32> {
        if self.processing_time > 0 {
            Some(self.processing_time)
        } else {
            None
        }
    }
}

/// 一个加载好的打粉配方。
#[derive(Clone, Debug)]
pub struct PowderRecipe {
    /// 配方 id（`mio_icif:powder/bone_to_bone_meal`）。
    pub id: String,
    /// 其余字段。
    pub fields: PowderFields,
    /// 产物。Java: `getResultItem()`
    pub result: ItemStack,
}

impl PowderRecipe {
    /// 一次操作吃几个输入。Java: `getIngredientCount()`
    #[inline]
    pub const fn ingredient_count(&self) -> i32 {
        self.fields.count
    }

    /// `available` 个输入够不够做一次。Java: `input.item().getCount() >= this.ingredientCount`
    #[inline]
    pub fn enough(&self, available: u32) -> bool {
        i64::from(available) >= i64::from(self.fields.count)
    }
}

/// 一个配方的配料怎么判断。
pub enum Matcher {
    /// 配料认的全部物品（物品、标签、列表）。
    Items(Vec<ItemKey>),
    /// 认不认要看具体的一堆物品（带组件条件、别的模组的配料种类）：每次问游戏。
    Live(Ingredient),
}

/// 一次数据加载的全部打粉配方，按物品建了索引。
#[derive(Default)]
pub struct PowderTable {
    recipes: Vec<PowderRecipe>,
    /// 物品 → 认它的配方（下标，文件顺序）。
    by_item: HashMap<ItemKey, Vec<u32>>,
    /// 要每次问游戏的配方（下标，文件顺序）。
    live: Vec<(u32, Ingredient)>,
}

impl PowderTable {
    /// 加一个配方（按文件顺序加）。
    pub fn push(&mut self, recipe: PowderRecipe, matcher: Matcher) {
        let Ok(index) = u32::try_from(self.recipes.len()) else {
            return;
        };
        self.recipes.push(recipe);
        match matcher {
            Matcher::Items(items) => {
                for item in items {
                    let list = self.by_item.entry(item).or_default();
                    // 同一个配料里同一种物品出现两次（列表里重复）只记一次。
                    if list.last() != Some(&index) {
                        list.push(index);
                    }
                }
            }
            Matcher::Live(ingredient) => self.live.push((index, ingredient)),
        }
    }

    /// 有几个配方。
    #[inline]
    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    /// 一个配方都没有。
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    /// 文件顺序里第一个配料认得 `stack`、并且 `available` 个够做一次的配方。不分配。
    fn first(&self, host: &dyn Host, stack: &ItemStack, available: u32) -> Option<&PowderRecipe> {
        let indexed = self
            .by_item
            .get(&stack.item())
            .map_or(&[][..], Vec::as_slice);
        // 两张表都按文件顺序，像归并一样从小到大看。
        let (mut a, mut b) = (indexed.iter().peekable(), self.live.iter().peekable());
        loop {
            let take_indexed = match (a.peek(), b.peek()) {
                (Some(x), Some((y, _))) => **x < *y,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => return None,
            };
            let index = if take_indexed {
                a.next().copied()
            } else {
                b.next()
                    .filter(|(_, ingredient)| ingredient.test(host, stack))
                    .map(|(index, _)| *index)
            };
            let Some(recipe) = index.and_then(|index| self.recipes.get(index as usize)) else {
                continue;
            };
            if recipe.enough(available) {
                return Some(recipe);
            }
        }
    }

    /// 输入 `stack` 现在用哪个配方。Java: `findRecipe()`（`RecipeLookupCache.find` →
    /// `RecipeManager.getRecipeFor`，配方的 `matches` 看配料和个数）
    #[inline]
    pub fn find(&self, host: &dyn Host, stack: &ItemStack) -> Option<&PowderRecipe> {
        self.first(host, stack, stack.count())
    }

    /// 这种物品能不能放进输入槽：有配方认它，个数按 64 算（要好几个才能做的配方，放第一个时也收）。
    /// Java: `mio_icif_powder_elc.isCrushable` → `RecipeProbe.has(…)`（用 `COUNT` = 64 个去问）
    #[inline]
    pub fn accepts(&self, host: &dyn Host, stack: &ItemStack) -> bool {
        self.first(host, stack, PROBE_COUNT).is_some()
    }
}

/// 现在生效的配方表。服务器数据加载完时整个换掉；启动和关服时清空。
static TABLE: LazyLock<RwLock<PowderTable>> = LazyLock::new(RwLock::default);

/// 读现在的配方表。
pub fn with_table<R>(read: impl FnOnce(&PowderTable) -> R) -> R {
    // 表是普通数据；上一次持锁的代码 panic 了也照常用。
    read(&TABLE.read().unwrap_or_else(PoisonError::into_inner))
}

/// 清空（服务器启动前、关服后：上一个世界的配方不能留到下一个世界）。
pub fn clear() {
    *TABLE.write().unwrap_or_else(PoisonError::into_inner) = PowderTable::default();
}

/// 服务器数据加载完（`tags_updated`，`ServerDataLoad`）：按现在生效的配方重建整张表。
/// 解析不了的配方跳过（Java：codec 解析失败的配方不加载），打到标准错误。
///
/// **只过了编译**：`testing::FakeHost` 没有配方表和配料解析。
pub fn publish(host: &dyn Host) {
    let mut next = PowderTable::default();
    for recipe in host.recipes_of_type(POWDER_TYPE).iter() {
        match load(host, &recipe.id, &recipe.json) {
            Ok((loaded, matcher)) => next.push(loaded, matcher),
            Err(error) => eprintln!("[mio_icif] 打粉配方 {} 跳过：{error}", recipe.id),
        }
    }
    *TABLE.write().unwrap_or_else(PoisonError::into_inner) = next;
}

/// 把配料 JSON 换成 `Host::recipe_ingredient` 认的写法（JSON 文本）：`{"item": "x"}` → `"x"`，
/// `{"tag": "t"}` → `"#t"`，列表逐项换；已经是新写法的字符串原样保留。别的形式（NeoForge 的自定义
/// 配料 `{"type": …}`、列表里有换不了的项）是 `None`，这个配方跳过。
/// Java: 1.21.1 `Ingredient.CODEC`（`Ingredient.Value` 的 `ItemValue` / `TagValue`，列表是它们的并集）
pub fn ingredient_text(json: &Value) -> Option<String> {
    fn one(value: &Value) -> Option<String> {
        if let Some(text) = value.as_str() {
            return Some(text.to_owned());
        }
        let object = value.as_object()?;
        match (object.get("item"), object.get("tag")) {
            (Some(item), None) => item.as_str().map(str::to_owned),
            (None, Some(tag)) => tag.as_str().map(|tag| format!("#{tag}")),
            _ => None,
        }
    }
    let converted = match json {
        Value::Array(values) => Value::Array(
            values
                .iter()
                .map(|value| one(value).map(Value::String))
                .collect::<Option<_>>()?,
        ),
        value => Value::String(one(value)?),
    };
    Some(converted.to_string())
}

/// 读一个配方：字段自己读，配料和产物交给游戏解析。
fn load(host: &dyn Host, id: &str, json: &Value) -> Result<(PowderRecipe, Matcher), String> {
    let fields = PowderFields::parse(json)?;
    let ingredient = json
        .get("ingredient")
        .ok_or("no ingredient")
        .and_then(|value| ingredient_text(value).ok_or("unsupported ingredient form"))
        .and_then(|text| {
            host.recipe_ingredient(&text)
                .ok()
                .flatten()
                .ok_or("unreadable ingredient")
        })?;
    let result = json.get("result").ok_or("no result").and_then(|text| {
        host.recipe_result(&text.to_string())
            .ok()
            .flatten()
            .ok_or("unreadable result")
    })?;
    let matcher = match ingredient.item_keys(host) {
        Ok(items) => Matcher::Items(items.to_vec()),
        Err(IngredientKeysError::NotEnumerable) => Matcher::Live(ingredient),
        Err(error) => return Err(format!("ingredient: {error:?}")),
    };
    let recipe = PowderRecipe {
        id: id.to_owned(),
        fields,
        result,
    };
    Ok((recipe, matcher))
}

#[cfg(test)]
mod tests;
