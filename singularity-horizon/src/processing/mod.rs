//! Java: common/processing（加工的物理：材料性质、粉碎、压制……）。
//!
//! 现在只有打粉机要的两件：`si_materials`（材料表，现在只有 Bond 功指数）和 `comminution`
//! （按功指数算一次粉碎的能量）。`ProcessStatus`、`Pressing` 和 UU 部分跟各自的机器做。
//!
//! 放在 `src/processing/` 而不是 `src/core/runtime/processing/`：Java 里这两个类在
//! `common/processing`（具体内容），不在 `core/runtime/processing`（框架：`RecipeLookupCache`、
//! `RecipeProbe`）；AGENTS.md 要求模块名和 Java 包名对应，`common/*` 的包放在 `src/` 下一层
//! （和 `src/block`、`src/blockentity`、`src/energy` 一样）。

pub mod comminution;
pub mod consts;
pub mod si_materials;
