//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：状态条与轻提示
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::lifecycle::*;
#[allow(unused_imports)]
use super::metadata::*;
#[allow(unused_imports)]
use super::refresh::*;
#[allow(unused_imports)]
use super::rows::*;
#[allow(unused_imports)]
use super::scan::*;
#[allow(unused_imports)]
use super::selection::*;
#[allow(unused_imports)]
use super::sidebar::*;
#[allow(unused_imports)]
use super::stats::*;
#[allow(unused_imports)]
use super::taxonomy::*;
#[allow(unused_imports)]
use super::view::*;
use super::*;

pub(super) fn status_line(inner: &Arc<Inner>) -> String {
    let counts = inner
        .counts
        .lock()
        .ok()
        .and_then(|counts| *counts)
        .unwrap_or_default();
    match inner.library.lock().ok().and_then(|slot| slot.clone()) {
        Some(info) => crate::tr!(
            "{} · 共 {} 部 · 未读 {} · 在读 {} · 收藏 {} · 缺失 {} · 目录 {}",
            info.name,
            info.comic_count,
            counts.unread,
            counts.in_progress,
            counts.favorites,
            counts.missing,
            info.folder_count
        ),
        None => crate::tr!("未打开漫画库"),
    }
}

pub(super) fn set_status(weak: &slint::Weak<AppWindow>, text: impl Into<String>) {
    let text: String = text.into();
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status_text(SharedString::from(text));
        }
    });
}

pub(super) fn set_toast(weak: &slint::Weak<AppWindow>, message: String) {
    tracing::info!("{message}");
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_toast_text(SharedString::from(message));
        }
    });
}

/// 后台线程里的错误提示（顺带写日志）。
pub(super) fn toast_async(weak: &slint::Weak<AppWindow>, message: String) {
    tracing::warn!("{message}");
    set_toast(weak, message);
}

pub(super) fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
