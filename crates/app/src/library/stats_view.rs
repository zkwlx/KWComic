//! 统计面板的展示层计算（`docs/05` LIB-19 / LIB-43，GAP-P1-8）。
//!
//! 数据来源：`comic-library-core` 的 `LibraryStats`（SQL 聚合）。
//! 唯一写入方：不改库——只把聚合结果换算成「KPI 卡片 / 柱条 / 榜单 / 库占用」四类展示模型
//! （2026-10-01 重做统计页时从「一句话字符串」改成结构化行）。
//! 被谁消费：书库「统计」对话框（`ui/stats-view.slint` 的组件）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use comic_library_core::{LibraryStats, ReadingRank, SeriesProgress, StatsBucket};

use slint::SharedString;

use crate::{StatsBucketRow, StatsComicRow, StatsInfoRowData, StatsKpiRow, StatsRankRow};

/// 百分比文案（总数 0 时给 0%）。
fn percent(count: u32, total: u32) -> u32 {
    if total == 0 {
        return 0;
    }
    ((count as f64 / total as f64) * 100.0).round() as u32
}

/// 分桶 → 条形行：`share` 是相对**最大值**的比例（0–1，空桶为 0），
/// `value-text` 是「N 部 · P%」（P 相对该组总数）。
pub fn bucket_rows(buckets: &[StatsBucket]) -> Vec<StatsBucketRow> {
    let max = buckets.iter().map(|bucket| bucket.count).max().unwrap_or(0);
    let total: u32 = buckets.iter().map(|bucket| bucket.count).sum();
    buckets
        .iter()
        .map(|bucket| StatsBucketRow {
            label: bucket.label.clone().into(),
            value_text: value_text(bucket, percent(bucket.count, total)).into(),
            share: if max == 0 {
                0.0
            } else {
                bucket.count as f32 / max as f32
            },
            show_label: true,
        })
        .collect()
}

/// 桶的数值文案：有体积的维度（出版社）带上体积，否则「N 部 · P%」。
fn value_text(bucket: &StatsBucket, percent: u32) -> String {
    if bucket.size_bytes > 0 {
        crate::tr!(
            "{} 部 · {}",
            bucket.count,
            crate::common::format_bytes(bucket.size_bytes),
        )
    } else {
        crate::tr!("{} 部 · {}%", bucket.count, percent)
    }
}

/// 柱状图行（年代分布）：标签本身就是刻度，`show_label` 全开。
pub fn column_rows(buckets: &[StatsBucket]) -> Vec<StatsBucketRow> {
    bucket_rows(buckets)
}

/// 系列进度行（`docs/17` #12）：条形 = 已读卷数 / 总卷数，右侧「3 / 8 卷 · 38%」。
///
/// 与 `bucket_rows`（条形相对最大值）不同：这里的 `share` 是**绝对进度**，
/// 所以进度条之间可以直接比较「谁读得更全」。
pub fn series_progress_rows(series: &[SeriesProgress]) -> Vec<StatsBucketRow> {
    series
        .iter()
        .map(|row| StatsBucketRow {
            label: row.series.clone().into(),
            value_text: crate::tr!(
                "{} / {} 卷 · {}%",
                row.read,
                row.total,
                percent(row.read, row.total)
            )
            .into(),
            share: if row.total == 0 {
                0.0
            } else {
                row.read as f32 / row.total as f32
            },
            show_label: true,
        })
        .collect()
}

/// 「最近 30 天」的柱状图行：标签是当天的 UTC epoch 秒（core 的约定），这里换成 `MM-DD`，
/// 并且只给首 / 每 `label_every` 天显示刻度。
///
/// 不再强行标最后一根：30 天 + 每 7 天时它会和倒数第二个刻度只隔一列，两个日期叠在一起
/// （2026-10-01 实测「09-30」压在「10-01」上）。
pub fn recent_day_rows(buckets: &[StatsBucket], label_every: usize) -> Vec<StatsBucketRow> {
    let mut rows = bucket_rows(buckets);
    let last = rows.len().saturating_sub(1);
    for (index, row) in rows.iter_mut().enumerate() {
        if let Ok(epoch) = buckets[index].label.parse::<i64>() {
            row.label = crate::common::format_day(epoch).into();
        }
        let step = label_every.max(1);
        row.show_label = index == 0 || index % step == 0 || (index == last && last % step >= 3);
    }
    rows
}

