//! 库统计（见 `docs/05` LIB-43）：总量、分布与最近 30 天阅读量。
//!
//! 数据来源：`comic` + `comic_info` 的 SQL 聚合。
//! 唯一写入方：无（只读）。
//! 消费方：书库应用的「统计」对话框。
//!
//! 大库策略：总量走索引聚合（精确）；分布类查询在超过 `SAMPLE_THRESHOLD` 条时按
//! `id % step` 等距采样并在结果里标记 `sampled = true`（界面标注「近似统计」）。

use std::collections::BTreeMap;

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 超过这个规模才启用采样（20,000 项目录仍走精确查询）。
pub const SAMPLE_THRESHOLD: i64 = 50_000;
/// 最近阅读量的天数窗口（docs/05 LIB-43）。
pub const RECENT_DAYS: i64 = 30;
/// 出版社分布最多列几个（其余归入「其它」）。
pub const PUBLISHER_LIMIT: usize = 10;
/// 阅读排行（时长 / 次数）各列几名。
pub const READING_TOP_LIMIT: usize = 10;
/// 系列进度最多列几个（`docs/17` #12：按系列的进度）。
pub const SERIES_LIMIT: usize = 10;
const DAY_SECONDS: i64 = 86_400;

/// 一个分桶：名称 + 数量（+ 体积，仅部分维度用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsBucket {
    pub label: String,
    pub count: u32,
    pub size_bytes: i64,
}

/// 最大的一本漫画。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LargestComic {
    pub comic_id: i64,
    pub file_name: String,
    pub size_bytes: i64,
    pub page_count: Option<u32>,
}

/// 阅读排行的一项（`docs/05` LIB-43）：总时长与打开次数一起给出，
/// 两个榜单只是排序键不同，所以行数据是同一个结构。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadingRank {
    pub comic_id: i64,
    pub file_name: String,
    /// 累计阅读秒数（阅读器按活动节奏累加，见 `comic_reader_core::ReaderStateStore`）。
    pub reading_seconds: i64,
    /// 累计打开次数。
    pub open_count: i64,
}

/// 一个系列的阅读进度（`docs/17` #12）：总卷数与其中已读的卷数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesProgress {
    pub series: String,
    pub total: u32,
    pub read: u32,
}

/// 统计结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryStats {
    pub comics: u32,
    pub folders: u32,
    pub size_bytes: i64,
    pub pages: i64,
    pub read: u32,
    pub unread: u32,
    pub in_progress: u32,
    pub favorite: u32,
    /// 0 / 0.5 / … / 5 分档（`rating` 取整到 0.5）。
    pub by_rating: Vec<StatsBucket>,
    pub by_publisher: Vec<StatsBucket>,
    /// 按年代（`year / 10 * 10`；无年份归「未知」）。
    pub by_decade: Vec<StatsBucket>,
    /// 最近 30 天每天的阅读量（按 `last_time_opened` 归日；只含有点击记录的漫画）。
    pub recent_days: Vec<StatsBucket>,
    pub largest: Vec<LargestComic>,
    /// 全库累计阅读秒数与打开次数（精确值，来自账本列的求和）。
    pub total_reading_seconds: i64,
    pub total_open_count: i64,
    /// 阅读时长排行榜（TOP N，只含有阅读记录的）。
    pub top_by_reading_time: Vec<ReadingRank>,
    /// 打开次数排行榜（TOP N）。
    pub top_by_open_count: Vec<ReadingRank>,
    /// 有阅读记录（`reading_seconds > 0`）的本数：单本平均时长的分母
    /// （时长总和只由这些本贡献，平均口径自洽）。
    pub with_reading_record: u32,
    /// 系列进度（前 `SERIES_LIMIT` 个，按卷数；空系列不进榜，见 `series_progress`）。
    pub series_progress: Vec<SeriesProgress>,
    /// 分布类数据是否来自采样。
    pub sampled: bool,
    /// 采样步长（1 = 全量）。
    pub sample_step: i64,
}

