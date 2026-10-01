//! 横向页识别（`docs/04` §4.2 / `docs/06` READ-05 / `docs/12` R11 第①步）。
//!
//! 用途：把这些页按「独占一屏」排版——双页模式把两页并排，横向图（宽 > 高）被塞进半屏会
//! 又小又扁。数据来源：逐页尺寸（`SessionManager::page_sizes` 惰性探测出来的 `(宽, 高)`，可能缺页）。
//! 消费方：`reader::app` 打开漫画/切模式时算出 `Current.wide_pages`，交给
//! `comic_reader_core::spreads_with_wide_pages` 排版（只影响双页模式的屏划分）。
//!
//! 判定规则（2026-10-01 按用户要求改）：**宽 > 高就是横向页 → 独占一屏**。
//! 旧实现是「宽/高 > 1.15 且 宽 > 前 20 页中位宽 × 1.5」的跨页启发式，会把
//! `1600×1200` 这类横向插图（宽度不到中位宽 1.5 倍）继续和邻页拼版——用户反馈「横向图要单页显示、
//! 尽量占满屏幕」。缩放仍走 `FitMode`（默认「适应页面」= 至少一条边填满）。
//! 规格里的另外两条（文件名 `1011.jpg` 这类连续编号、ComicInfo 的 `Pages` 元数据）还没接，
//! 见 `docs/12` R11。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

/// 返回**升序**的横向页页码（1 起）：`宽 > 高`。尺寸缺失 / 为 0 的页跳过。
pub fn detect(sizes: &[Option<(u32, u32)>]) -> Vec<u32> {
    sizes
        .iter()
        .enumerate()
        .filter_map(|(index, size)| {
            let (width, height) = (*size)?;
            (width > 0 && height > 0 && width > height).then_some(index as u32 + 1)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(width: u32, height: u32) -> Option<(u32, u32)> {
        Some((width, height))
    }

    #[test]
    fn normal_portrait_book_has_no_landscape_pages() {
        let sizes = vec![page(1600, 2400); 12];
        assert!(detect(&sizes).is_empty());
    }

    #[test]
    fn double_page_scan_is_detected() {
        // 10 张竖版 + 第 6 张是 3200×2400 的跨页
        let mut sizes = vec![page(1600, 2400); 10];
        sizes[5] = page(3200, 2400);
        assert_eq!(detect(&sizes), vec![6]);
    }

    /// 2026-10-01 用户要求：横向 = 宽 > 高就独占一屏，不再要求「宽度超过中位宽 1.5 倍」。
    #[test]
    fn landscape_page_is_detected_even_when_only_slightly_wider() {
        // 1600×1333（宽高比 1.2，宽度不到中位宽 1.5 倍）：旧启发式会漏掉，现在要单独成屏
        let mut sizes = vec![page(1600, 2400); 6];
        sizes[2] = page(1600, 1333);
        assert_eq!(detect(&sizes), vec![3]);
        // 只宽 1px 也算横向（边界）
        assert_eq!(detect(&[page(1001, 1000)]), vec![1]);
        // 正方形 / 竖版不算
        assert!(detect(&[page(1000, 1000), page(999, 1000)]).is_empty());
    }

    #[test]
    fn missing_sizes_are_ignored_and_page_numbers_stay_correct() {
        let mut sizes: Vec<Option<(u32, u32)>> = vec![page(1600, 2400); 8];
        sizes[3] = None;
        sizes[6] = page(3400, 2400);
        assert_eq!(detect(&sizes), vec![7], "第 4 页尺寸缺失不影响第 7 页判定");
        assert!(detect(&[None, None]).is_empty(), "尺寸全缺时不判定");
        assert!(detect(&[page(0, 0)]).is_empty(), "0 尺寸当缺页处理");
    }
}
