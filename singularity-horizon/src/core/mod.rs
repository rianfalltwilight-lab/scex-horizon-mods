//! Java: core（框架和公共 API）。不引用 `common` 对应的模块。
//!
//! 这个模块和标准库的 `core` crate 同名。本 crate 里要用标准库的路径时写 `std::…`
//! （或 `::core::…`），不要写 `core::…`。

pub mod api;
pub mod platform;
pub mod prefab;
pub mod runtime;