impl LibraryStore {
    /// 汇总统计（`now` 用于「最近 30 天」窗口，来自调用方的 IO 边界时间）。
    ///
    /// `utc_offset_seconds` 是调用方的**本地时区偏移**（东八区 = 28800）：阅读量按**本地日**
    /// 归日（2026-10-02 修正——此前按 UTC 归日，东八区 00:00–08:00 打开的漫画会被算到前一天）。
    /// 领域层不自己去问系统时区，偏移由上层注入（`AGENTS.md` §4「依赖注入而非全局查找」）。
    pub fn stats(&self, now: i64, utc_offset_seconds: i32) -> Result<LibraryStats, LibraryError> {
        let connection = self.connection()?;
        let mut stats = LibraryStats::default();

        // 总量：索引上的 COUNT/SUM，永远是精确值
        connection.query_row(
            "SELECT COUNT(*), COALESCE(SUM(c.size_bytes), 0), COALESCE(SUM(info.num_pages), 0)
             FROM comic c JOIN comic_info info ON info.id = c.comic_info_id",
            [],
            |row| {
                stats.comics = row.get::<_, i64>(0)? as u32;
                stats.size_bytes = row.get(1)?;
                stats.pages = row.get(2)?;
                Ok(())
            },
        )?;
        stats.folders = connection.query_row("SELECT COUNT(*) FROM folder", [], |row| {
            row.get::<_, i64>(0)
        })? as u32;

        // 阅读状态：未打开 / 在读 / 已读（LIB-12 的口径）
        connection.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN info.has_been_opened = 0 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN info.has_been_opened = 1 AND info.read = 0 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN info.read = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN fav.comic_id IS NOT NULL THEN 1 ELSE 0 END), 0)
             FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
             LEFT JOIN comic_default_list fav
                    ON fav.comic_id = c.id AND fav.default_list_id = ?1",
            [crate::favorites::FAVORITES_LIST_ID],
            |row| {
                stats.unread = row.get::<_, i64>(0)? as u32;
                stats.in_progress = row.get::<_, i64>(1)? as u32;
                stats.read = row.get::<_, i64>(2)? as u32;
                stats.favorite = row.get::<_, i64>(3)? as u32;
                Ok(())
            },
        )?;

        // 采样步长：大库按 1/N 抽样（分布类；界面标注「近似统计」）
        let sample_step = (stats.comics as i64 / SAMPLE_THRESHOLD).max(1);
        stats.sample_step = sample_step;
        stats.sampled = sample_step > 1;
        let sample_clause = if sample_step > 1 {
            format!(" AND c.id % {sample_step} = 0")
        } else {
            String::new()
        };

        stats.by_rating = aggregate(
            &connection,
            &format!(
                "SELECT printf('%.1f', CAST(info.rating * 2 AS INTEGER) / 2.0), COUNT(*),
                        COALESCE(SUM(c.size_bytes), 0)
                 FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
                 WHERE 1 = 1{sample_clause}
                 GROUP BY CAST(info.rating * 2 AS INTEGER) ORDER BY 1"
            ),
        )?;
        stats.by_publisher = publisher_distribution(&connection, &sample_clause)?;
        stats.by_decade = decade_distribution(&connection, &sample_clause)?;
        stats.recent_days = recent_reads(&connection, now, utc_offset_seconds)?;
        stats.largest = largest_comics(&connection)?;
        stats.total_reading_seconds = connection.query_row(
            "SELECT COALESCE(SUM(reading_seconds), 0) FROM comic_info",
            [],
            |row| row.get(0),
        )?;
        stats.total_open_count = connection.query_row(
            "SELECT COALESCE(SUM(open_count), 0) FROM comic_info",
            [],
            |row| row.get(0),
        )?;
        stats.top_by_reading_time = reading_rank(&connection, ReadingRankKey::Seconds)?;
        stats.top_by_open_count = reading_rank(&connection, ReadingRankKey::Opens)?;
        stats.with_reading_record = connection.query_row(
            "SELECT COUNT(*) FROM comic_info WHERE reading_seconds > 0",
            [],
            |row| row.get::<_, i64>(0),
        )? as u32;
        stats.series_progress = series_progress(&connection, &sample_clause)?;
        Ok(stats)
    }
}

