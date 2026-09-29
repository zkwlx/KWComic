//! 页面配对（见 `docs/06` READ-04/05/06）。
//!
//! 默认值来自项目所有者的阅读习惯：**左到右双页 + 封面单独成页**（2026-09-23 确认）。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewMode {
    Single,
    Double,
    Continuous,
    /// 平铺总览：窗口分上下两条「带」，带内页按顺序从左到右、每页按带高缩放
    /// （`docs/06` READ-29）。**一屏装哪几页取决于窗口尺寸**，由应用层算
    /// （`crates/app/src/reader/tile.rs`）；这里的 `spreads()` 只按「一页一屏」映射页码。
    Tile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadingDirection {
    LeftToRight,
    RightToLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutOptions {
    pub mode: ViewMode,
    pub direction: ReadingDirection,
    /// 双页模式下封面单独成页。
    pub cover_single: bool,
    /// 配对偏移：1 表示取消封面单页、从第 1 页开始两两配对。
    pub offset: u8,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            mode: ViewMode::Double,
            direction: ReadingDirection::LeftToRight,
            cover_single: true,
            offset: 0,
        }
    }
}

impl LayoutOptions {
    /// 单页模式。
    pub fn single() -> Self {
        Self {
            mode: ViewMode::Single,
            ..Self::default()
        }
    }

    /// 连续滚动模式。
    pub fn continuous() -> Self {
        Self {
            mode: ViewMode::Continuous,
            ..Self::default()
        }
    }

    /// 双页模式下是否让封面单独成页（`offset = 1` 时关闭）。
    pub fn effective_cover_single(&self) -> bool {
        self.mode == ViewMode::Double && self.cover_single && self.offset % 2 == 0
    }
}

/// 计算每一屏包含的页码（1 起，读数顺序）。
///
/// - 单页/连续模式：每屏一页；
/// - 双页 + 封面单页：`[1]`，`[2,3]`，`[4,5]`…；
/// - 双页 + `offset = 1`：`[1,2]`，`[3,4]`…。
pub fn spreads(page_count: u32, options: &LayoutOptions) -> Vec<Vec<u32>> {
    spreads_with_wide_pages(page_count, options, &[])
}

/// 与 [`spreads`] 相同，但把 `wide_pages` 里的页当成**宽幅跨页**：它们独占一屏，相邻页顺延
/// （`docs/04` §4.2 / `docs/06` READ-05）。
///
/// `wide_pages` 需要是**升序**页码（调用方保证；这里用二分查找判断）。
pub fn spreads_with_wide_pages(
    page_count: u32,
    options: &LayoutOptions,
    wide_pages: &[u32],
) -> Vec<Vec<u32>> {
    if page_count == 0 {
        return Vec::new();
    }
    match options.mode {
        // 连续模式每页一屏；平铺模式的一「屏」由窗口尺寸决定，这里同样按一页一屏映射，
        // 真正的分组在 `crates/app/src/reader/tile.rs` 里按视口算。
        ViewMode::Single | ViewMode::Continuous | ViewMode::Tile => {
            (1..=page_count).map(|page| vec![page]).collect()
        }
        ViewMode::Double => {
            let is_wide = |page: u32| wide_pages.binary_search(&page).is_ok();
            let mut result = Vec::new();
            let mut cursor = 1u32;
            if options.effective_cover_single() {
                result.push(vec![1]);
                cursor = 2;
            }
            while cursor <= page_count {
                if is_wide(cursor) {
                    // 宽页独占一屏，下一页顺延
                    result.push(vec![cursor]);
                    cursor += 1;
                } else if cursor < page_count && !is_wide(cursor + 1) {
                    result.push(vec![cursor, cursor + 1]);
                    cursor += 2;
                } else {
                    result.push(vec![cursor]);
                    cursor += 1;
                }
            }
            result
        }
    }
}

/// 页码所在的屏索引（找不到时返回 0）。
pub fn spread_index(page: u32, spreads: &[Vec<u32>]) -> usize {
    spreads
        .iter()
        .position(|spread| spread.contains(&page))
        .unwrap_or(0)
}

