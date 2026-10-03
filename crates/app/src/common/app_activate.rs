//! 把本应用的窗口带到前台（macOS 需要 AppKit 互操作；其余平台空实现）。
//!
//! 为什么需要它：书库「在访达中显示」会让 **Finder 成为最前台的应用**；之后书库把打开请求
//! 通过单实例通道转给已经在运行的阅读器时，阅读器只是换了内容、并没有被激活 —— 用户看到的
//! 还是 Finder 窗口（2026-10-03 用户反馈「用过一次在访达中显示，之后双击别的漫画都像是又
//! 在访达里显示了一遍」）。收到转发请求时主动激活一次即可。
//!
//! `unsafe` 只出现在本模块（与 `finder_open` / `about_panel` 同一约定），并且只做一次
//! 消息发送；拿不到主线程标记（不在 UI 线程）时只记日志、不 panic。

#![allow(unsafe_code)]

/// 把当前进程带到前台。非 macOS 上是空实现（窗口管理器一般会自己处理）。
pub fn bring_to_front() {
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSApplication;

        // NSApplication 只能在主线程使用：调用方是 Slint 的 UI 线程回调 / 定时器
        let Some(mtm) = MainThreadMarker::new() else {
            tracing::warn!("bring_to_front 不在主线程调用，已跳过");
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)] // `activate()` 只在 macOS 14+ 存在，这里要兼容 13
        app.activateIgnoringOtherApps(true);
        tracing::debug!("已请求把应用带到前台");
    }
}
