//! 点击区域与鼠标模式（`docs/06` READ-12）。
//!
//! 数据来源：Slint 侧页面区的点击（横向比例 + 双击）；设置 `mouseMode`
//! （`clickZones` 默认 / `buttons`）。消费方：单页 / 双页模式下的翻页、工具栏开关与缩放切换。
//!
//! 拖动与点击的仲裁：页面区的 `TouchArea` 放在 `Flickable` 里，Slint 内置的
//! 「移动超过 8px 转成拖动」逻辑会让拖动平移不产生点击；未放大时 Flickable 不参与仲裁，
//! 由 Slint 侧的 5px 阈值兜底（`docs/06` READ-12 的边界）。
//!
//! 双击 = 缩放切换：Slint 的 `clicked` 在双击的两次点击上都会触发（第二次还额外触发
//! `double-clicked`），所以第一次单击时记下「翻页前的页码」，双击回调里撤回去再切缩放
//! （两个回调在同一个输入事件里，用户看不到中间那一帧）。

use super::*;

/// 页面区单击的横向分区：中间 20% 切换工具栏，其余左右半边翻页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PageClickZone {
    /// 阅读方向的上一页（LTR = 左半屏，RTL = 右半屏）。
    Previous,
    /// 阅读方向的下一页（LTR = 右半屏，RTL = 左半屏）。
    Next,
    /// 中间 20%：切换工具栏（全屏下是临时唤出，与 ⌘⇧T 同一状态机）。
    ToggleToolbar,
}

/// 单击落在哪个分区（纯函数）：`right_to_left` 时左右互换（漫画 RTL 的「下一页」在左边）。
pub(super) fn page_click_zone(x_fraction: f32, right_to_left: bool) -> PageClickZone {
    if (0.4..0.6).contains(&x_fraction) {
        return PageClickZone::ToggleToolbar;
    }
    let left_half = x_fraction < 0.4;
    match (left_half, right_to_left) {
        (true, false) | (false, true) => PageClickZone::Previous,
        (false, false) | (true, true) => PageClickZone::Next,
    }
}

/// 一次单击的记录：双击撤销要「第一次单击前的页码」。
#[derive(Debug, Clone, Copy)]
pub(super) struct PageClickRecord {
    pub zone: PageClickZone,
    pub page_before: u32,
    pub at: std::time::Instant,
}

/// 双击窗口（与 Slint 的 click interval 同量级；超过就按两次独立单击处理）。
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(500);

impl App {
    /// 页面区单击：`clickZones` 模式才翻页 / 切工具栏。
    pub(super) fn page_clicked(self: &Rc<Self>, x_fraction: f32) {
        if !self.click_zones_enabled() {
            return;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let right_to_left = self
            .current()
            .map(|current| current.layout.direction == ReadingDirection::RightToLeft)
            .unwrap_or(false);
        let zone = page_click_zone(x_fraction, right_to_left);
        let page_before = ui.get_page_index().max(1) as u32;
        if let Ok(mut slot) = self.inner.page_click.lock() {
            let within_window = slot
                .as_ref()
                .map(|record| record.at.elapsed() < DOUBLE_CLICK_WINDOW)
                .unwrap_or(false);
            match slot.as_mut() {
                // 双击的第二次单击：沿用第一次的记录（`page_before` 必须是第一击前的页码）
                Some(record) if within_window => record.at = std::time::Instant::now(),
                _ => {
                    *slot = Some(PageClickRecord {
                        zone,
                        page_before,
                        at: std::time::Instant::now(),
                    });
                }
            }
        }
        match zone {
            PageClickZone::Previous => self.step_page(-1),
            PageClickZone::Next => self.step_page(1),
            PageClickZone::ToggleToolbar => self.toggle_toolbar_visibility(),
        }
    }

    /// 页面区双击：撤回双击里两次单击的翻页，再在「适配整页 ↔ 2×」之间切换。
    pub(super) fn page_double_clicked(self: &Rc<Self>) {
        if !self.click_zones_enabled() {
            return;
        }
        let record = self
            .inner
            .page_click
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        let Some(record) = record else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        // 中间条两次单击的工具栏开关本来就会互相抵消，不用再撤
        if record.zone != PageClickZone::ToggleToolbar {
            if ui.get_show_end_prompt() {
                ui.set_show_end_prompt(false);
            }
            if (ui.get_page_index().max(1) as u32) != record.page_before {
                self.goto_page(record.page_before);
            }
        }
        let zoom = ui.get_zoom();
        self.set_zoom(if zoom > 1.02 { 1.0 } else { 2.0 });
        tracing::debug!(zoom = ui.get_zoom(), "双击切换缩放");
    }

    /// `mouseMode == clickZones` 时才响应页面点击（`buttons` 模式左键留给拖拽）。
    fn click_zones_enabled(&self) -> bool {
        self.settings.borrow().value().mouse_mode == "clickZones"
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// 4 种方向 × 3 个分区（READ-12 验收口径）。
    #[test]
    fn zones_flip_with_reading_direction() {
        // LTR：左 = 上一页，右 = 下一页
        assert_eq!(page_click_zone(0.1, false), PageClickZone::Previous);
        assert_eq!(page_click_zone(0.9, false), PageClickZone::Next);
        // RTL（漫画）：左右互换
        assert_eq!(page_click_zone(0.1, true), PageClickZone::Next);
        assert_eq!(page_click_zone(0.9, true), PageClickZone::Previous);
        // 中间 20%（40%–60%）切换工具栏
        assert_eq!(page_click_zone(0.5, false), PageClickZone::ToggleToolbar);
        assert_eq!(page_click_zone(0.5, true), PageClickZone::ToggleToolbar);
    }

    /// 分区边界：40% / 60% 是工具栏条的两端（含端点）；外侧第一像素就是翻页区。
    #[test]
    fn zone_boundaries_are_stable() {
        assert_eq!(page_click_zone(0.399, false), PageClickZone::Previous);
        assert_eq!(page_click_zone(0.401, false), PageClickZone::ToggleToolbar);
        assert_eq!(page_click_zone(0.599, false), PageClickZone::ToggleToolbar);
        assert_eq!(page_click_zone(0.601, false), PageClickZone::Next);
        assert_eq!(page_click_zone(0.0, false), PageClickZone::Previous);
        assert_eq!(page_click_zone(1.0, false), PageClickZone::Next);
    }
}
