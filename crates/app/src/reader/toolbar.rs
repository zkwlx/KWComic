//! 顶部工具栏 / 底栏的显隐状态机（`docs/06` READ-14）。
//!
//! 规则（2026-10-01 按用户要求简化）：
//! - **全屏：默认完全不显示**（顶部工具栏与底部 bar 一起收掉，进全屏即隐藏），
//!   想看就按 `⌘⇧T`（或菜单「显示/隐藏工具栏」）临时唤出——唤出后空闲 `IDLE_MS` 会再次自动收起；
//! - 窗口模式：一直显示；`⌘⇧T` 手动收起后不再自动弹出（要再按一次）；
//! - 进出全屏都重置：进全屏 = 隐藏，回窗口 = 显示。
//!
//! 鼠标出口（2026-10-04 用户要求补回）：全屏下工具栏与底栏都不显示，只剩右键菜单能操作，
//! 鼠标用户没法切换阅读模式。现在有两条鼠标路径：
//! - 右键菜单里的「显示/隐藏工具栏」（全屏时才列，点一下临时唤出）；
//! - **屏幕最顶端的 4px 热区**（`reader.slint`）——指针真的顶到边缘才唤出。
//!   2026-10-01 去掉的是「整个工具栏高度都能唤出」的宽热区（鼠标随手一划就弹），
//!   这里收窄成 4px，并要求指针确实到达屏幕边缘，避免误触。
//!
//! 数据来源：全屏状态、最近一次活动时间、用户的手动操作。
//! 消费方：`reader::app` 的看门狗与 `⌘⇧T` / `⌃⌘F` 处理函数（Rust 是 `show-toolbar` 的唯一写入方）。

#![deny(clippy::unwrap_used, clippy::panic)]

/// 空闲多久后自动收起工具栏（毫秒）。
pub const IDLE_MS: u64 = 2_000;

/// 鼠标移动判定阈值（点）：滤掉手抖与事件抖动，避免「轻轻动一下就重置空闲计时」。
pub const MOUSE_MOVE_EPSILON: f64 = 0.5;

/// 鼠标位置是否发生了变化（`previous` 为 `None` 表示刚开始采样，不算移动）。
pub fn mouse_moved(previous: Option<(f64, f64)>, current: (f64, f64)) -> bool {
    let Some(previous) = previous else {
        return false;
    };
    (current.0 - previous.0).abs() > MOUSE_MOVE_EPSILON
        || (current.1 - previous.1).abs() > MOUSE_MOVE_EPSILON
}

/// 工具栏可见性（两个状态就够了：显示 / 隐藏）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolbarVisibility {
    /// 显示（默认；窗口模式一直是这个状态）。
    #[default]
    Shown,
    /// 隐藏：全屏默认、或用户在窗口模式手动收起。
    Hidden,
}

impl ToolbarVisibility {
    pub fn is_visible(self) -> bool {
        matches!(self, Self::Shown)
    }

    /// 用户活动（按键 / 鼠标移动 / 滚动 / 点击 / 拖拽）：只重置空闲倒计时，不改显隐。
    pub fn on_activity(self) -> Self {
        self
    }

    /// 看门狗每 tick 调一次：全屏下**用户临时唤出的**工具栏空闲后再次收起。
    ///
    /// 窗口模式永不自动收起（那里的「隐藏」是用户手动按 `⌘⇧T` 的结果，要手动恢复）。
    pub fn tick(self, fullscreen: bool, idle_ms: u64) -> Self {
        if fullscreen && self.is_visible() && idle_ms >= IDLE_MS {
            Self::Hidden
        } else {
            self
        }
    }

    /// `⌘⇧T` / 菜单「显示 → 工具栏」：手动显隐。
    pub fn on_manual_toggle(self) -> Self {
        match self {
            Self::Shown => Self::Hidden,
            Self::Hidden => Self::Shown,
        }
    }

    /// 全屏顶部 4px 热区被指针碰到：唤出工具栏（只负责显示；隐藏仍交给看门狗的空闲倒计时）。
    ///
    /// 与 `on_manual_toggle` 的区别：热区**不会**把已经显示的工具栏收起来——
    /// 指针在热区里反复移动不该把工具栏切没了。
    pub fn on_hot_zone(self) -> Self {
        Self::Shown
    }

    /// 进入或退出全屏：进全屏 = 隐藏（不显示顶部工具栏与底部 bar），回窗口 = 显示。
    pub fn on_fullscreen_change(self, fullscreen: bool) -> Self {
        if fullscreen {
            Self::Hidden
        } else {
            Self::Shown
        }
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
        assert_eq!(
            ToolbarVisibility::Hidden.tick(false, 60_000),
            ToolbarVisibility::Hidden,
            "窗口模式手动收起后不会被看门狗改动"
        );
    }

    #[test]
    fn fullscreen_hides_the_summoned_toolbar_after_the_idle_threshold() {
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
            ToolbarVisibility::Hidden,
            "全屏临时唤出（⌘⇧T）后空闲 2s 再收起"
        );
        assert_eq!(
            ToolbarVisibility::Hidden.tick(true, 10_000),
            ToolbarVisibility::Hidden,
            "已经隐藏时 tick 不会把状态改回去"
        );
    }

    #[test]
    fn activity_only_resets_the_timer() {
        assert_eq!(
            ToolbarVisibility::Hidden.on_activity(),
            ToolbarVisibility::Hidden,
            "按键 / 鼠标移动不会把工具栏弹出来"
        );
        assert_eq!(
            ToolbarVisibility::Shown.on_activity(),
            ToolbarVisibility::Shown
        );
    }

    #[test]
    fn manual_toggle_and_fullscreen_changes() {
        assert_eq!(
            ToolbarVisibility::Shown.on_manual_toggle(),
            ToolbarVisibility::Hidden
        );
        assert_eq!(
            ToolbarVisibility::Hidden.on_manual_toggle(),
            ToolbarVisibility::Shown
        );
        assert_eq!(
            ToolbarVisibility::Shown.on_fullscreen_change(true),
            ToolbarVisibility::Hidden,
            "进全屏：顶部工具栏与底部 bar 都收掉（用户 2026-10-01 要求）"
        );
        assert_eq!(
            ToolbarVisibility::Hidden.on_fullscreen_change(false),
            ToolbarVisibility::Shown,
            "回窗口模式：恢复显示"
        );
        assert!(ToolbarVisibility::default().is_visible());
    }

    #[test]
    fn hot_zone_only_reveals() {
        assert_eq!(
            ToolbarVisibility::Hidden.on_hot_zone(),
            ToolbarVisibility::Shown,
            "热区把隐藏的工具栏唤出来"
        );
        assert_eq!(
            ToolbarVisibility::Shown.on_hot_zone(),
            ToolbarVisibility::Shown,
            "已经显示时热区不会把它切没（与手动切换区分开）"
        );
    }
}
