//! 平铺模式排版（`docs/06` READ-29）。
//!
//! 规则（用户 2026-09-29 提出）：窗口平均分成**上下两条带**；页按顺序**从左到右、从上到下**填，
//! 每页按带高缩放（宽按比例），装不下就换到下一带；一屏 = 两条带。窗口尺寸变了重算，
//! 目标是「尽可能多、尽可能大」地展示漫画页，用于快速浏览。每条带在视口内**水平居中**；
//! 一屏只用得到一条带时（末屏或整本页数少），整块内容**垂直居中**。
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

/// 某一页所在「一屏」的起始页（1 起；空库 / 越界返回 1）。
///
/// 一屏的页数与页码不是固定倍数关系（每页宽度不同），只能从第 1 页往后铺屏。
pub fn screen_start(
    page: u32,
    page_count: u32,
    viewport: (f32, f32),
    gap: f32,
    ratio_of: impl Fn(u32) -> f32,
) -> u32 {
    let mut start = 1u32;
    loop {
        let Some((_, last)) = layout_screen(start, page_count, viewport, gap, &ratio_of).range()
        else {
            return page.max(1);
        };
        if page <= last || last >= page_count {
            return start;
        }
        start = last + 1;
    }
}

/// 上一屏的起始页（已经在第一屏时返回 1）。
pub fn previous_screen_start(
    start: u32,
    page_count: u32,
    viewport: (f32, f32),
    gap: f32,
    ratio_of: impl Fn(u32) -> f32,
) -> u32 {
    if start <= 1 {
        return 1;
    }
    let mut candidate = 1u32;
    loop {
        let Some((_, last)) =
            layout_screen(candidate, page_count, viewport, gap, &ratio_of).range()
        else {
            return 1;
        };
        if last + 1 >= start || last >= page_count {
            return candidate;
        }
        candidate = last + 1;
    }
}

/// 相邻屏的起始页列表（先向后、再向前，各 `screens` 屏）：平铺模式预取用。
///
/// 只返回真实存在的屏；同一屏不会重复。
pub fn adjacent_screen_starts(
    start: u32,
    page_count: u32,
    viewport: (f32, f32),
    gap: f32,
    ratio_of: impl Fn(u32) -> f32,
    screens: u32,
) -> Vec<u32> {
    let mut starts = Vec::new();
    if page_count == 0 || screens == 0 || start == 0 || start > page_count {
        return starts;
    }
    let mut cursor = start;
    for _ in 0..screens {
        let Some((_, last)) = layout_screen(cursor, page_count, viewport, gap, &ratio_of).range()
        else {
            break;
        };
        if last >= page_count {
            break;
        }
        cursor = last + 1;
        starts.push(cursor);
    }
    let mut cursor = start;
    for _ in 0..screens {
        let previous = previous_screen_start(cursor, page_count, viewport, gap, &ratio_of);
        if previous >= cursor {
            break;
        }
        starts.push(previous);
        cursor = previous;
    }
    starts
}

