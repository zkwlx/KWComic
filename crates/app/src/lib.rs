//! Comic Suite 桌面应用的共享实现（书库 + 阅读器；进程入口见 `apps/library`、`apps/reader`）。
//!
//! 结构：
//! - `ui/all.slint` 是唯一编译入口，两个窗口组件都在里面导出；
//! - `library/` 是书库应用逻辑（`apps/library` → bin `comic-library`）；
//! - `reader/` 是阅读器应用逻辑（`apps/reader` → bin `comic-reader`）；
//! - `common` 放两边共用的小工具。
//!
//! Slint 生成的代码里有自己的 unwrap/unsafe（带 #[allow]），这里放开 crate 级限制；
//! 本目录自己的模块各自在文件头用 `#![deny(...)]` 重新收紧。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

slint::include_modules!();

/// 产品版本号（**书库与阅读器共用同一个**）。
///
/// 唯一来源是根 `Cargo.toml` 的 `[workspace.package] version`（三个包都用
/// `version.workspace = true`）：改版本只改那一处，打包脚本（`scripts/package.sh`）
/// 读的也是它。运行期用于 `--version`、关于对话框，以及书库 ↔ 阅读器互相报告版本后的
/// 不一致提示（见 `crate::common::compare_version`）。
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod common;
pub mod i18n;
pub mod library;
pub mod reader;
pub mod settings;
