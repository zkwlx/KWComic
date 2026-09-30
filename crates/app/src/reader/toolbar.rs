//! 顶部工具栏的显隐状态机（`docs/06` READ-14）。
//!
//! 规则（2026-09-29 定稿，2026-09-30 按用户反馈调整唤回方式）：
//! - **只在全屏下自动隐藏**；窗口模式一直显示（`⌘⇧T` 手动收起仍然可用）；
//! - 自动收起后**只有指针进入窗口顶部条**才把它唤回来（`on_top_strip_hover`）：
//!   按键 / 翻页 / 滚动 / 在别处点击都不再弹出工具栏（用户 2026-09-30 反馈：
//!   全屏看漫画时按下一页会把顶栏弹出来，挡内容）；
//! - 用户手动收起的工具栏不会被自动唤出，要再按一次 `⌘⇧T`；
//! - 进出全屏都回到「显示」，并清掉手动状态。
//!
//! 数据来源：全屏状态、最近一次活动时间、用户的手动操作。
//! 消费方：`reader::app` 的看门狗与 `⌘⇧T` / `⌃⌘F` 处理函数（Rust 是 `show-toolbar` 的唯一写入方）。

#![deny(clippy::unwrap_used, clippy::panic)]

/// 空闲多久后自动收起工具栏（毫秒）。
pub const IDLE_MS: u64 = 2_000;

/// 鼠标移动判定阈值（点）：滤掉手抖与事件抖动，避免「轻轻动一下就唤出工具栏」。
pub const MOUSE_MOVE_EPSILON: f64 = 0.5;

/// 鼠标位置是否发生了变化（`previous` 为 `None` 表示刚开始采样，不算移动）。
pub fn mouse_moved(previous: Option<(f64, f64)>, current: (f64, f64)) -> bool {
    let Some(previous) = previous else {
        return false;
    };
    (current.0 - previous.0).abs() > MOUSE_MOVE_EPSILON
        || (current.1 - previous.1).abs() > MOUSE_MOVE_EPSILON
}

/// 工具栏可见性。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolbarVisibility {
    /// 显示（默认；窗口模式一直是这个状态）。
    #[default]
    Shown,
    /// 由看门狗自动收起：只有指针进入顶部条才会把它唤回来。
    AutoHidden,
    /// 用户手动收起（`⌘⇧T`）：不自动唤出，直到再次手动切换。
    ManualHidden,
}

impl ToolbarVisibility {
    pub fn is_visible(self) -> bool {
        matches!(self, Self::Shown)
    }

    /// 收到一次用户活动（按键 / 鼠标移动 / 滚动 / 点击 / 拖拽）。
    ///
    /// 只重置空闲倒计时（由调用方记 `last_activity_ms`）；**不**把自动收起的工具栏唤回来。
    pub fn on_activity(self) -> Self {
        self
    }

    /// 指针进入窗口顶部条（工具栏收起时空出来的那条热区）。
    ///
    /// 这是自动收起后唯一的唤回路径；手动收起的不受影响。
    pub fn on_top_strip_hover(self) -> Self {
        match self {
            Self::AutoHidden => Self::Shown,
            other => other,
        }
    }

    /// 看门狗每 tick 调一次：根据空闲时间决定是否自动收起。
    ///
    /// 只有「全屏 + 当前可见 + 空闲超过阈值」才收起；窗口模式永远不自动收起。
    pub fn tick(self, fullscreen: bool, idle_ms: u64) -> Self {
        if fullscreen && self.is_visible() && idle_ms >= IDLE_MS {
            Self::AutoHidden
        } else {
            self
        }
    }

    /// `⌘⇧T` / 菜单「显示 → 工具栏」：手动显隐。
    pub fn on_manual_toggle(self) -> Self {
        match self {
            Self::Shown | Self::AutoHidden => Self::ManualHidden,
            Self::ManualHidden => Self::Shown,
        }
    }

    /// 进入或退出全屏：一律回到显示（窗口模式不自动隐藏，全屏则重新开始计时）。
    pub fn on_fullscreen_change(self) -> Self {
        Self::Shown
    }
}

#[cfg(test)]
mod tests {
    // 测试里允许 expect / unwrap（同 crate 其他模块的做法）
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;

    #[test]
    fn mouse_movement_ignores_jitter_and_first_sample() {
        assert!(!mouse_moved(None, (100.0, 200.0)), "第一次采样只是建立基准");
        assert!(
            !mouse_moved(Some((100.0, 200.0)), (100.2, 200.3)),
            "抖动不算移动"
        );
        assert!(mouse_moved(Some((100.0, 200.0)), (101.0, 200.0)));
        assert!(mouse_moved(Some((100.0, 200.0)), (100.0, 199.0)));
    }

    #[test]
    fn windowed_mode_never_auto_hides() {
        assert_eq!(
            ToolbarVisibility::Shown.tick(false, 60_000),
            ToolbarVisibility::Shown
        );
        assert_eq!(
            ToolbarVisibility::Shown.tick(false, 0),
            ToolbarVisibility::Shown
        );
    }

    #[test]
    fn fullscreen_hides_only_after_the_idle_threshold() {
        assert_eq!(
            ToolbarVisibility::Shown.tick(true, 0),
            ToolbarVisibility::Shown
        );
        assert_eq!(
            ToolbarVisibility::Shown.tick(true, IDLE_MS - 1),
            ToolbarVisibility::Shown
        );
        assert_eq!(
            ToolbarVisibility::Shown.tick(true, IDLE_MS),
            ToolbarVisibility::AutoHidden
        );
    }

    #[test]
    fn activity_only_resets_timer_but_top_strip_reveals() {
        assert_eq!(
            ToolbarVisibility::AutoHidden.on_activity(),
            ToolbarVisibility::AutoHidden,
            "按键 / 点击 / 别处移动鼠标不再唤出工具栏"
        );
        assert_eq!(
            ToolbarVisibility::ManualHidden.on_activity(),
            ToolbarVisibility::ManualHidden
        );
        assert_eq!(
            ToolbarVisibility::AutoHidden.on_top_strip_hover(),
            ToolbarVisibility::Shown
        );
        assert_eq!(
            ToolbarVisibility::ManualHidden.on_top_strip_hover(),
            ToolbarVisibility::ManualHidden,
            "手动收起后移到顶部也不弹出（要 ⌘⇧T）"
        );
        assert_eq!(
            ToolbarVisibility::Shown.on_top_strip_hover(),
            ToolbarVisibility::Shown
        );
        // 已经隐藏时 tick 不会把状态改回去
        assert_eq!(
            ToolbarVisibility::AutoHidden.tick(true, 10_000),
            ToolbarVisibility::AutoHidden
        );
    }

    #[test]
    fn manual_toggle_and_fullscreen_changes() {
        assert_eq!(
            ToolbarVisibility::Shown.on_manual_toggle(),
            ToolbarVisibility::ManualHidden
        );
        assert_eq!(
            ToolbarVisibility::ManualHidden.on_manual_toggle(),
            ToolbarVisibility::Shown
        );
        assert_eq!(
            ToolbarVisibility::ManualHidden.on_fullscreen_change(),
            ToolbarVisibility::Shown,
            "进出全屏都恢复显示（并清掉手动状态）"
        );
        assert!(ToolbarVisibility::default().is_visible());
    }
}