fn aggregate(
    connection: &rusqlite::Connection,
    sql: &str,
) -> Result<Vec<StatsBucket>, LibraryError> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| {
        Ok(StatsBucket {
            label: row.get(0)?,
            count: row.get::<_, i64>(1)? as u32,
            size_bytes: row.get(2)?,
        })
    })?;
    let mut buckets = Vec::new();
    for row in rows {
        buckets.push(row?);
    }
    Ok(buckets)
}

/// 出版社 Top N + 「其它」+「未知」（空出版社归「未知」，不丢数据）。
fn publisher_distribution(
    connection: &rusqlite::Connection,
    sample_clause: &str,
) -> Result<Vec<StatsBucket>, LibraryError> {
    let sql = format!(
        "SELECT CASE WHEN TRIM(info.publisher) = '' THEN NULL ELSE info.publisher END AS name,
                COUNT(*) AS copies, COALESCE(SUM(c.size_bytes), 0)
         FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
         WHERE 1 = 1{sample_clause}
         GROUP BY name ORDER BY copies DESC"
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, i64>(1)? as u32,
            row.get::<_, i64>(2)?,
        ))
    })?;
    let mut named = Vec::new();
    let mut unknown = StatsBucket {
        label: "未知".to_string(),
        count: 0,
        size_bytes: 0,
    };
    for row in rows {
        let (name, count, size_bytes) = row?;
        match name {
            Some(name) => named.push(StatsBucket {
                label: name,
                count,
                size_bytes,
            }),
            None => {
                unknown.count += count;
                unknown.size_bytes += size_bytes;
            }
        }
    }
    // Top N 之外的合进「其它」，缺失的合进「未知」——都不丢数据
    let mut buckets: Vec<StatsBucket> = Vec::new();
    let mut other = StatsBucket {
        label: "其它".to_string(),
        count: 0,
        size_bytes: 0,
    };
    for (index, bucket) in named.into_iter().enumerate() {
        if index < PUBLISHER_LIMIT {
            buckets.push(bucket);
        } else {
            other.count += bucket.count;
            other.size_bytes += bucket.size_bytes;
        }
    }
    if other.count > 0 {
        buckets.push(other);
    }
    if unknown.count > 0 {
        buckets.push(unknown);
    }
    Ok(buckets)
}

/// 年代分布：`year / 10 * 10` 归桶；无年份归「未知」。
fn decade_distribution(
    connection: &rusqlite::Connection,
    sample_clause: &str,
) -> Result<Vec<StatsBucket>, LibraryError> {
    let sql = format!(
        "SELECT CASE WHEN info.year IS NULL THEN NULL ELSE CAST(info.year / 10 * 10 AS TEXT) END,
                COUNT(*), COALESCE(SUM(c.size_bytes), 0)
         FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
         WHERE 1 = 1{sample_clause}
         GROUP BY CASE WHEN info.year IS NULL THEN NULL ELSE info.year / 10 * 10 END
         ORDER BY 1"
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, i64>(1)? as u32,
            row.get::<_, i64>(2)?,
        ))
    })?;
    let mut decades: BTreeMap<String, StatsBucket> = BTreeMap::new();
    let mut unknown = StatsBucket {
        label: "未知".to_string(),
        count: 0,
        size_bytes: 0,
    };
    for row in rows {
        let (label, count, size_bytes) = row?;
        match label {
            Some(label) => {
                decades.insert(
                    label.clone(),
                    StatsBucket {
                        label,
                        count,
                        size_bytes,
                    },
                );
            }
            None => {
                unknown.count += count;
                unknown.size_bytes += size_bytes;
            }
        }
    }
    let mut buckets: Vec<StatsBucket> = decades.into_values().collect();
    if unknown.count > 0 {
        buckets.push(unknown);
    }
    Ok(buckets)
}

