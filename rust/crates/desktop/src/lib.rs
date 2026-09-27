//! Tauri 外壳共享代码：协议注册、命令实现、应用状态。
//!
//! 设计原则：**逻辑放在本 crate 的可测函数里**，两个应用的 `src/*.rs` 只做薄封装
//! （见 `docs/10-agent-workflow.md` 第 6 节）。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod commands;
pub mod dto;
pub mod page_service;
pub mod platform;
pub mod protocol;
pub mod state;
pub mod window;
