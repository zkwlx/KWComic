//! Comic Suite 共享核心：错误模型、设置存储、文件抽象、任务与日志。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod clock;
pub mod error;
pub mod fs;
pub mod i18n;
pub mod jobs;
pub mod logging;
pub mod open_channel;
pub mod panic;
pub mod paths;
pub mod settings;
