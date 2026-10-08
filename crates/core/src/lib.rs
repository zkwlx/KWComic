//! KWComic 共享核心：错误模型、设置存储、原子写辅助、路径与 panic 兜底。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod clock;
pub mod error;
pub mod fs;
pub mod http;
pub mod open_channel;
pub mod panic;
pub mod paths;
pub mod settings;
