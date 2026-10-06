//! 系列 / 卷汇总（`docs/17` 第一梯队 #2；对标 Komga/Kavita 的「系列 → 卷」两层导航）。
//!
//! 数据来源：`comic_info.series` 与 `read`（`volume` / `number` 用于卡片排序，不在这里聚合）。
//! 消费方：书库应用侧栏的「系列」分区——点一个系列 = 按 `series:"<名字>"` 过滤网格（复用现有查询）。
//!
//! 为什么不做独立的「系列详情页」：网格 + 现有排序/封面/进度已经能回答「这个系列有哪些卷」，
//! 少一个页面就少一份要维护的渲染路径（AGENTS「一个概念一个家」）。

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 一个系列的汇总。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesSummary {
    pub name: String,
    /// 库里已有的「卷」数（= 该系列的漫画条数；同一本多副本只算一条记录）。
    pub volumes: u32,
    /// 其中已读完的条数。
    pub read: u32,
    /// 期望卷数（ComicInfo `Count` 的最大值；没写 `Count` 时为 `None`）。
    pub expected: Option<u32>,
    /// 缺失卷数 = `expected - volumes`（`expected` 缺省或小于已有卷数时为 0）。
    pub missing: u32,
}

impl LibraryStore {
    /// 全部系列（按名字不区分大小写排序）；没有 `series` 的漫画不列。
    pub fn series_summaries(&self) -> Result<Vec<SeriesSummary>, LibraryError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT ci.series, COUNT(*), COALESCE(SUM(ci.read), 0),
                    COALESCE(MAX(ci.count), 0)
             FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
             WHERE TRIM(ci.series) <> ''
             GROUP BY ci.series
             ORDER BY ci.series COLLATE NOCASE",
        )?;
        let rows = statement.query_map([], |row| {
            let volumes = row.get::<_, i64>(1)? as u32;
            let expected_count = row.get::<_, i64>(3)?;
            let expected = (expected_count > 0).then_some(expected_count as u32);
            Ok(SeriesSummary {
                name: row.get(0)?,
                volumes,
                read: row.get::<_, i64>(2)? as u32,
                expected,
                missing: expected.map_or(0, |want| want.saturating_sub(volumes)),
            })
        })?;
        let mut series = Vec::new();
        for row in rows {
            series.push(row?);
        }
        Ok(series)
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::io::Write;
    use std::path::Path;

    use super::*;

    fn write_cbz(dir: &Path, name: &str, series: &str, number: &str) {
        write_cbz_with_count(dir, name, series, number, None);
    }

    fn write_cbz_with_count(
        dir: &Path,
        name: &str,
        series: &str,
        number: &str,
        count: Option<u32>,
    ) {
        let path = dir.join(name);
        let file = std::fs::File::create(&path).expect("创建 cbz");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        let count_tag = count.map_or(String::new(), |value| format!("<Count>{value}</Count>"));
        writer
            .write_all(
                format!(
                    "<ComicInfo><Series>{series}</Series><Number>{number}</Number>{count_tag}</ComicInfo>"
                )
                .as_bytes(),
            )
            .expect("元数据");
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([30, 60, 90, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("写图片");
        writer.finish().expect("收尾");
    }

    #[test]
    fn groups_by_series_and_counts_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "a1.cbz", "星落", "1");
        write_cbz(dir.path(), "a2.cbz", "星落", "2");
        write_cbz(dir.path(), "b1.cbz", "夜航", "1");
        write_cbz(dir.path(), "none.cbz", "", "1");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comics = store.list_comics(10).expect("列表");
        let a1 = comics
            .iter()
            .find(|row| row.file_name == "a1.cbz")
            .expect("存在")
            .id;
        store.set_read(a1, true).expect("标记已读");

        let series = store.series_summaries().expect("系列");
        assert_eq!(series.len(), 2, "空系列不列：{series:?}");
        let star = series.iter().find(|s| s.name == "星落").expect("星落");
        assert_eq!(star.volumes, 2);
        assert_eq!(star.read, 1);
        assert_eq!(star.expected, None, "没写 Count 时没有期望卷数");
        assert_eq!(star.missing, 0);
        let night = series.iter().find(|s| s.name == "夜航").expect("夜航");
        assert_eq!((night.volumes, night.read), (1, 0));
    }

    /// `Count`（系列总卷数）大于已有卷数时给出缺卷提示（docs/17 #2 的「缺第 3 卷」）。
    #[test]
    fn reports_missing_volumes_from_comicinfo_count() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz_with_count(dir.path(), "s1.cbz", "星落", "1", Some(5));
        write_cbz_with_count(dir.path(), "s2.cbz", "星落", "2", Some(5));
        write_cbz_with_count(dir.path(), "s4.cbz", "星落", "4", Some(5));
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

        let series = store.series_summaries().expect("系列");
        let star = series.iter().find(|s| s.name == "星落").expect("星落");
        assert_eq!(star.volumes, 3);
        assert_eq!(star.expected, Some(5));
        assert_eq!(star.missing, 2, "5 卷里只有 3 卷 → 缺 2");
    }
}
