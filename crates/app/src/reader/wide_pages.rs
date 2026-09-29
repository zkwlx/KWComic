//! 宽幅跨页识别（`docs/04` §4.2 / `docs/06` READ-05 / `docs/12` R11 第①步）。
//!
//! 用途：把这些页按「独占一屏」排版，避免双页模式把本来就是跨页的宽图硬拆成左右两半。
//! 数据来源：逐页尺寸（`SessionManager::page_sizes` 惰性探测出来的 `(宽, 高)`，可能缺页）。
//! 消费方：`reader::app` 打开漫画/切模式时算出 `Current.wide_pages`，交给
//! `comic_reader_core::spreads_with_wide_pages` 排版。
//!
//! 启发式（与规格一致）：**宽/高 > 1.15 且 宽 > 同类中位宽 × 1.5**——
//! 中位宽取前 [`MEDIAN_SAMPLE`] 个**已知尺寸**页的宽度中位数，避免个别超宽页把阈值抬高。
//! 规格里的另外两条（文件名 `1011.jpg` 这类连续编号、ComicInfo 的 `Pages` 元数据）还没接，
//! 见 `docs/12` R11。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

/// 中位宽采样页数（`docs/04` §4.2：前 20 页，避免全量解码）。
const MEDIAN_SAMPLE: usize = 20;
/// 宽高比阈值：宽/高 大于它才可能是跨页。
const WIDE_RATIO: f64 = 1.15;
/// 相对中位宽的倍数阈值。
const WIDE_WIDTH_FACTOR: f64 = 1.5;

/// 返回**升序**的宽幅跨页页码（1 起）。尺寸缺失的页跳过；样本不足时不判定。
pub fn detect(sizes: &[Option<(u32, u32)>]) -> Vec<u32> {
    let mut sample: Vec<u32> = sizes
        .iter()
        .take(MEDIAN_SAMPLE)
        .filter_map(|size| size.map(|(width, _)| width))
        .filter(|width| *width > 0)
        .collect();
    if sample.len() < 3 {
        // 样本太少（尺寸还没探测出来 / 只有一两页）：宁可不动排版
        return Vec::new();
    }
    sample.sort_unstable();
    let median = f64::from(sample[sample.len() / 2]);
    let threshold = median * WIDE_WIDTH_FACTOR;
    sizes
        .iter()
        .enumerate()
        .filter_map(|(index, size)| {
            let (width, height) = (*size)?;
            if width == 0 || height == 0 {
                return None;
            }
            let ratio = f64::from(width) / f64::from(height);
            (ratio > WIDE_RATIO && f64::from(width) > threshold).then_some(index as u32 + 1)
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
    fn normal_portrait_book_has_no_wide_pages() {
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

    #[test]
    fn slightly_wide_page_stays_paired() {
        // 宽高比只有 1.2 但宽度没超过中位宽 1.5 倍：不算跨页
        let mut sizes = vec![page(1600, 2400); 6];
        sizes[2] = page(1600, 1333);
        assert!(detect(&sizes).is_empty());
    }

    #[test]
    fn missing_sizes_are_ignored_and_page_numbers_stay_correct() {
        let mut sizes: Vec<Option<(u32, u32)>> = vec![page(1600, 2400); 8];
        sizes[3] = None;
        sizes[6] = page(3400, 2400);
        assert_eq!(detect(&sizes), vec![7], "第 4 页尺寸缺失不影响第 7 页判定");
        assert!(detect(&[None, None]).is_empty(), "尺寸全缺时不判定");
    }
}
