//! 统计面板的展示层计算（`docs/05` LIB-19 / LIB-43，GAP-P1-8）。
//!
//! 数据来源：`comic-library-core` 的 `LibraryStats`（SQL 聚合）。
//! 唯一写入方：不改库——只把聚合结果换算成「标签 / 计数字符串 / 条形占比」与目录体积。
//! 被谁消费：书库「统计」对话框（`ui/app.slint` 的 `stats-*` 模型）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use comic_library_core::StatsBucket;

use crate::StatsBucketRow;

/// 分桶 → 条形行：`share` 是相对**最大值**的比例（0–1，空桶为 0）。
pub fn bucket_rows(buckets: &[StatsBucket]) -> Vec<StatsBucketRow> {
    let max = buckets.iter().map(|bucket| bucket.count).max().unwrap_or(0);
    buckets
        .iter()
        .map(|bucket| StatsBucketRow {
            label: bucket.label.clone().into(),
            count_text: count_text(bucket).into(),
            share: if max == 0 {
                0.0
            } else {
                bucket.count as f32 / max as f32
            },
        })
        .collect()
}

/// 桶的计数文案：有体积的维度（出版社）带上体积。
pub fn count_text(bucket: &StatsBucket) -> String {
    if bucket.size_bytes > 0 {
        crate::tr!(
            "{} 部 · {}",
            bucket.count,
            crate::common::format_bytes(bucket.size_bytes),
        )
    } else {
        crate::tr!("{} 部", bucket.count)
    }
}

/// 「最近 30 天」的桶：标签是当天的 UTC epoch 秒（core 的约定），这里换成 `MM-DD`。
pub fn recent_day_rows(buckets: &[StatsBucket]) -> Vec<StatsBucketRow> {
    let mut rows = bucket_rows(buckets);
    for (row, bucket) in rows.iter_mut().zip(buckets) {
        if let Ok(epoch) = bucket.label.parse::<i64>() {
            row.label = crate::common::format_day(epoch).into();
        }
    }
    rows
}

/// 目录（含子目录）总字节数；读不到的条目按 0 计（统计用途，不报错）。
pub fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.filter_map(Result::ok) {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            total += dir_size_bytes(&entry.path());
        } else {
            total += metadata.len();
        }
    }
    total
}

/// 单个文件的字节数（不存在按 0）。
pub fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::recent_day_rows;
    use super::{bucket_rows, dir_size_bytes};
    use comic_library_core::StatsBucket;

    fn bucket(label: &str, count: u32, size: i64) -> StatsBucket {
        StatsBucket {
            label: label.to_string(),
            count,
            size_bytes: size,
        }
    }

    #[test]
    fn shares_are_relative_to_max() {
        let rows = bucket_rows(&[bucket("a", 10, 0), bucket("b", 5, 0), bucket("c", 0, 0)]);
        assert_eq!(rows.len(), 3);
        assert!((rows[0].share - 1.0).abs() < 1e-6);
        assert!((rows[1].share - 0.5).abs() < 1e-6);
        assert_eq!(rows[2].share, 0.0);
        assert_eq!(rows[1].count_text, "5 部");
    }

    #[test]
    fn empty_buckets_do_not_divide_by_zero() {
        assert!(bucket_rows(&[]).is_empty());
        let rows = bucket_rows(&[bucket("empty", 0, 0)]);
        assert_eq!(rows[0].share, 0.0);
    }

    #[test]
    fn size_bearing_buckets_show_size() {
        let rows = bucket_rows(&[bucket("出版社", 2, 1024)]);
        assert!(
            rows[0].count_text.contains("2 部"),
            "{}",
            rows[0].count_text
        );
        assert!(
            rows[0].count_text.contains("1.0 KB"),
            "{}",
            rows[0].count_text
        );
    }

    #[test]
    fn dir_size_sums_recursively() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("sub")).expect("mkdir");
        std::fs::write(dir.path().join("a.bin"), vec![0u8; 100]).expect("write");
        std::fs::write(dir.path().join("sub/b.bin"), vec![0u8; 23]).expect("write");
        assert_eq!(dir_size_bytes(dir.path()), 123);
        assert_eq!(dir_size_bytes(&dir.path().join("missing")), 0);
    }

    #[test]
    fn recent_day_labels_are_human_readable() {
        let rows = recent_day_rows(&[bucket("1788048000", 3, 0), bucket("not-epoch", 1, 0)]);
        assert_eq!(rows[0].label, "08-30");
        assert_eq!(rows[0].count_text, "3 部");
        assert_eq!(rows[1].label, "not-epoch", "解析不了就保留原标签");
    }
}