/// 屏的人类可读标签：`第 3 页` / `第 2–3 页`。
pub fn spread_label(pages: &[u32]) -> String {
    match pages {
        [] => "—".to_string(),
        [single] => format!("第 {single} 页"),
        [first, .., last] => format!("第 {first}–{last} 页"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layout_is_left_to_right_double_page() {
        let options = LayoutOptions::default();
        assert_eq!(options.mode, ViewMode::Double);
        assert_eq!(options.direction, ReadingDirection::LeftToRight);
        assert!(options.cover_single);
        assert_eq!(options.offset, 0);
    }

    #[test]
    fn single_page_layout_gives_one_page_per_spread() {
        let options = LayoutOptions::single();
        assert_eq!(spreads(3, &options), vec![vec![1], vec![2], vec![3]]);
    }

    #[test]
    fn double_page_with_cover_single() {
        let options = LayoutOptions::default();
        assert_eq!(
            spreads(6, &options),
            vec![vec![1], vec![2, 3], vec![4, 5], vec![6]]
        );
    }

    #[test]
    fn double_page_without_cover_single() {
        let options = LayoutOptions {
            cover_single: false,
            ..LayoutOptions::default()
        };
        assert_eq!(
            spreads(6, &options),
            vec![vec![1, 2], vec![3, 4], vec![5, 6]]
        );
    }

    #[test]
    fn offset_one_cancels_cover_single() {
        let options = LayoutOptions {
            offset: 1,
            ..LayoutOptions::default()
        };
        assert!(!options.effective_cover_single());
        assert_eq!(spreads(5, &options), vec![vec![1, 2], vec![3, 4], vec![5]]);
    }

    #[test]
    fn handles_edge_page_counts() {
        assert_eq!(spreads(1, &LayoutOptions::default()), vec![vec![1]]);
        assert!(spreads(0, &LayoutOptions::default()).is_empty());
    }

    #[test]
    fn direction_does_not_change_pairing() {
        let ltr = LayoutOptions::default();
        let rtl = LayoutOptions {
            direction: ReadingDirection::RightToLeft,
            ..ltr
        };
        assert_eq!(
            spreads(8, &ltr),
            spreads(8, &rtl),
            "方向只影响渲染时左右顺序"
        );
    }

    #[test]
    fn finds_spread_index_for_page() {
        let spreads = spreads(6, &LayoutOptions::default());
        assert_eq!(spread_index(1, &spreads), 0);
        assert_eq!(spread_index(3, &spreads), 1);
        assert_eq!(spread_index(6, &spreads), 3);
        assert_eq!(spread_index(99, &spreads), 0, "越界回退到第一屏");
    }

    #[test]
    fn labels_are_human_readable() {
        assert_eq!(spread_label(&[1]), "第 1 页");
        assert_eq!(spread_label(&[2, 3]), "第 2–3 页");
    }

    #[test]
    fn wide_page_occupies_its_own_spread() {
        let options = LayoutOptions::default(); // 双页 + 封面单页
        // 第 4 页是宽幅跨页：它独占一屏，后面的页顺延
        assert_eq!(
            spreads_with_wide_pages(8, &options, &[4]),
            vec![vec![1], vec![2, 3], vec![4], vec![5, 6], vec![7, 8],]
        );
        // 没有宽页时与旧行为一致
        assert_eq!(
            spreads_with_wide_pages(8, &options, &[]),
            spreads(8, &options)
        );
    }

    #[test]
    fn wide_pages_at_edges_and_with_offset_pairing() {
        let options = LayoutOptions::default();
        // 封面本身是宽页：仍然只占一屏，且不影响后面的配对
        assert_eq!(
            spreads_with_wide_pages(6, &options, &[1]),
            vec![vec![1], vec![2, 3], vec![4, 5], vec![6]]
        );
        // 末页是宽页
        assert_eq!(
            spreads_with_wide_pages(5, &options, &[5]),
            vec![vec![1], vec![2, 3], vec![4], vec![5]]
        );
        // 取消封面单页（offset=1）时同样生效
        let pairing_from_first = LayoutOptions {
            cover_single: false,
            ..options
        };
        assert_eq!(
            spreads_with_wide_pages(6, &pairing_from_first, &[3]),
            vec![vec![1, 2], vec![3], vec![4, 5], vec![6]]
        );
        // 连续两页都是宽页：各自独占
        assert_eq!(
            spreads_with_wide_pages(6, &options, &[3, 4]),
            vec![vec![1], vec![2], vec![3], vec![4], vec![5, 6]]
        );
    }
}