/// 单本平均时长：总时长 / **有阅读记录**（`reading_seconds > 0`）的本数。
///
/// 分母不用全库本数（没打开过的本会把均值稀释成一条没意义的线），也不用打开次数
///（那是「平均每次」）；一条记录都没有时给 0。
pub fn average_comic_seconds(stats: &LibraryStats) -> i64 {
    let count = i64::from(stats.with_reading_record);
    if count == 0 {
        return 0;
    }
    stats.total_reading_seconds / count
}

/// 完成率：翻开过的书里读完的比例（`read / (read + in_progress)`）。
///
/// 与 KPI 的「已读率」（已读 / 全库）不同：完成率只在**已经翻开过**的书里算，
/// 衡量的是「开始读的有没有读完」。
pub fn completion_percent(stats: &LibraryStats) -> u32 {
    percent(stats.read, stats.read + stats.in_progress)
}

/// 「阅读进度」分组标题右侧的完成率文案。
pub fn completion_text(stats: &LibraryStats) -> String {
    crate::tr!(
        "完成率 {}%（翻开过的书里读完的比例）",
        completion_percent(stats)
    )
}

/// KPI 卡片：漫画数 / 总页数 / 总体积 / **总阅读时长** / 已读率。
///
/// 阅读时长放 KPI 里（2026-10-01 二次调整）：用户要求抬高阅读数据的权重，
/// 时长和排行一起成为一眼能看到的指标。
pub fn kpi_rows(stats: &LibraryStats) -> Vec<StatsKpiRow> {
    let comics = stats.comics.max(1);
    let average_pages = stats.pages / i64::from(comics);
    let average_size = stats.size_bytes / i64::from(comics);
    let read_percent = percent(stats.read, stats.comics);
    vec![
        StatsKpiRow {
            label: crate::tr!("漫画").into(),
            value: crate::common::format_count(i64::from(stats.comics)).into(),
            note: crate::tr!("{} 个目录", stats.folders).into(),
        },
        StatsKpiRow {
            label: crate::tr!("总页数").into(),
            value: crate::common::format_count(stats.pages).into(),
            note: crate::tr!("平均 {} 页 / 部", average_pages).into(),
        },
        StatsKpiRow {
            label: crate::tr!("总体积").into(),
            value: crate::common::format_bytes(stats.size_bytes).into(),
            note: crate::tr!("平均 {} / 部", crate::common::format_bytes(average_size)).into(),
        },
        StatsKpiRow {
            label: crate::tr!("总阅读时长").into(),
            value: format_duration(stats.total_reading_seconds).into(),
            note: crate::tr!(
                "共 {} 次打开 · 平均每本 {}",
                crate::common::format_count(stats.total_open_count),
                format_duration(average_comic_seconds(stats)),
            )
            .into(),
        },
        StatsKpiRow {
            label: crate::tr!("已读率").into(),
            value: crate::tr!("{}%", read_percent).into(),
            note: crate::tr!(
                "已读 {} · 在读 {} · 未读 {}",
                stats.read,
                stats.in_progress,
                stats.unread
            )
            .into(),
        },
    ]
}

/// 阅读进度图例：已读 / 在读 / 未读（数值带百分比，颜色由 UI 按标签分配）。
pub fn reading_rows(stats: &LibraryStats) -> Vec<StatsBucketRow> {
    let total = stats.comics;
    [
        (crate::tr!("已读"), stats.read),
        (crate::tr!("在读"), stats.in_progress),
        (crate::tr!("未读"), stats.unread),
    ]
    .into_iter()
    .map(|(label, count)| {
        let value_text = crate::tr!(
            "{}：{} 部 · {}%",
            label,
            crate::common::format_count(i64::from(count)),
            percent(count, total)
        );
        StatsBucketRow {
            label: label.into(),
            value_text: value_text.into(),
            share: if total == 0 {
                0.0
            } else {
                count as f32 / total as f32
            },
            show_label: true,
        }
    })
    .collect()
}