/// 计算从 `start` 页开始的一屏平铺。
///
/// - `ratios(page)` 返回该页的「高 / 宽」（>0；缺失时调用方给 1.4）；
/// - `viewport` 是页面区的逻辑尺寸；
/// - 页与页、带与带之间留 `gap`。
///
/// 每页先按带高缩放；如果这样算出来比窗口还宽（超宽页），就改成按窗口宽缩放（居中在带里）——
/// 这样「尽可能大」的同时不会横向溢出。
///
/// 排完（最多两条带）之后还会**整体再缩一次**，让内容至少占满窗口的一个方向
/// （2026-09-30 用户要求：页数少 / 只剩一行时也要尽量铺满，不要缩在半空）：
/// 缩放系数取 `min(视口宽 / 最宽带，视口高 / 整块高)`，因此宽或高必有一个被填满。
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

    // 第一遍：按「两条带、每页按带高等比缩放」贪心铺页（这一步决定一屏里放哪几页）
    let mut bands: Vec<Vec<(u32, f32, f32)>> = Vec::new();
    let mut page = start;
    for _ in 0..2 {
        let mut band_pages: Vec<(u32, f32, f32)> = Vec::new();
        let mut row_width = 0.0f32;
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
            let needed = if band_pages.is_empty() {
                page_width
            } else {
                row_width + gap + page_width
            };
            if !band_pages.is_empty() && needed > width {
                break;
            }
            band_pages.push((page, page_width, page_height));
            row_width = needed;
            page += 1;
        }
        if band_pages.is_empty() {
            break;
        }
        bands.push(band_pages);
        if page > page_count {
            break;
        }
    }

    // 第二遍：整块缩放 + 居中（窄页在带内垂直居中；只用到一条带时整块也垂直居中）
    let row_widths: Vec<f32> = bands
        .iter()
        .map(|pages| {
            pages
                .iter()
                .map(|(_, page_width, _)| *page_width)
                .sum::<f32>()
                + gap * (pages.len() - 1) as f32
        })
        .collect();
    let row_heights: Vec<f32> = bands
        .iter()
        .map(|pages| {
            pages
                .iter()
                .map(|(_, _, page_height)| *page_height)
                .fold(0.0, f32::max)
        })
        .collect();
    let block_height = row_heights.iter().sum::<f32>() + gap * (bands.len() - 1) as f32;
    let widest_row = row_widths.iter().copied().fold(0.0, f32::max);
    let scale = (width / widest_row).min(height / block_height);

    let mut placements = Vec::new();
    let mut y = ((height - block_height * scale) / 2.0).max(0.0);
    for (index, pages) in bands.iter().enumerate() {
        let row_height = row_heights[index] * scale;
        let row_width = row_widths[index] * scale;
        let mut x = ((width - row_width) / 2.0).max(0.0);
        for (page, page_width, page_height) in pages {
            placements.push(TilePlacement {
                page: *page,
                x,
                y: y + (row_height - page_height * scale) / 2.0,
                width: page_width * scale,
                height: page_height * scale,
            });
            // 间距也跟着缩放：整块等比放大后，宽 / 高才能正好贴到窗口边（gap 不缩会差几个像素）
            x += (page_width + gap) * scale;
        }
        y += row_height + gap * scale;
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
        // 每带 608 宽，居中后左右各留 (800-608)/2 = 96。
        let screen = layout_screen(1, 20, (800.0, 600.0), 8.0, portrait);
        let pages = screen.pages();
        assert_eq!(pages, vec![1, 2, 3, 4, 5, 6], "两带各 3 页：{pages:?}");
        let first = &screen.placements[0];
        assert!((first.x - 96.0).abs() < 0.5, "第一带居中：{}", first.x);
        assert_eq!(first.y, 0.0);
        assert!((first.width - 296.0 / 1.5).abs() < 0.01);
        let second = &screen.placements[1];
        assert!(second.x > first.x, "带内从左到右");
        let visual_gap = second.x - (first.x + first.width);
        assert!(
            (visual_gap - 8.0).abs() < 0.01,
            "格与格之间留 gap：{visual_gap}"
        );
        let second_band = &screen.placements[3];
        assert_eq!(second_band.page, 4, "第 4 页换到第二条带");
        assert!(second_band.y > first.y, "第二条带在下面");
        assert!(
            (second_band.x - 96.0).abs() < 0.5,
            "第二条带同样居中：{}",
            second_band.x
        );
    }

    #[test]
    fn fewer_pages_than_one_band_fill_the_width() {
        // 两页竖版只占一条带：整块会被放大到「至少占满一个方向」——
        // 这里宽度方向被填满（800），高度按比例 ≈ 592，整块垂直居中。
        let screen = layout_screen(1, 2, (800.0, 600.0), 8.0, portrait);
        assert_eq!(screen.pages(), vec![1, 2]);
        let first = &screen.placements[0];
        let last = &screen.placements[1];
        assert!(first.x.abs() < 0.5, "宽度被填满，左留白为 0：{}", first.x);
        let right_gap = 800.0 - (last.x + last.width);
        assert!(right_gap.abs() < 0.5, "右留白同为 0：{right_gap}");
        assert!(
            last.x >= first.x + first.width,
            "两页不能重叠：{} vs {}",
            last.x,
            first.x + first.width
        );
        let row_height = first.height;
        assert!(
            (first.y - (600.0 - row_height) / 2.0).abs() < 0.5,
            "单带整块垂直居中：{}",
            first.y
        );
    }

    #[test]
    fn single_page_fills_the_height() {
        // 一页竖版：高度方向被填满（600），宽度按比例 400，水平居中。
        let screen = layout_screen(1, 1, (800.0, 600.0), 8.0, portrait);
        assert_eq!(screen.pages(), vec![1]);
        let page = &screen.placements[0];
        assert!(
            (page.height - 600.0).abs() < 0.5,
            "高度填满：{}",
            page.height
        );
        assert!(
            (page.width - 400.0).abs() < 0.5,
            "宽度按比例：{}",
            page.width
        );
        assert!((page.x - 200.0).abs() < 0.5, "水平居中：{}", page.x);
        assert!(page.y.abs() < 0.5, "垂直不偏移：{}", page.y);
    }

    #[test]
    fn sparse_last_screen_is_scaled_up_but_never_overflows() {
        // 末屏只剩 3 页（一屏本来放得下 6 页）：三页应放大到填满宽度，
        // 同时不超过窗口高度。
        let screen = layout_screen(19, 21, (800.0, 600.0), 8.0, portrait);
        assert_eq!(screen.pages(), vec![19, 20, 21]);
        let first = &screen.placements[0];
        let last = &screen.placements[2];
        assert!(first.x.abs() < 0.5, "左留白为 0：{}", first.x);
        assert!(
            (800.0 - (last.x + last.width)).abs() < 0.5,
            "右留白为 0：{}",
            800.0 - (last.x + last.width)
        );
        for item in &screen.placements {
            assert!(item.height <= 600.0 + 0.5, "不超高：{}", item.height);
            assert!(item.width <= 800.0 + 0.5, "不超宽：{}", item.width);
        }
    }

    #[test]
    fn partial_second_band_is_horizontally_centered() {
        // 5 页竖版：上带 3 页、下带 2 页，下带同样居中而不是贴左。
        let screen = layout_screen(1, 5, (800.0, 600.0), 8.0, portrait);
        assert_eq!(screen.pages(), vec![1, 2, 3, 4, 5]);
        let last_row_width = 296.0 / 1.5 * 2.0 + 8.0;
        let expected_x = (800.0 - last_row_width) / 2.0;
        let last_row_first = &screen.placements[3];
        assert_eq!(last_row_first.page, 4);
        assert!(
            (last_row_first.x - expected_x).abs() < 0.5,
            "下带居中：{}",
            last_row_first.x
        );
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

    #[test]
    fn screen_start_walks_screens_by_layout() {
        // 视口 800×600、竖版 1.5：一屏 6 页（见第一用例）
        assert_eq!(screen_start(1, 20, (800.0, 600.0), 8.0, portrait), 1);
        assert_eq!(screen_start(6, 20, (800.0, 600.0), 8.0, portrait), 1);
        assert_eq!(screen_start(7, 20, (800.0, 600.0), 8.0, portrait), 7);
        assert_eq!(screen_start(20, 20, (800.0, 600.0), 8.0, portrait), 19);
        // 参数边界：空库 / 越界不该死循环
        assert_eq!(screen_start(3, 0, (800.0, 600.0), 8.0, portrait), 3);
        assert_eq!(screen_start(3, 20, (8.0, 8.0), 8.0, portrait), 3);
    }

    #[test]
    fn previous_screen_start_steps_back_one_screen() {
        assert_eq!(
            previous_screen_start(1, 20, (800.0, 600.0), 8.0, portrait),
            1
        );
        assert_eq!(
            previous_screen_start(7, 20, (800.0, 600.0), 8.0, portrait),
            1
        );
        assert_eq!(
            previous_screen_start(13, 20, (800.0, 600.0), 8.0, portrait),
            7
        );
        assert_eq!(
            previous_screen_start(19, 20, (800.0, 600.0), 8.0, portrait),
            13
        );
    }

    #[test]
    fn adjacent_screen_starts_prefetch_both_directions() {
        // 从第 7 页开始（第二屏）：向后第 13 / 19 页两屏，向前一屏回到第 1 页
        let starts = adjacent_screen_starts(7, 20, (800.0, 600.0), 8.0, portrait, 2);
        assert_eq!(starts, vec![13, 19, 1]);
        // 第一屏：没有向前的屏，只预取后面两屏
        assert_eq!(
            adjacent_screen_starts(1, 20, (800.0, 600.0), 8.0, portrait, 2),
            vec![7, 13]
        );
        // 最后一屏：只预取前面的屏，不越过页数
        assert_eq!(
            adjacent_screen_starts(19, 20, (800.0, 600.0), 8.0, portrait, 2),
            vec![13, 7]
        );
        // 关闭预取 / 空库 / 越界
        assert!(adjacent_screen_starts(1, 20, (800.0, 600.0), 8.0, portrait, 0).is_empty());
        assert!(adjacent_screen_starts(1, 0, (800.0, 600.0), 8.0, portrait, 2).is_empty());
        assert!(adjacent_screen_starts(99, 20, (800.0, 600.0), 8.0, portrait, 2).is_empty());
    }
}
