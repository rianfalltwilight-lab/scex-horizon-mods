//! Java: common/block（方块）。按功能纵切，跟着各自的系统做：现在有 3.1 第一步的锡线和 BatBox、
//! 3.3 的打粉机。
//! 方块的声明在这里（`BlocksEvent` 用的 `mod_api::Block`），方块实体和 Part 在 `src/blockentity/`，
//! 注册在 `src/registry/`。

pub mod bat_box;
pub mod consts;
pub mod powder_elc;
pub mod wire;
