//! 跨应用共享的 IPC DTO 与 TypeScript 类型导出（见 `docs/02-architecture.md` 第 4 节）。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod dto;
pub mod export;

pub use dto::*;
pub use export::{export_bindings_to, generated_dir};
