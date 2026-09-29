//! 书库 + 阅读器的 Slint 原型（见 `docs/11-slint-migration-plan.md`）。
//!
//! 结构：
//! - `ui/all.slint` 是唯一编译入口，两个窗口组件都在里面导出；
//! - `library/` 是书库应用（`src/main.rs` → `comic-library-slint` 二进制）；
//! - `reader/` 是阅读器应用（`src/bin/comic-reader.rs` → `comic-reader` 二进制）；
//! - `common` 放两边共用的小工具。
//!
//! Slint 生成的代码里有自己的 unwrap/unsafe（带 #[allow]），这里放开 crate 级限制；
//! 本目录自己的模块各自在文件头用 `#![deny(...)]` 重新收紧。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

slint::include_modules!();

pub mod common;
pub mod library;
pub mod reader;
pub mod settings;