/// 体积最大的 N 部：名次 + 文件名 + 体积 / 页数 + 相对最大那部的占比。
pub fn top_rows(stats: &LibraryStats) -> Vec<StatsComicRow> {
    let max = stats
        .largest
        .iter()
        .map(|comic| comic.size_bytes)
        .max()
        .unwrap_or(0);
    stats
        .largest
        .iter()
        .enumerate()
        .map(|(index, comic)| StatsComicRow {
            rank: (index + 1).to_string().into(),
            title: comic.file_name.clone().into(),
            size_text: crate::common::format_bytes(comic.size_bytes).into(),
            pages_text: match comic.page_count {
                Some(pages) => crate::tr!("{} 页", pages).into(),
                None => SharedString::from("—"),
            },
            share: if max <= 0 {
                0.0
            } else {
                comic.size_bytes as f32 / max as f32
            },
        })
        .collect()
}

/// 库占用：库目录 / 数据库（含 WAL）/ 封面缓存。
pub fn storage_rows(root_path: &str, db_bytes: u64, cache_bytes: u64) -> Vec<StatsInfoRowData> {
    vec![
        StatsInfoRowData {
            icon_name: "folder".into(),
            label: crate::tr!("库目录").into(),
            value: root_path.into(),
        },
        StatsInfoRowData {
            icon_name: "database".into(),
            label: crate::tr!("数据库").into(),
            value: crate::common::format_bytes(db_bytes as i64).into(),
        },
        StatsInfoRowData {
            icon_name: "photo".into(),
            label: crate::tr!("封面缓存").into(),
            value: crate::common::format_bytes(cache_bytes as i64).into(),
        },
    ]
}

/// 「更新于 …」文案（当天 `MM-DD`，按调用方给的时区偏移换算成本地日期）。
pub fn updated_text(now: i64, utc_offset_seconds: i32) -> String {
    crate::tr!(
        "更新于 {}",
        crate::common::format_day(now + i64::from(utc_offset_seconds))
    )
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

/// 时长文案：`45 秒` / `12 分` / `3 小时 12 分` / `2 天 5 小时`。
///
/// 秒级只在 1 分钟内出现（阅读时长按 15s 心跳累加，报到秒反而不准）。
pub fn format_duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    if days > 0 {
        return crate::tr!("{} 天 {} 小时", days, hours % 24);
    }
    if hours > 0 {
        return crate::tr!("{} 小时 {} 分", hours, minutes % 60);
    }
    if minutes > 0 {
        return crate::tr!("{} 分", minutes);
    }
    crate::tr!("{} 秒", seconds)
}

/// 排行榜展示哪一列（两个榜单共用同一套行渲染，只有取值不同）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RankValue {
    /// 累计阅读时长（`3 小时 12 分`）。
    Seconds,
    /// 累计打开次数（`12 次`）。
    Opens,
}

/// 阅读排行：名次 + 文件名 + 取值（时长或次数）。
pub fn rank_rows(ranks: &[ReadingRank], value: RankValue) -> Vec<StatsRankRow> {
    let max = ranks
        .iter()
        .map(|rank| rank_value(rank, value))
        .max()
        .unwrap_or(0);
    ranks
        .iter()
        .enumerate()
        .map(|(index, rank)| StatsRankRow {
            rank: format!("{}", index + 1).into(),
            title: rank.file_name.clone().into(),
            value: rank_value_text(rank, value).into(),
            share: rank_value(rank, value) as f32 / max.max(1) as f32,
        })
        .collect()
}

/// 榜单一行的原值（时长用秒、次数用次）。
fn rank_value(rank: &ReadingRank, value: RankValue) -> i64 {
    match value {
        RankValue::Seconds => rank.reading_seconds,
        RankValue::Opens => rank.open_count,
    }
}

