//! 平铺模式排版（`docs/06` READ-29）。
//!
//! 规则（用户 2026-09-29 提出）：窗口平均分成**上下两条带**；页按顺序**从左到右、从上到下**填，
//! 每页按带高缩放（宽按比例），装不下就换到下一带；一屏 = 两条带。窗口尺寸变了重算，
//! 目标是「尽可能多、尽可能大」地展示漫画页，用于快速浏览。
//!
//! 数据来源：视口尺寸（逻辑像素）+ 逐页高宽比（`SessionManager::page_sizes`，缺失时用 1.4 兜底）。
//! 消费方：`reader::app` 的 `refresh_tile` 把它写进 `ReaderWindow.tile-items`。

// 测试里允许 expect（同 crate 其他模块的做法）
#![deny(clippy::unwrap_used, clippy::panic)]

/// 一页在平铺屏里的位置（逻辑像素，相对页面区左上角）。
#[derive(Debug, Clone, PartialEq)]
pub struct TilePlacement {
    pub page: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// 一屏平铺结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TileScreen {
    pub placements: Vec<TilePlacement>,
}

impl TileScreen {
    pub fn pages(&self) -> Vec<u32> {
        self.placements.iter().map(|item| item.page).collect()
    }

    /// 屏幕里第一页 / 最后一页（用于导航与页码提示）。
    pub fn range(&self) -> Option<(u32, u32)> {
        let first = self.placements.first()?.page;
        let last = self.placements.last()?.page;
        Some((first, last))
    }
}

/// 计算从 `start` 页开始的一屏平铺。
///
/// - `ratios(page)` 返回该页的「高 / 宽」（>0；缺失时调用方给 1.4）；
/// - `viewport` 是页面区的逻辑尺寸；
/// - 页与页、带与带之间留 `gap`。
///
/// 每页先按带高缩放；如果这样算出来比窗口还宽（超宽页），就改成按窗口宽缩放（居中在带里）——
/// 这样「尽可能大」的同时不会横向溢出。
pub fn layout_screen(
    start: u32,
    page_count: u32,
    viewport: (f32, f32),
    gap: f32,
    ratio_of: impl Fn(u32) -> f32,
) -> TileScreen {
    let (width, height) = viewport;
    if page_count == 0 || width < 32.0 || height < 32.0 || start == 0 || start > page_count {
        return TileScreen::default();
    }
    let band_height = ((height - gap) / 2.0).max(16.0);
    let mut placements = Vec::new();
    let mut page = start;
    for band in 0..2 {
        let y = band as f32 * (band_height + gap);
        let mut x = 0.0f32;
        let mut placed_in_band = 0usize;
        while page <= page_count {
            let ratio = {
                let value = ratio_of(page);
                if value.is_finite() && value > 0.05 {
                    value
                } else {
                    1.4
                }
            };
            // 按带高缩放；超宽页退回按窗口宽缩放
            let mut page_width = band_height / ratio;
            let mut page_height = band_height;
            if page_width > width {
                page_width = width;
                page_height = width * ratio;
            }
            let needed = if placed_in_band == 0 {
                page_width
            } else {
                gap + page_width
            };
            if placed_in_band > 0 && x + needed > width {
                break;
            }
            placements.push(TilePlacement {
                page,
                x,
                y,
                width: page_width,
                // 窄页在带里垂直居中
                height: page_height.min(band_height),
            });
            x += needed;
            placed_in_band += 1;
            page += 1;
        }
        if page > page_count {
            break;
        }
    }
    TileScreen { placements }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn portrait(_page: u32) -> f32 {
        1.5
    }

    #[test]
    fn fills_two_bands_left_to_right_then_top_to_bottom() {
        // 视口 800×600：带高 (600-8)/2 = 296，竖版页宽 = 296/1.5 ≈ 197.3；
        // 一带 3 页（197.3*3 + 8*2 = 608 ≤ 800，第 4 页要 813 > 800）→ 两条带共 6 页
        let screen = layout_screen(1, 20, (800.0, 600.0), 8.0, portrait);
        let pages = screen.pages();
        assert_eq!(pages, vec![1, 2, 3, 4, 5, 6], "两带各 3 页：{pages:?}");
        let first = &screen.placements[0];
        assert_eq!((first.x, first.y), (0.0, 0.0));
        assert!((first.width - 296.0 / 1.5).abs() < 0.01);
        let second = &screen.placements[1];
        assert!(second.x > first.x, "带内从左到右");
        let second_band = &screen.placements[3];
        assert_eq!(second_band.page, 4, "第 4 页换到第二条带");
        assert!(second_band.y > first.y, "第二条带在下面");
        assert_eq!(second_band.x, 0.0, "第二条带也从左边开始");
    }

    #[test]
    fn wider_window_shows_more_and_larger_pages() {
        let narrow = layout_screen(1, 50, (600.0, 600.0), 8.0, portrait);
        let wide = layout_screen(1, 50, (1600.0, 600.0), 8.0, portrait);
        assert!(
            wide.placements.len() > narrow.placements.len(),
            "窗口更宽 → 一屏装更多页（{} vs {}）",
            wide.placements.len(),
            narrow.placements.len()
        );
        assert!(
            (wide.placements[0].width - narrow.placements[0].width).abs() < 0.01,
            "页高由带高决定，窗口变宽页不变大（占比更大）"
        );
    }

    #[test]
    fn taller_window_makes_pages_bigger() {
        let short = layout_screen(1, 50, (800.0, 400.0), 8.0, portrait);
        let tall = layout_screen(1, 50, (800.0, 1000.0), 8.0, portrait);
        assert!(tall.placements[0].width > short.placements[0].width);
    }

    #[test]
    fn very_wide_page_is_clamped_to_window_width() {
        let screen = layout_screen(1, 4, (800.0, 600.0), 8.0, |page| {
            if page == 2 { 0.2 } else { 1.5 } // 第 2 页是 5:1 的超宽页
        });
        let wide = screen
            .placements
            .iter()
            .find(|item| item.page == 2)
            .expect("第 2 页");
        assert_eq!(wide.width, 800.0, "超宽页按窗口宽封顶");
        assert!(wide.x == 0.0 && wide.y > 0.0);
    }

    #[test]
    fn last_screen_stops_at_page_count() {
        let screen = layout_screen(18, 20, (800.0, 600.0), 8.0, portrait);
        assert_eq!(screen.pages(), vec![18, 19, 20]);
        assert_eq!(screen.range(), Some((18, 20)));
        assert!(
            layout_screen(0, 20, (800.0, 600.0), 8.0, portrait)
                .placements
                .is_empty()
        );
        assert!(
            layout_screen(1, 0, (800.0, 600.0), 8.0, portrait)
                .placements
                .is_empty()
        );
    }
}
