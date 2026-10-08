//! 跨页拆分（`docs/06` READ-32 附，docs/17 #9 后半）：单页模式下把横向页按左右两半显示。
//!
//! 数据来源：`wide_pages::detect` 的横向页集合（与「宽页独占一屏」共用）与会话内状态
//! `page_half`（0 = 整页 / 1 = 第一半 / 2 = 第二半）。消费方：`App::step_page` 的半页步进、
//! `render::submit_unit` 的交付区域（复用切片管线）与底部条提示。
//!
//! 纯函数集中在 `split_step` / `half_region` / `half_side_label`（单测覆盖 LTR / RTL 两组）。

use super::*;

impl App {
    /// 设置当前半页（0/1/2）并刷新底部条提示（READ-32 附）。
    ///
    /// 半页只是显示方式：进度 / 书签 / 缩略图都仍按物理页记录。
    pub(super) fn set_page_half(self: &Rc<Self>, half: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let half = half.clamp(0, 2);
        let direction = self
            .current()
            .map(|current| current.layout.direction)
            .unwrap_or(ReadingDirection::LeftToRight);
        let side = half_side_label(direction, half).unwrap_or_default();
        ui.set_page_half(half);
        ui.set_page_half_side(SharedString::from(side));
    }
}

/// 半页步进的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SplitStep {
    /// 停在本页，切到指定的半页（1 / 2）。
    Half(i32),
    /// 本页的两半都翻完了：交给物理翻页（`App::step_page` 的既有逻辑）。
    WholePage,
}

/// 单页模式下横向页的半页步进（`delta` 与 `step_page` 同口径：正 = 阅读方向往后）。
pub(super) fn split_step(
    enabled: bool,
    single_mode: bool,
    wide_page: bool,
    half: i32,
    delta: i32,
) -> SplitStep {
    if !enabled || !single_mode || !wide_page {
        return SplitStep::WholePage;
    }
    if delta > 0 {
        return match half.clamp(0, 2) {
            0 => SplitStep::Half(1),
            1 => SplitStep::Half(2),
            _ => SplitStep::WholePage,
        };
    }
    match half.clamp(0, 2) {
        2 => SplitStep::Half(1),
        1 => SplitStep::Half(0),
        _ => SplitStep::WholePage,
    }
}

/// 半页的交付区域（相对旋转 / 滤镜 / 裁边之后的整页）：`half` 1 = 阅读方向的第一半。
///
/// 阅读方向决定左右：LTR 先左半（x 0..0.5）、RTL 先右半（x 0.5..1）。
pub(super) fn half_region(direction: ReadingDirection, half: i32) -> NormalizedRegion {
    let right_to_left = direction == ReadingDirection::RightToLeft;
    let first_left = !right_to_left;
    let left = if half <= 1 { first_left } else { !first_left };
    NormalizedRegion {
        x: if left { 0.0 } else { 0.5 },
        y: 0.0,
        width: 0.5,
        height: 1.0,
    }
}

/// 底部条的半页提示（`half` 0 = 整页 → `None`）。
pub(super) fn half_side_label(direction: ReadingDirection, half: i32) -> Option<String> {
    let region = half_region(direction, half.clamp(1, 2));
    match half.clamp(0, 2) {
        1 | 2 => Some(if region.x <= 0.0 {
            crate::tr!("左半")
        } else {
            crate::tr!("右半")
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn split_step_walks_both_halves_then_hands_over_to_paging() {
        let ltr = |half, delta| split_step(true, true, true, half, delta);
        assert_eq!(ltr(0, 1), SplitStep::Half(1), "往后：整页 → 第一半");
        assert_eq!(ltr(1, 1), SplitStep::Half(2), "往后：第一半 → 第二半");
        assert_eq!(ltr(2, 1), SplitStep::WholePage, "两半翻完 → 物理翻页");
        assert_eq!(ltr(0, -1), SplitStep::WholePage, "往前：整页 → 上一页");
        assert_eq!(ltr(1, -1), SplitStep::Half(0), "往前：第一半 → 整页");
        assert_eq!(ltr(2, -1), SplitStep::Half(1), "往前：第二半 → 第一半");
    }

    #[test]
    fn split_step_is_inert_when_disabled_or_not_applicable() {
        assert_eq!(
            split_step(false, true, true, 1, 1),
            SplitStep::WholePage,
            "开关关着不拆"
        );
        assert_eq!(
            split_step(true, false, true, 1, 1),
            SplitStep::WholePage,
            "双页 / 连续 / 平铺不拆"
        );
        assert_eq!(
            split_step(true, true, false, 1, 1),
            SplitStep::WholePage,
            "竖版页不拆"
        );
    }

    #[test]
    fn half_regions_follow_reading_direction() {
        let ltr_first = half_region(ReadingDirection::LeftToRight, 1);
        let ltr_second = half_region(ReadingDirection::LeftToRight, 2);
        assert_eq!(ltr_first.x, 0.0, "LTR 先左半");
        assert_eq!(ltr_second.x, 0.5, "LTR 后右半");
        let rtl_first = half_region(ReadingDirection::RightToLeft, 1);
        let rtl_second = half_region(ReadingDirection::RightToLeft, 2);
        assert_eq!(rtl_first.x, 0.5, "RTL 先右半");
        assert_eq!(rtl_second.x, 0.0, "RTL 后左半");
        for region in [ltr_first, ltr_second, rtl_first, rtl_second] {
            assert_eq!((region.y, region.width, region.height), (0.0, 0.5, 1.0));
        }
    }

    #[test]
    fn side_labels_match_the_visible_half() {
        assert_eq!(half_side_label(ReadingDirection::LeftToRight, 0), None);
        assert_eq!(
            half_side_label(ReadingDirection::LeftToRight, 1).as_deref(),
            Some("左半")
        );
        assert_eq!(
            half_side_label(ReadingDirection::LeftToRight, 2).as_deref(),
            Some("右半")
        );
        assert_eq!(
            half_side_label(ReadingDirection::RightToLeft, 1).as_deref(),
            Some("右半")
        );
        assert_eq!(
            half_side_label(ReadingDirection::RightToLeft, 2).as_deref(),
            Some("左半")
        );
    }
}
