//! 状态条提示、后台线程回投提示与时间 / 像素比小工具。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。所有函数都能在后台线程调用：
//! 提示类内部走 `slint::invoke_from_event_loop` 回投，时间 / 像素比只读。

use super::*;

pub(super) fn set_status_toast(weak: &slint::Weak<ReaderWindow>, message: String) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_toast_text(SharedString::from(message));
        }
    });
}

/// 窗口的设备像素比（Retina = 2.0）；窗口已销毁时按 1.0。
pub(super) fn device_scale(ui: &slint::Weak<ReaderWindow>) -> f32 {
    ui.upgrade()
        .map(|ui| ui.window().scale_factor())
        .unwrap_or(1.0)
}

/// 当前 Unix 毫秒（只用于"多久没动"的差值，不参与持久化）。
pub(super) fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

pub(super) fn toast_async(weak: &slint::Weak<ReaderWindow>, message: String) {
    tracing::warn!("{message}");
    set_status_toast(weak, message);
}
