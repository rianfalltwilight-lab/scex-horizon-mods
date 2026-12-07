//! `powder.rs` 的测试。期望值来自 Java `mio_icif_PowderRecipe` / `mio_icif_PowderRecipeSerializer`
//! 的源码和 `data/mio_icif/recipe/powder/` 里的配方文件。

use mod_api::prelude::ItemsHost;
use mod_api::serde_json::json;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemKey, ItemStack};

use super::*;

const BONE: &str = "minecraft:bone";
const BONE_MEAL: &str = "minecraft:bone_meal";
const SHORT_GRASS: &str = "minecraft:short_grass";
const TALL_GRASS: &str = "minecraft:tall_grass";
const BIOCHAFF: &str = "mio_icif:normal/item_biochaff";
const NETHERRACK: &str = "minecraft:netherrack";
const NETHERRACK_DUST: &str = "mio_icif:resource/item_netherrack_dust";
const SULFUR_DUST: &str = "mio_icif:resource/item_sulfur_dust";

struct World {
    host: FakeHost,
}

impl World {
    fn new() -> Self {
        let mut host = FakeHost::new();
        host.registries
            .resolve_items(
                [
                    BONE,
                    BONE_MEAL,
                    SHORT_GRASS,
                    TALL_GRASS,
                    BIOCHAFF,
                    NETHERRACK,
                    NETHERRACK_DUST,
                    SULFUR_DUST,
                ]
                .map(|id| Identifier::parse(id).unwrap()),
            )
            .unwrap();
        Self { host }
    }

    fn key(&self, id: &str) -> ItemKey {
        self.host.item_key(&Identifier::parse(id).unwrap()).unwrap()
    }

    fn stack(&self, id: &str, count: u32) -> ItemStack {
        ItemStack::new(self.key(id), count).unwrap()
    }

    fn recipe(&self, id: &str, count: i32, result: &str, made: u32) -> PowderRecipe {
        PowderRecipe {
            id: id.to_owned(),
            fields: PowderFields {
                count,
                processing_time: NO_PROCESSING_TIME,
                energy_per_tick: DEFAULT_ENERGY_PER_TICK,
            },
            result: self.stack(result, made),
        }
    }

    fn items(&self, ids: &[&str]) -> Matcher {
        Matcher::Items(ids.iter().map(|id| self.key(id)).collect())
    }
}

// data/mio_icif/recipe/powder/bone_to_bone_meal.json：`count` 1，没有 processingtime / energypertick。
// Java: CODEC 的默认值：processingtime -1（时间按功指数算）、energypertick 10、count 1。
#[test]
fn absent_fields_take_the_serializer_defaults() {
    let bone = json!({
        "type": "mio_icif:powder",
        "count": 1,
        "ingredient": {"item": "minecraft:bone"},
        "result": {"count": 4, "id": "minecraft:bone_meal"}
    });
    let fields = PowderFields::parse(&bone).unwrap();
    assert_eq!(
        fields,
        PowderFields {
            count: 1,
            processing_time: -1,
            energy_per_tick: 10
        }
    );
    assert_eq!(fields.processing_time_override(), None);
    let bare = PowderFields::parse(&json!({"ingredient": {}, "result": {}})).unwrap();
    assert_eq!(bare.count, 1);
}

// Java: processingTimeOverride()：只有正数才算配方自己定的时间（0 和 -1 都按功指数算）。
#[test]
fn only_a_positive_time_overrides_the_work_index() {
    let timed = PowderFields::parse(&json!({"processingtime": 120, "energypertick": 4})).unwrap();
    assert_eq!(timed.processing_time_override(), Some(120));
    assert_eq!(timed.energy_per_tick, 4);
    let zero = PowderFields::parse(&json!({"processingtime": 0})).unwrap();
    assert_eq!(zero.processing_time_override(), None);
}

// Java: Codec.INT / Codec.STRING：字段类型不对时整个配方解析失败、不加载。
#[test]
fn a_malformed_field_drops_the_recipe() {
    assert!(PowderFields::parse(&json!({"count": "eight"})).is_err());
    assert!(PowderFields::parse(&json!({"processingtime": [1]})).is_err());
    assert!(PowderFields::parse(&json!({"group": 3})).is_err());
    assert!(PowderFields::parse(&json!({"group": "dusts"})).is_ok());
}

