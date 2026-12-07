//! Java: common/blockentity（方块实体）。按功能纵切，跟着各自的系统做：现在有 3.1 第一步的锡线和
//! BatBox、3.3 的打粉机。每种方块实体一个 Part（`BlockEntityPart`，需要方块那一半时同一个类型也实现 `BlockPart`）；
//! 状态和规则在 `core/prefab/blockentity/` 的基类里，这里只有“读世界、调基类、写回”。

pub mod batbox;
pub mod consts;
pub mod powder_elc;
pub mod wire;