/// 最近 30 天每天被打开过的漫画数（`last_time_opened` 归到**本地日**）。
///
/// 桶号 = `(t + offset) / 86400`；桶标签仍给「本地零点对应的 epoch 秒」
/// （`day * 86400 - offset`），这样 UI 侧沿用同一套 `format_day` 就能显示本地日期。
fn recent_reads(
    connection: &rusqlite::Connection,
    now: i64,
    utc_offset_seconds: i32,
) -> Result<Vec<StatsBucket>, LibraryError> {
    let offset = i64::from(utc_offset_seconds);
    let today = (now + offset).div_euclid(DAY_SECONDS);
    let first_day = today - (RECENT_DAYS - 1);
    let mut statement = connection.prepare(
        "SELECT (info.last_time_opened + ?2) / 86400 AS read_day, COUNT(*)
         FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
         WHERE info.last_time_opened IS NOT NULL AND (info.last_time_opened + ?2) / 86400 >= ?1
         GROUP BY read_day",
    )?;
    let rows = statement.query_map(rusqlite::params![first_day, offset], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? as u32))
    })?;
    let mut by_day: BTreeMap<i64, u32> = BTreeMap::new();
    for row in rows {
        let (day, count) = row?;
        by_day.insert(day, count);
    }
    // 补齐没有阅读记录的日期，图表不用自己补洞
    Ok((first_day..=today)
        .map(|day| StatsBucket {
            label: (day * DAY_SECONDS - offset).to_string(),
            count: by_day.get(&day).copied().unwrap_or(0),
            size_bytes: 0,
        })
        .collect())
}

/// 体积最大的 10 部。
fn largest_comics(connection: &rusqlite::Connection) -> Result<Vec<LargestComic>, LibraryError> {
    let mut statement = connection.prepare(
        // 并列体积用文件名 / 路径兜底排序：扫描是并行的，自增 id 随完成顺序变化，
        // 按 id 排会让榜单（和截图基线）每次都不一样。
        "SELECT c.id, c.file_name, c.size_bytes, info.num_pages
         FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
         ORDER BY c.size_bytes DESC, c.file_name, c.path LIMIT 10",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(LargestComic {
            comic_id: row.get(0)?,
            file_name: row.get(1)?,
            size_bytes: row.get(2)?,
            page_count: row.get::<_, Option<i64>>(3)?.map(|pages| pages as u32),
        })
    })?;
    let mut largest = Vec::new();
    for row in rows {
        largest.push(row?);
    }
    Ok(largest)
}

/// 阅读排行的排序键（列名只在本模块的枚举里出现，查询不接受外部字符串）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadingRankKey {
    Seconds,
    Opens,
}

impl ReadingRankKey {
    fn column(self) -> &'static str {
        match self {
            Self::Seconds => "reading_seconds",
            Self::Opens => "open_count",
        }
    }

    fn where_clause(self) -> &'static str {
        match self {
            Self::Seconds => "info.reading_seconds > 0",
            // 「打开过 0 次」等于没有记录，不该占榜单名额
            Self::Opens => "info.open_count > 0",
        }
    }
}

/// 阅读排行：按累计时长 / 打开次数取前 `READING_TOP_LIMIT` 名。
fn reading_rank(
    connection: &rusqlite::Connection,
    key: ReadingRankKey,
) -> Result<Vec<ReadingRank>, LibraryError> {
    let mut statement = connection.prepare(&format!(
        "SELECT c.id, c.file_name, info.reading_seconds, info.open_count
         FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
         WHERE {}
         ORDER BY info.{} DESC, c.file_name, c.path
         LIMIT {READING_TOP_LIMIT}",
        key.where_clause(),
        key.column(),
    ))?;
    let rows = statement.query_map([], |row| {
        Ok(ReadingRank {
            comic_id: row.get(0)?,
            file_name: row.get(1)?,
            reading_seconds: row.get(2)?,
            open_count: row.get(3)?,
        })
    })?;
    let mut ranks = Vec::new();
    for row in rows {
        ranks.push(row?);
    }
    Ok(ranks)
}

