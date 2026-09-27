//! 主窗口的初始布局（书库与阅读器共用）。
//!
//! 数据来源：当前显示器的 `work_area`（Tauri 的 Monitor 已扣掉菜单栏与 Dock）。
//! 消费方：两个应用的 `setup`，在首次显示主窗口时调用一次。

use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow};

/// 把窗口铺满当前显示器的可用区域（菜单栏 / Dock 之外）。
///
/// 为什么不用配置里的 `maximized: true`：macOS 的 zoom 会沿用窗口上一次的「标准框」，
/// 与 `center` 组合时可能把窗口推出屏幕（实测书库窗口 `X=203 + 宽 1846 > 屏宽 1920`）。
/// 直接按 `work_area` 定位与取尺寸是确定性的；用户之后仍可自由缩放、双击标题栏 zoom。
///
/// 返回是否找到了显示器：没找到时保持配置尺寸，仍由调用方决定显示时机。
pub fn apply_work_area(window: &WebviewWindow) -> tauri::Result<bool> {
    let monitor = match window.current_monitor()? {
        Some(monitor) => Some(monitor),
        None => window.primary_monitor()?,
    };
    let Some(monitor) = monitor else {
        return Ok(false);
    };
    let area = monitor.work_area();
    window.set_position(PhysicalPosition::new(area.position.x, area.position.y))?;
    window.set_size(PhysicalSize::new(area.size.width, area.size.height))?;
    tracing::debug!(
        x = area.position.x,
        y = area.position.y,
        width = area.size.width,
        height = area.size.height,
        "主窗口铺满显示器可用区域"
    );
    Ok(true)
}
