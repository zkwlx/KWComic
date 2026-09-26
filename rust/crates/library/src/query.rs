//! 库查询：列表、搜索与排序（见 `docs/05` LIB-08/LIB-10/LIB-11）。

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 网格里的一部漫画（含元数据列，供信息面板与搜索使用）。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComicRow {
    pub id: i64,
    pub file_name: String,
    pub path: String,
    pub page_count: u32,
    pub cover_file: Option<String>,
    pub title: String,
    pub series: String,
    pub number: String,
    pub writer: String,
    pub publisher: String,
    pub year: Option<i64>,
    pub read: bool,
    pub current_page: u32,
    pub rating: f64,
    /// 当前封面页（1 起）。
    pub cover_page: u32,
    /// 文件是否已在磁盘上消失（扫描时标记）。
    pub missing: bool,
}

/// 侧栏默认列表（见 `docs/05` LIB-12/LIB-17）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryFilter {
    All,
    Unread,
    InProgress,
    HighlyRated,
    Recent,
}

impl LibraryFilter {
    fn where_clause(self) -> &'static str {
        match self {
            LibraryFilter::All => "1 = 1",
            LibraryFilter::Unread => "ci.has_been_opened = 0",
            LibraryFilter::InProgress => "ci.has_been_opened = 1 AND ci.read = 0",
            LibraryFilter::HighlyRated => "ci.rating >= 4",
            LibraryFilter::Recent => "c.added >= strftime('%s','now') - 7*86400",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCounts {
    pub comics: u32,
    pub folders: u32,
}

/// 排序键（与 `docs/05` LIB-11 的默认集合对齐）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    FileName,
    Series,
    Year,
    PageCount,
    Added,
}

impl SortKey {
    /// 白名单映射到 SQL（禁止拼接用户输入）。
    fn order_by(self) -> &'static str {
        match self {
            SortKey::FileName => "c.file_name COLLATE NOCASE ASC",
            SortKey::Series => "ci.series COLLATE NOCASE ASC, ci.number COLLATE NOCASE ASC",
            SortKey::Year => "ci.year IS NULL, ci.year DESC",
            SortKey::PageCount => "COALESCE(ci.num_pages, 0) DESC",
            SortKey::Added => "c.added DESC",
        }
    }
}

const SELECT_COLUMNS: &str = "c.id, c.file_name, c.path, COALESCE(ci.num_pages, 0), ci.cover_file,
     COALESCE(ci.title, ''), COALESCE(ci.series, ''), COALESCE(ci.number, ''),
     COALESCE(ci.writer, ''), COALESCE(ci.publisher, ''), ci.year,
     ci.read, ci.current_page, ci.rating, ci.cover_page, c.missing";

fn row_from(row: &rusqlite::Row<'_>) -> Result<ComicRow, rusqlite::Error> {
    Ok(ComicRow {
        id: row.get(0)?,
        file_name: row.get(1)?,
        path: row.get(2)?,
        page_count: row.get::<_, i64>(3)? as u32,
        cover_file: row.get(4)?,
        title: row.get(5)?,
        series: row.get(6)?,
        number: row.get(7)?,
        writer: row.get(8)?,
        publisher: row.get(9)?,
        year: row.get(10)?,
        read: row.get::<_, i64>(11)? != 0,
        current_page: row.get::<_, i64>(12)? as u32,
        rating: row.get(13)?,
        cover_page: row.get::<_, i64>(14)? as u32,
        missing: row.get::<_, i64>(15)? != 0,
    })
}

impl LibraryStore {
    /// 列出全部漫画（按给定排序键）。
    pub fn list_comics(&self, limit: u32) -> Result<Vec<ComicRow>, LibraryError> {
        self.search_comics("", SortKey::FileName, limit)
    }

    /// 搜索 + 排序：`query` 为空表示不过滤；命中范围为文件名/标题/系列/作者/出版社。
    pub fn search_comics(
        &self,
        query: &str,
        sort: SortKey,
        limit: u32,
    ) -> Result<Vec<ComicRow>, LibraryError> {
        self.search_filtered(query, sort, LibraryFilter::All, limit)
    }

    /// 搜索 + 排序 + 侧栏筛选（可按标签或阅读列表限定范围）。
    pub fn search_filtered(
        &self,
        query: &str,
        sort: SortKey,
        filter: LibraryFilter,
        limit: u32,
    ) -> Result<Vec<ComicRow>, LibraryError> {
        self.search_scoped(query, sort, filter, None, None, limit)
    }

    /// 完整查询：关键词 + 排序 + 默认列表筛选 + 标签 / 阅读列表范围。
    pub fn search_scoped(
        &self,
        query: &str,
        sort: SortKey,
        filter: LibraryFilter,
        label_id: Option<i64>,
        list_id: Option<i64>,
        limit: u32,
    ) -> Result<Vec<ComicRow>, LibraryError> {
        let connection = self.connection()?;
        let pattern = format!("%{}%", query.trim());
        let sql = format!(
            "SELECT {SELECT_COLUMNS}
             FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
             WHERE ({})
               AND (?2 IS NULL OR EXISTS (SELECT 1 FROM comic_label cl WHERE cl.comic_id = c.id AND cl.label_id = ?2))
               AND (?3 IS NULL OR EXISTS (SELECT 1 FROM comic_reading_list cr WHERE cr.comic_id = c.id AND cr.reading_list_id = ?3))
               AND (?1 = '%%'
                OR c.file_name LIKE ?1 COLLATE NOCASE
                OR ci.title   LIKE ?1 COLLATE NOCASE
                OR ci.series  LIKE ?1 COLLATE NOCASE
                OR ci.writer  LIKE ?1 COLLATE NOCASE
                OR ci.publisher LIKE ?1 COLLATE NOCASE)
             ORDER BY {}
             LIMIT ?4",
            filter.where_clause(),
            sort.order_by()
        );
        let mut statement = connection.prepare(&sql)?;
        let effective_limit = if limit == 0 {
            i64::MAX
        } else {
            i64::from(limit)
        };
        let rows = statement.query_map(
            rusqlite::params![pattern, label_id, list_id, effective_limit],
            row_from,
        )?;
        let mut comics = Vec::new();
        for row in rows {
            comics.push(row?);
        }
        Ok(comics)
    }