// data/mio_icif/recipe/powder/grass_to_biochaff.json：配料是三种草的列表，`count` 8。
// Java: matches = `ingredient.test(item) && item.getCount() >= ingredientCount`；
//   isCrushable（放入校验）用 RecipeProbe 按 64 个去问，所以 1 根草也能放进去。
#[test]
fn a_recipe_needs_its_ingredient_count() {
    let world = World::new();
    let mut table = PowderTable::default();
    table.push(
        world.recipe("mio_icif:powder/grass_to_biochaff", 8, BIOCHAFF, 1),
        world.items(&[SHORT_GRASS, TALL_GRASS]),
    );
    let host = &world.host;
    assert!(table.find(host, &world.stack(SHORT_GRASS, 7)).is_none());
    let found = table.find(host, &world.stack(TALL_GRASS, 8)).unwrap();
    assert_eq!(found.ingredient_count(), 8);
    assert_eq!(found.result.item(), world.key(BIOCHAFF));
    assert!(table.accepts(host, &world.stack(SHORT_GRASS, 1)));
    assert!(!table.accepts(host, &world.stack(BONE, 1)));
}

// Java: RecipeManager.getRecipeFor 取第一个匹配的配方。两个配料相同的配方（netherrack →
//   粉、netherrack → 硫粉）里，文件顺序在前的赢；个数不够前一个的时候轮到后一个。
#[test]
fn the_first_matching_recipe_in_file_order_wins() {
    let world = World::new();
    let mut table = PowderTable::default();
    table.push(
        world.recipe("a", 4, NETHERRACK_DUST, 1),
        world.items(&[NETHERRACK]),
    );
    table.push(
        world.recipe("b", 1, SULFUR_DUST, 1),
        world.items(&[NETHERRACK]),
    );
    table.push(world.recipe("c", 1, BONE_MEAL, 4), world.items(&[BONE]));
    let host = &world.host;
    assert_eq!(table.len(), 3);
    assert_eq!(
        table.find(host, &world.stack(NETHERRACK, 4)).unwrap().id,
        "a"
    );
    assert_eq!(
        table.find(host, &world.stack(NETHERRACK, 3)).unwrap().id,
        "b"
    );
    let bone = table.find(host, &world.stack(BONE, 1)).unwrap();
    assert_eq!((bone.id.as_str(), bone.result.count()), ("c", 4));
}

// 认不出全部物品的配料（带组件条件等）每次问游戏（`Ingredient::test`），和按物品索引的配方一起
//   按文件顺序排：文件里更早的按物品索引的配方先认出输入时，后面的这种配料根本不问。
//   （FakeHost 不实现 `Ingredient::test`，一问就 panic；所以这条测试同时证明了“没问”。）
#[test]
fn an_earlier_indexed_recipe_wins_without_asking_the_game() {
    let world = World::new();
    let mut table = PowderTable::default();
    table.push(
        world.recipe("indexed", 1, BONE_MEAL, 4),
        world.items(&[BONE]),
    );
    table.push(
        world.recipe("live", 1, SULFUR_DUST, 1),
        Matcher::Live(Ingredient::of(vec![BONE.to_owned()])),
    );
    let found = table.find(&world.host, &world.stack(BONE, 1)).unwrap();
    assert_eq!(found.id, "indexed");
}

// 1.21.1 的配料写法换成 Horizon 认的写法。例子来自 data/mio_icif/recipe/powder/：
//   骨头 `{"item": "minecraft:bone"}`、铁矿 `{"tag": "c:ores/iron"}`、草（一次 8 个）的三项列表。
#[test]
fn legacy_ingredients_become_the_new_form() {
    assert_eq!(
        ingredient_text(&json!({"item": "minecraft:bone"})).as_deref(),
        Some("\"minecraft:bone\"")
    );
    assert_eq!(
        ingredient_text(&json!({"tag": "c:ores/iron"})).as_deref(),
        Some("\"#c:ores/iron\"")
    );
    assert_eq!(
        ingredient_text(&json!([
            {"item": "minecraft:short_grass"},
            {"item": "minecraft:tall_grass"},
            "#minecraft:saplings"
        ]))
        .as_deref(),
        Some("[\"minecraft:short_grass\",\"minecraft:tall_grass\",\"#minecraft:saplings\"]")
    );
    assert_eq!(
        ingredient_text(&json!("minecraft:bone")).as_deref(),
        Some("\"minecraft:bone\"")
    );
    // NeoForge 的自定义配料、两个键都写、列表里有坏项：不认。
    assert_eq!(
        ingredient_text(&json!({"type": "neoforge:components"})),
        None
    );
    assert_eq!(
        ingredient_text(&json!({"item": "minecraft:bone", "tag": "c:bones"})),
        None
    );
    assert_eq!(ingredient_text(&json!([{"item": "a:b"}, 3])), None);
}
