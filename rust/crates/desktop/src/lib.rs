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

/// 后台预热图像编解码框架（macOS ImageIO 首次调用要付约 0.9 s 初始化）。
///
/// 两个应用在 `run()` 里调用一次：把系统解码/编码器的懒加载提前付掉，
/// 用户打开第一本漫画时第一页不会突然卡一下。非 macOS 上是空操作。
pub fn prewarm_image_codecs() {
    std::thread::spawn(comic_imaging::prewarm_native_codecs);
}
