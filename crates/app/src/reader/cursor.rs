//! 全屏空闲时隐藏鼠标指针（用户 2026-10-01）。
//!
//! 规则：**只有全屏**、且鼠标 / 键盘都空闲超过 [`CURSOR_IDLE_MS`] 才隐藏；下一次鼠标移动
//! 由系统自动恢复。为什么不写成 Slint 的 `mouse-cursor: none`：Slint 只在**指针事件**里重算
//! 光标（`i-slint-core` 的 `MouseInputState.cursor` 只在鼠标事件到达时比较 / 下发），
//! 鼠标不动时改属性不会生效——所以走 macOS 原生的 `NSCursor.setHiddenUntilMouseMoves:`，
//! 它天生就是「隐藏到下一次鼠标移动为止」的语义。
//!
//! 数据来源：全屏状态 + 空闲毫秒（由 `reader::app` 的看门狗传入）。
//! 消费方：`reader::app` 的工具栏看门狗（在 UI 线程调用，AppKit 要求主线程）。

#![deny(clippy::unwrap_used, clippy::panic)]

/// 空闲多久后隐藏指针（毫秒）。与工具栏自动收起同档（2s）：两者一起发生，观感一致。
pub const CURSOR_IDLE_MS: u64 = 2_000;

/// 是否该隐藏指针：全屏 + 空闲到阈值 + 本轮空闲还没隐藏过（避免每 250ms 重复调 AppKit）。
pub fn should_hide(fullscreen: bool, idle_ms: u64, already_hidden: bool) -> bool {
    fullscreen && !already_hidden && idle_ms >= CURSOR_IDLE_MS
}

#[cfg(target_os = "macos")]
pub fn hide_until_mouse_moves() {
    objc2_app_kit::NSCursor::setHiddenUntilMouseMoves(true);
}

/// 非 macOS：不做任何事（其它平台暂无「隐藏到下一次移动」的等价 API）。
#[cfg(not(target_os = "macos"))]
pub fn hide_until_mouse_moves() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_only_in_fullscreen_after_idle_and_once_per_idle_window() {
        assert!(!should_hide(false, 60_000, false), "窗口模式不动指针");
        assert!(!should_hide(true, CURSOR_IDLE_MS - 1, false), "还没到阈值");
        assert!(
            should_hide(true, CURSOR_IDLE_MS, false),
            "全屏空闲到点要隐藏"
        );
        assert!(
            !should_hide(true, 60_000, true),
            "同一段空闲里只隐藏一次（鼠标一动标志位就复位）"
        );
    }
}