/// 榜单一行的取值文案（时长或次数）。
fn rank_value_text(rank: &ReadingRank, value: RankValue) -> String {
    match value {
        RankValue::Seconds => format_duration(rank.reading_seconds),
        RankValue::Opens => crate::tr!("{} 次", crate::common::format_count(rank.open_count)),
    }
}

/// 评分分布（迷你柱状图，44px 高）：0.5 步长的分档压成一条柱状图，不再逐行占半屏。
///
/// 只给「未评分」与整星刻度标签（半星档留空）；柱高仍按真实桶归一，细节不丢。
pub fn rating_chart_rows(buckets: &[StatsBucket]) -> Vec<StatsBucketRow> {
    let mut rows = bucket_rows(buckets);
    for (row, bucket) in rows.iter_mut().zip(buckets) {
        let whole_stars = bucket
            .label
            .parse::<f64>()
            .ok()
            .filter(|value| value.fract() < 0.01)
            .map(|value| value as i64);
        match whole_stars {
            Some(0) => {
                row.label = crate::tr!("未评分").into();
                row.show_label = true;
            }
            Some(stars) => {
                row.label = crate::tr!("{}★", stars).into();
                row.show_label = true;
            }
            None => {
                row.label = "".into();
                row.show_label = false;
            }
        }
    }
    rows
}

/// 排行榜表头右侧的汇总：「全库共 3 小时 12 分 · 128 次 · 连续 5 天」。
pub fn reading_total_text(stats: &LibraryStats) -> String {
    let base = crate::tr!(
        "全库共 {} · {} 次",
        format_duration(stats.total_reading_seconds),
        crate::common::format_count(stats.total_open_count),
    );
    let streak = reading_streak_days(&stats.recent_days);
    if streak == 0 {
        base
    } else {
        format!("{base} · {}", crate::tr!("连续 {} 天", streak))
    }
}