/// 系列进度：按 `comic_info.series` 分组，给卷数与已读卷数，取前 `SERIES_LIMIT` 个。
///
/// 只统计填了系列名的条目：空系列是一堆互不相关的散本，归成一个组没有意义
///（与「未知」分桶不同——出版社缺失仍是有意义的「未知」，系列缺失不是）。
/// 排序按卷数（并列按系列名），让进度条最多的大系列先出现。
fn series_progress(
    connection: &rusqlite::Connection,
    sample_clause: &str,
) -> Result<Vec<SeriesProgress>, LibraryError> {
    let sql = format!(
        "SELECT TRIM(info.series) AS name, COUNT(*), COALESCE(SUM(info.read), 0)
         FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
         WHERE TRIM(info.series) <> ''{sample_clause}
         GROUP BY name ORDER BY COUNT(*) DESC, name LIMIT {SERIES_LIMIT}"
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        Ok(SeriesProgress {
            series: row.get(0)?,
            total: row.get::<_, i64>(1)? as u32,
            read: row.get::<_, i64>(2)? as u32,
        })
    })?;
    let mut progress = Vec::new();
    for row in rows {
        progress.push(row?);
    }
    Ok(progress)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn write_book(dir: &std::path::Path, file_name: &str, xml: &str, tag: u8) {
        let file = std::fs::File::create(dir.join(file_name)).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        writer.write_all(xml.as_bytes()).expect("元数据");
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([tag, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
    }

    fn seeded() -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_book(
            dir.path(),
            "a.cbz",
            "<ComicInfo><Series>星落</Series><Number>1</Number><Publisher>某某社</Publisher><Year>1994</Year></ComicInfo>",
            1,
        );
        write_book(
            dir.path(),
            "b.cbz",
            "<ComicInfo><Series>星落</Series><Number>2</Number><Publisher>某某社</Publisher><Year>2003</Year></ComicInfo>",
            2,
        );
        // 出版社/年份都缺失的一本：必须落进「未知」分桶
        write_book(
            dir.path(),
            "c.cbz",
            "<ComicInfo><Series>星落</Series><Number>3</Number></ComicInfo>",
            3,
        );
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        (dir, store)
    }

    fn comic_id(store: &LibraryStore, file_name: &str) -> i64 {
        store
            .list_comics(100)
            .expect("列表")
            .into_iter()
            .find(|row| row.file_name == file_name)
            .expect("存在")
            .id
    }

    #[test]
    fn totals_and_distributions_match_direct_sql() {
        let (_dir, store) = seeded();
        let stats = store.stats(1_700_000_000, 0).expect("统计");
        assert_eq!(stats.comics, 3);
        assert!(!stats.sampled);
        assert_eq!(stats.sample_step, 1);
        assert_eq!(stats.unread, 3);
        assert_eq!(stats.read + stats.in_progress, 0);
        // 体积/页数与会话里的直接查询一致
        let (size, pages): (i64, i64) = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT COALESCE(SUM(c.size_bytes), 0), COALESCE(SUM(info.num_pages), 0)
                 FROM comic c JOIN comic_info info ON info.id = c.comic_info_id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("查询");
        assert_eq!(stats.size_bytes, size);
        assert_eq!(stats.pages, pages);
        assert_eq!(stats.largest.len(), 3);
        assert!(stats.largest[0].size_bytes >= stats.largest[1].size_bytes);
    }

    #[test]
    fn unknown_buckets_keep_rows_instead_of_dropping_them() {
        let (_dir, store) = seeded();
        let stats = store.stats(1_700_000_000, 0).expect("统计");
        let publisher_unknown = stats
            .by_publisher
            .iter()
            .find(|bucket| bucket.label == "未知")
            .expect("出版社未知分桶");
        assert_eq!(publisher_unknown.count, 1, "缺出版社的那本要算进未知");
        let decade_unknown = stats
            .by_decade
            .iter()
            .find(|bucket| bucket.label == "未知")
            .expect("年代未知分桶");
        assert_eq!(decade_unknown.count, 1);
        // 有年份的两本分别落在 1990 / 2000 年代
        let decades: Vec<&str> = stats
            .by_decade
            .iter()
            .map(|bucket| bucket.label.as_str())
            .collect();
        assert!(decades.contains(&"1990"));
        assert!(decades.contains(&"2000"));
    }

    #[test]
    fn reading_rank_orders_by_time_and_opens_with_stable_ties() {
        let (_dir, store) = seeded();
        let a = comic_id(&store, "a.cbz");
        let b = comic_id(&store, "b.cbz");
        let c = comic_id(&store, "c.cbz");
        // 连接是互斥的：写完账本必须放锁，`stats()` 才能再取一次（不然自锁）
        {
            let connection = store.connection().expect("连接");
            // a：时间最长但只开过 1 次；b：时间最短但开过 5 次；c：没读过（不该进榜）
            for (comic_id, seconds, opens) in [(a, 3_600, 1), (b, 600, 5), (c, 0, 0)] {
                connection
                    .execute(
                        "UPDATE comic_info SET reading_seconds = ?1, open_count = ?2
                         WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?3)",
                        rusqlite::params![seconds, opens, comic_id],
                    )
                    .expect("写账本");
            }
        }

        let stats = store.stats(1_700_000_000, 0).expect("统计");
        assert_eq!(stats.total_reading_seconds, 4_200);
        assert_eq!(stats.total_open_count, 6);
        let by_time: Vec<&str> = stats
            .top_by_reading_time
            .iter()
            .map(|rank| rank.file_name.as_str())
            .collect();
        assert_eq!(by_time, vec!["a.cbz", "b.cbz"], "没读过的不进榜单");
        assert_eq!(stats.top_by_reading_time[0].reading_seconds, 3_600);
        let by_opens: Vec<&str> = stats
            .top_by_open_count
            .iter()
            .map(|rank| rank.file_name.as_str())
            .collect();
        assert_eq!(by_opens, vec!["b.cbz", "a.cbz"]);
        assert_eq!(stats.top_by_open_count[0].open_count, 5);
        assert_eq!(
            stats
                .top_by_open_count
                .iter()
                .map(|rank| rank.comic_id)
                .collect::<Vec<_>>(),
            vec![b, a],
            "名次对应的就是库里那两本"
        );
    }

    #[test]
    fn reading_average_completion_and_series_progress_track_the_ledger() {
        let (_dir, store) = seeded();
        let a = comic_id(&store, "a.cbz");
        let b = comic_id(&store, "b.cbz");
        let c = comic_id(&store, "c.cbz");
        {
            let connection = store.connection().expect("连接");
            // a 已读 1 小时、b 在读 10 分钟、c 没有阅读记录
            for (comic_id, seconds, opens, read) in [(a, 3_600, 2, 1), (b, 600, 1, 0)] {
                connection
                    .execute(
                        "UPDATE comic_info SET reading_seconds = ?1, open_count = ?2,
                                read = ?3, has_been_opened = 1
                         WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?4)",
                        rusqlite::params![seconds, opens, read, comic_id],
                    )
                    .expect("写账本");
            }
            // 把 c 的系列清空：空系列不进系列榜（散本归组没有意义）
            connection
                .execute(
                    "UPDATE comic_info SET series = ''
                     WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?1)",
                    rusqlite::params![c],
                )
                .expect("清空系列");
        }

        let stats = store.stats(1_700_000_000, 0).expect("统计");
        assert_eq!(stats.with_reading_record, 2, "只有 a、b 有阅读记录");
        assert_eq!(
            stats.series_progress.len(),
            1,
            "只有「星落」有系列名：{:#?}",
            stats.series_progress
        );
        let series = &stats.series_progress[0];
        assert_eq!(series.series, "星落");
        assert_eq!(series.total, 2, "系列里只剩 a、b 两卷");
        assert_eq!(series.read, 1, "其中 a 已读");
    }

    #[test]
    fn reading_state_and_recent_days_track_progress() {
        let (_dir, store) = seeded();
        let now = 1_700_000_000;
        let a = comic_id(&store, "a.cbz");
        let b = comic_id(&store, "b.cbz");
        // 直接写库设置阅读状态（不走 set_progress：样本只有 1 页，会被自动判成已读）
        store
            .connection()
            .expect("连接")
            .execute(
                "UPDATE comic_info SET read = 1, has_been_opened = 1,
                        current_page = 1, last_time_opened = ?1
                 WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?2)",
                rusqlite::params![now, a],
            )
            .expect("a 设为已读");
        store
            .connection()
            .expect("连接")
            .execute(
                "UPDATE comic_info SET read = 0, has_been_opened = 1,
                        current_page = 1, last_time_opened = ?1
                 WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?2)",
                rusqlite::params![now - 3 * DAY_SECONDS, b],
            )
            .expect("b 设为在读");

        let stats = store.stats(now, 0).expect("统计");
        assert_eq!(stats.read, 1, "stats={stats:?}");
        assert_eq!(stats.in_progress, 1, "stats={stats:?}");
        assert_eq!(stats.unread, 1, "stats={stats:?}");
        assert_eq!(stats.recent_days.len(), RECENT_DAYS as usize, "补齐 30 天");
        // a 记在窗口最后一天、b 记在 3 天前
        let counts: Vec<u32> = stats
            .recent_days
            .iter()
            .map(|bucket| bucket.count)
            .collect();
        assert_eq!(counts.iter().sum::<u32>(), 2);
        assert_eq!(counts[0], 0, "30 天窗口的头一天没有阅读");
        assert_eq!(counts[RECENT_DAYS as usize - 1], 1, "今天读了 a");
        assert_eq!(
            stats.recent_days[RECENT_DAYS as usize - 1 - 3].count,
            1,
            "3 天前那一格是 b"
        );
        let oldest_label = &stats.recent_days[0].label;
        assert_eq!(
            oldest_label.parse::<i64>().expect("时间戳"),
            (now.div_euclid(DAY_SECONDS) - (RECENT_DAYS - 1)) * DAY_SECONDS
        );
    }

    /// 本地时区归日（2026-10-02 修正）：东八区凌晨打开的漫画算「今天」，
    /// 桶标签仍是「本地零点对应的 epoch 秒」（UI 侧 format_day 直接可用）。
    #[test]
    fn recent_days_use_the_callers_local_timezone() {
        let (_dir, store) = seeded();
        let offset = 8 * 3_600_i64; // 东八区
        // 任意一个本地日的 00:30（epoch 秒）：本地日号 day → 本地零点 = day*86400 - offset
        let local_day = 20_700_i64;
        let local_0030 = local_day * DAY_SECONDS - offset + 1_800;
        let comic = comic_id(&store, "a.cbz");
        store
            .connection()
            .expect("连接")
            .execute(
                "UPDATE comic_info SET has_been_opened = 1, last_time_opened = ?1
                 WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?2)",
                rusqlite::params![local_0030, comic],
            )
            .expect("写打开时间");

        // 用「同一时刻」当 now：该漫画必须落在最后一格（今天）
        let stats = store
            .stats(local_0030, offset as i32)
            .expect("按本地时区统计");
        let last = stats.recent_days.last().expect("最后一格");
        assert_eq!(last.count, 1, "本地凌晨打开要算今天");
        assert_eq!(
            last.label.parse::<i64>().expect("时间戳") % DAY_SECONDS,
            (DAY_SECONDS - offset).rem_euclid(DAY_SECONDS),
            "标签应是本地零点（UTC 前一天 16:00）"
        );

        // 同一时刻按 UTC 归日：漫画仍在「最后一格」，但那一格的日期边界是 UTC 零点，
        // 本地显示出来就是「昨天」——这正是修复前用户看到的问题
        let utc = store.stats(local_0030, 0).expect("按 UTC 统计");
        let utc_last = utc.recent_days.last().expect("最后一格");
        assert_eq!(utc_last.count, 1, "UTC 口径下也会落在同一格");
        assert_eq!(
            utc_last.label.parse::<i64>().expect("时间戳") % DAY_SECONDS,
            0,
            "UTC 桶的边界是 UTC 零点"
        );
        assert_ne!(
            utc_last.label, last.label,
            "两种口径给出的日期标签不同（本地日 vs UTC 日）"
        );
    }

    /// 验收：20,000 项目录统计 ≤ 500 ms（与 M4 的验收样本同样用 `--ignored` 显式跑）。
    #[test]
    #[ignore = "20k 项目录的性能样本：cargo test -p comic-library-core -- --ignored stats_20k"]
    fn stats_on_20k_library_finish_under_500_ms() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "大库").expect("建库");
        {
            let mut connection = store.connection().expect("连接");
            let transaction = connection.transaction().expect("事务");
            // 直接写库构造 20,000 条（比生成真实文件快得多，用来量 SQL 聚合本身）
            for index in 0..20_000i64 {
                transaction
                    .execute(
                        "INSERT INTO comic_info (id, hash, num_pages, title, series, number,
                            publisher, year, rating, read, current_page, has_been_opened,
                            last_time_opened, added)
                         VALUES (?1, ?2, 100, ?3, ?4, ?5, ?6, ?7, ?8, 0, 1, ?9, ?10, 0)",
                        rusqlite::params![
                            index + 1,
                            format!("hash-{index}"),
                            format!("第 {index} 部"),
                            format!("系列 {}", index % 500),
                            (index % 40).to_string(),
                            if index % 7 == 0 {
                                String::new()
                            } else {
                                format!("出版社 {}", index % 25)
                            },
                            if index % 9 == 0 {
                                None
                            } else {
                                Some(1990 + index % 35)
                            },
                            (index % 11) as f64 / 2.0,
                            i64::from(index % 3 == 0),
                            if index % 5 == 0 {
                                Some(1_700_000_000)
                            } else {
                                None
                            },
                        ],
                    )
                    .expect("插入元数据");
                transaction
                    .execute(
                        "INSERT INTO comic (id, parent_id, comic_info_id, file_name, path,
                            size_bytes, mtime, added)
                         VALUES (?1, 0, ?1, ?2, ?3, ?4, 0, 0)",
                        rusqlite::params![
                            index + 1,
                            format!("book{index}.cbz"),
                            format!("book{index}.cbz"),
                            1_000_000 + index * 1_000,
                        ],
                    )
                    .expect("插入漫画");
            }
            transaction.commit().expect("提交");
        }

        let started = std::time::Instant::now();
        let stats = store.stats(1_700_000_000, 0).expect("统计");
        let elapsed = started.elapsed();
        assert_eq!(stats.comics, 20_000);
        assert!(!stats.sampled, "2 万条仍走精确统计");
        assert!(
            elapsed < std::time::Duration::from_millis(500),
            "20,000 项统计耗时 {elapsed:?}，超过 500 ms 门槛"
        );
        // `--nocapture` 时把实测值打出来，方便把数字写进 docs/08 的证据表
        println!("20k 统计耗时: {elapsed:?}");
    }
}