    pub fn counts(&self) -> Result<LibraryCounts, LibraryError> {
        let connection = self.connection()?;
        let comics: i64 =
            connection.query_row("SELECT COUNT(*) FROM comic", [], |row| row.get(0))?;
        let folders: i64 =
            connection.query_row("SELECT COUNT(*) FROM folder", [], |row| row.get(0))?;
        Ok(LibraryCounts {
            comics: comics as u32,
            folders: folders as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_cbz(
        dir: &std::path::Path,
        name: &str,
        series: &str,
        number: &str,
        writer: &str,
    ) -> std::path::PathBuf {
        let path = dir.join(name);
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer_zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer_zip
            .start_file("ComicInfo.xml", options)
            .expect("条目");
        writer_zip
            .write_all(
                format!(
                    "<ComicInfo><Series>{series}</Series><Number>{number}</Number><Writer>{writer}</Writer><Year>2020</Year></ComicInfo>"
                )
                .as_bytes(),
            )
            .expect("写元数据");
        writer_zip.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([9, 9, 9, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer_zip.write_all(&png).expect("写图片");
        writer_zip.finish().expect("收尾");
        path
    }

    fn seeded_library() -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "a.cbz", "星落纪年", "1", "张三");
        write_cbz(dir.path(), "b.cbz", "海畔纪事", "2", "李四");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        (dir, store)
    }

    #[test]
    fn metadata_is_stored_and_returned() {
        let (_dir, store) = seeded_library();
        let comics = store.list_comics(0).expect("列表");
        assert_eq!(comics.len(), 2);
        let star = comics
            .iter()
            .find(|c| c.file_name == "a.cbz")
            .expect("应存在");
        assert_eq!(star.series, "星落纪年");
        assert_eq!(star.number, "1");
        assert_eq!(star.writer, "张三");
        assert_eq!(star.year, Some(2020));
    }

    #[test]
    fn search_matches_series_title_writer_and_file_name() {
        let (_dir, store) = seeded_library();
        assert_eq!(
            store
                .search_comics("星落", SortKey::FileName, 0)
                .expect("搜索")
                .len(),
            1
        );
        assert_eq!(
            store
                .search_comics("李四", SortKey::FileName, 0)
                .expect("搜索")
                .len(),
            1
        );
        assert_eq!(
            store
                .search_comics("b.cbz", SortKey::FileName, 0)
                .expect("搜索")
                .len(),
            1
        );
        assert_eq!(
            store
                .search_comics("不存在", SortKey::FileName, 0)
                .expect("搜索")
                .len(),
            0
        );
        assert_eq!(
            store
                .search_comics("", SortKey::FileName, 0)
                .expect("空查询")
                .len(),
            2
        );
    }

    #[test]
    fn sorting_changes_order() {
        let (_dir, store) = seeded_library();
        let by_name = store.search_comics("", SortKey::FileName, 0).expect("排序");
        assert_eq!(by_name[0].file_name, "a.cbz");
        let by_series = store.search_comics("", SortKey::Series, 0).expect("排序");
        assert_eq!(by_series[0].series, "星落纪年", "按系列排序时中文按码点序");
    }

    #[test]
    fn scopes_by_label_and_reading_list() {
        let (_dir, store) = seeded_library();
        let comics = store.list_comics(0).expect("列表");
        let label = store.create_label("值得重读", None).expect("标签");
        let list = store.create_reading_list("2026 待读").expect("列表");
        store
            .set_comic_label(comics[0].id, label.id, true)
            .expect("打标签");
        store
            .set_comic_in_list(comics[0].id, list.id, true)
            .expect("加入列表");

        let by_label = store
            .search_scoped(
                "",
                SortKey::FileName,
                LibraryFilter::All,
                Some(label.id),
                None,
                0,
            )
            .expect("按标签");
        assert_eq!(by_label.len(), 1);
        assert_eq!(by_label[0].id, comics[0].id);

        let by_list = store
            .search_scoped(
                "",
                SortKey::FileName,
                LibraryFilter::All,
                None,
                Some(list.id),
                0,
            )
            .expect("按列表");
        assert_eq!(by_list.len(), 1);

        let none = store
            .search_scoped(
                "",
                SortKey::FileName,
                LibraryFilter::All,
                Some(999),
                None,
                0,
            )
            .expect("不存在的标签");
        assert!(none.is_empty());
    }

    #[test]
    fn limit_is_respected() {
        let (_dir, store) = seeded_library();
        assert_eq!(
            store
                .search_comics("", SortKey::FileName, 1)
                .expect("限制")
                .len(),
            1
        );
    }
}