/// 连续阅读天数：从「今天」往前数 `recent_days` 里连续非零的天数（最多就是窗口长度 30）。
///
/// 只统计窗口内（30 天）的连续性：超过窗口的历史不再区分，避免为一行统计多存一张表。
pub fn reading_streak_days(recent_days: &[StatsBucket]) -> u32 {
    let mut streak = 0;
    for bucket in recent_days.iter().rev() {
        if bucket.count == 0 {
            break;
        }
        streak += 1;
    }
    streak
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use comic_library_core::{LargestComic, StatsBucket};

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
        assert_eq!(rows[1].value_text, "5 部 · 33%");
    }

    #[test]
    fn empty_buckets_do_not_divide_by_zero() {
        assert!(bucket_rows(&[]).is_empty());
        let rows = bucket_rows(&[bucket("empty", 0, 0)]);
        assert_eq!(rows[0].share, 0.0);
        assert_eq!(rows[0].value_text, "0 部 · 0%");
    }

    #[test]
    fn durations_read_naturally_and_ranks_keep_order() {
        assert_eq!(format_duration(0), "0 秒");
        assert_eq!(format_duration(45), "45 秒");
        assert_eq!(format_duration(60), "1 分");
        assert_eq!(format_duration(12 * 60 + 59), "12 分");
        assert_eq!(format_duration(3 * 3600 + 12 * 60), "3 小时 12 分");
        assert_eq!(format_duration(2 * 86_400 + 5 * 3600), "2 天 5 小时");
        assert_eq!(format_duration(-10), "0 秒", "负数按 0（时钟回拨的兜底）");

        let ranks = vec![
            ReadingRank {
                comic_id: 1,
                file_name: "a.cbz".to_string(),
                reading_seconds: 7_200,
                open_count: 3,
            },
            ReadingRank {
                comic_id: 2,
                file_name: "b.cbz".to_string(),
                reading_seconds: 30,
                open_count: 1_234,
            },
        ];
        let by_time = rank_rows(&ranks, RankValue::Seconds);
        assert_eq!(by_time[0].rank, "1");
        assert_eq!(by_time[0].title, "a.cbz");
        assert_eq!(by_time[0].value, "2 小时 0 分");
        assert!((by_time[0].share - 1.0).abs() < 1e-6, "榜首底衬铺满");
        assert!(
            (by_time[1].share - 30.0 / 7_200.0).abs() < 1e-6,
            "底衬按相对榜首的占比"
        );
        assert_eq!(by_time[1].value, "30 秒");
        let by_opens = rank_rows(&ranks, RankValue::Opens);
        assert_eq!(by_opens[1].value, "1,234 次", "次数带千位分隔");
        assert!(rank_rows(&[], RankValue::Opens).is_empty());

        let stats = LibraryStats {
            total_reading_seconds: 7_230,
            total_open_count: 1_237,
            ..Default::default()
        };
        assert_eq!(reading_total_text(&stats), "全库共 2 小时 0 分 · 1,237 次");

        // 连续阅读天数：窗口末尾连续非零才算（中间断了就停）
        let day = |count: u32| StatsBucket {
            label: "0".to_string(),
            count,
            size_bytes: 0,
        };
        assert_eq!(reading_streak_days(&[]), 0);
        assert_eq!(reading_streak_days(&[day(1), day(0), day(2), day(3)]), 2);
        assert_eq!(reading_streak_days(&[day(1), day(1)]), 2, "昨天+今天都读了");
        assert_eq!(
            reading_streak_days(&[day(1), day(0)]),
            0,
            "今天没读就不算连续"
        );
    }

    /// 评分迷你柱：只给「未评分」与整星刻度，半星档留空（高度仍按真实桶归一）。
    #[test]
    fn reading_averages_completion_and_series_progress_format() {
        let stats = LibraryStats {
            comics: 10,
            read: 3,
            in_progress: 1,
            unread: 6,
            total_reading_seconds: 7_200,
            total_open_count: 12,
            with_reading_record: 4,
            series_progress: vec![
                SeriesProgress {
                    series: "星落".to_string(),
                    total: 8,
                    read: 3,
                },
                SeriesProgress {
                    series: "散本".to_string(),
                    total: 2,
                    read: 2,
                },
                SeriesProgress {
                    series: "空".to_string(),
                    total: 0,
                    read: 0,
                },
            ],
            ..Default::default()
        };
        assert_eq!(average_comic_seconds(&stats), 1_800, "7200 秒 / 4 本有记录");
        assert_eq!(
            kpi_rows(&stats)[3].note,
            "共 12 次打开 · 平均每本 30 分",
            "单本平均时长跟在「总阅读时长」卡片的注释里"
        );
        assert_eq!(completion_percent(&stats), 75, "已读 3 / 翻开过 4");
        assert_eq!(
            completion_text(&stats),
            "完成率 75%（翻开过的书里读完的比例）"
        );
        let rows = series_progress_rows(&stats.series_progress);
        assert_eq!(rows[0].label, "星落");
        assert_eq!(rows[0].value_text, "3 / 8 卷 · 38%");
        assert!((rows[0].share - 0.375).abs() < 1e-6, "条形是绝对进度");
        assert_eq!(rows[1].value_text, "2 / 2 卷 · 100%");
        assert!((rows[1].share - 1.0).abs() < 1e-6);
        assert_eq!(rows[2].share, 0.0, "总卷数 0 不做除法");
        // 没有记录 / 没翻开过：给 0 而不是除零
        let empty = LibraryStats::default();
        assert_eq!(average_comic_seconds(&empty), 0);
        assert_eq!(completion_percent(&empty), 0);
        assert_eq!(
            completion_text(&empty),
            "完成率 0%（翻开过的书里读完的比例）"
        );
    }

    #[test]
    fn rating_chart_keeps_whole_star_labels_only() {
        let buckets = vec![
            bucket("0.0", 3, 0),
            bucket("4.5", 2, 0),
            bucket("5.0", 5, 0),
        ];
        let rows = rating_chart_rows(&buckets);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].label, "未评分");
        assert!(rows[0].show_label);
        assert_eq!(rows[1].label, "", "半星档不标");
        assert!(!rows[1].show_label);
        assert_eq!(rows[2].label, "5★");
        assert!(rows[2].show_label);
        assert!((rows[2].share - 1.0).abs() < 1e-6, "柱高按最大桶归一");
        assert!((rows[1].share - 0.4).abs() < 1e-6);
    }

    /// 「更新于」按调用方给的时区偏移换算本地日期（2026-10-02）。
    #[test]
    fn updated_text_uses_the_given_local_offset() {
        // 2026-10-01 16:30 UTC = 东八区 2026-10-02 00:30
        let utc = 1_790_872_200;
        assert_eq!(updated_text(utc, 0), "更新于 10-01");
        assert_eq!(updated_text(utc, 8 * 3_600), "更新于 10-02");
    }

    #[test]
    fn size_bearing_buckets_show_size() {
        let rows = bucket_rows(&[bucket("出版社", 2, 1024)]);
        assert!(
            rows[0].value_text.contains("2 部"),
            "{}",
            rows[0].value_text
        );
        assert!(
            rows[0].value_text.contains("1.0 KB"),
            "{}",
            rows[0].value_text
        );
    }

    #[test]
    fn recent_day_labels_are_human_readable_and_sparse() {
        // 10 天，每 7 天一个刻度：首、第 7 根（index 7）、尾
        let buckets: Vec<StatsBucket> = (0..10)
            .map(|index| StatsBucket {
                label: (1788048000 + index * 86_400).to_string(),
                count: index as u32,
                size_bytes: 0,
            })
            .collect();
        let rows = recent_day_rows(&buckets, 7);
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[0].label, "08-30");
        assert!(rows[0].show_label);
        assert!(!rows[1].show_label);
        assert!(rows[7].show_label, "每 7 天一个刻度");
        assert!(
            !rows[9].show_label,
            "最后一根离上一个刻度太近就不标（会叠字）"
        );
        assert_eq!(
            rows[2].value_text, "2 部 · 4%",
            "百分比按该组总数（1..9 之和 45）算"
        );
    }

    #[test]
    fn kpi_cards_cover_totals_pages_size_and_read_rate() {
        let stats = LibraryStats {
            comics: 4,
            folders: 2,
            size_bytes: 4096,
            pages: 400,
            read: 1,
            in_progress: 1,
            unread: 2,
            favorite: 0,
            largest: vec![LargestComic {
                comic_id: 1,
                file_name: "大书.cbz".to_string(),
                size_bytes: 2048,
                page_count: Some(100),
            }],
            ..Default::default()
        };
        let kpis = kpi_rows(&stats);
        assert_eq!(kpis.len(), 5);
        assert_eq!(kpis[0].value, "4");
        assert_eq!(kpis[0].note, "2 个目录");
        assert_eq!(kpis[1].value, "400");
        assert_eq!(kpis[1].note, "平均 100 页 / 部");
        assert_eq!(kpis[2].value, "4.0 KB");
        assert_eq!(kpis[3].label, "总阅读时长");
        assert_eq!(kpis[4].value, "25%");
        assert!(kpis[4].note.contains("已读 1"));
        // 阅读进度三条：已读 / 在读 / 未读，百分比按总数算
        let reading = reading_rows(&stats);
        assert_eq!(reading.len(), 3);
        assert!(reading[0].value_text.starts_with("已读：1 部 · 25%"));
        assert!(reading[2].value_text.contains("50%"));
        // 榜单：名次 + 体积 + 相对占比
        let top = top_rows(&stats);
        assert_eq!(top[0].rank, "1");
        assert_eq!(top[0].size_text, "2.0 KB");
        assert_eq!(top[0].pages_text, "100 页");
        assert!((top[0].share - 1.0).abs() < 1e-6);
        // 库占用三行
        let storage = storage_rows("/tmp/库", 1024, 2048);
        assert_eq!(storage.len(), 3);
        assert_eq!(storage[0].value, "/tmp/库");
        assert_eq!(storage[1].value, "1.0 KB");
        assert_eq!(storage[2].value, "2.0 KB");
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
}
