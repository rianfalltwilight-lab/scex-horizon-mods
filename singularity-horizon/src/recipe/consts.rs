//! `recipe` 的常量。每个常量注明 Java 来源。

/// 打粉配方的类型（也是它的序列化器名）。
// Java: common/recipe/mio_icif_ModRecipes.java `POWDER_TYPE` / `POWDER_SERIALIZER`（"powder"）
pub const POWDER_TYPE: &str = "mio_icif:powder";

/// 配方没写 `count` 时一次操作吃几个输入。
// Java: mio_icif_PowderRecipeSerializer.DEFAULT_INGREDIENT_COUNT
pub const DEFAULT_INGREDIENT_COUNT: i32 = 1;

/// 配方没写 `energypertick` 时的值（打粉机不用它：功率是机器自己的）。
// Java: mio_icif_PowderRecipeSerializer.DEFAULT_ENERGY_PER_TICK
pub const DEFAULT_ENERGY_PER_TICK: i32 = 10;

/// 配方没写 `processingtime` 时存的值：-1 表示“时间按材料的功指数算”。
// Java: mio_icif_PowderRecipeSerializer CODEC `Codec.INT.optionalFieldOf("processingtime", -1)`
pub const NO_PROCESSING_TIME: i32 = -1;

/// 判断“这种物品能不能放进输入槽”时假定的个数：要好几个才能做的配方，放第一个时也收。
// Java: core/runtime/processing/RecipeProbe.java `COUNT`
pub const PROBE_COUNT: u32 = 64;
