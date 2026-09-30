//! 库查询：列表、搜索与排序（见 `docs/05` LIB-08/LIB-10/LIB-11）。

use comic_core::clock::Clock;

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
    /// 封面版本号（界面用 `?v=` 触发缓存失效）。
    pub cover_stamp: i64,
    /// 文件是否已在磁盘上消失（扫描时标记）。
    pub missing: bool,
    /// 是否收藏（系统默认列表 favorites）。
    pub favorite: bool,
    /// 文件体积（字节，悬停信息卡用）。
    pub size_bytes: i64,
    /// 入库时间（UTC 秒）。
    pub added_at: i64,
}

/// 侧栏默认列表（见 `docs/05` LIB-12/LIB-17）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryFilter {
    #[default]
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    #[default]
    FileName,
    Title,
    Series,
    Number,
    Volume,
    Publisher,
    Year,
    Rating,
    PageCount,
    Size,
    Added,
    LastOpened,
}

/// 排序方向（LIB-11 的「升序/降序」切换）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortDirection {
    #[default]
    Asc,
    Desc,
}

impl SortDirection {
    fn as_sql(self) -> &'static str {
        match self {
            SortDirection::Asc => "ASC",
            SortDirection::Desc => "DESC",
        }
    }
}

impl SortKey {
    /// 白名单映射到 SQL（禁止拼接用户输入）。
    ///
    /// 返回 `(缺失判定表达式, 排序表达式)`：缺失判定固定 `ASC`（缺失项始终在后，见 LIB-11 边界），
    /// 排序表达式按用户选择的方向。自然序与 `archive::natural_sort` 同源（SQL 侧注册的
    /// `natural_key` 函数，见 store.rs）。
    fn order_expressions(self) -> (&'static str, &'static str) {
        match self {
            SortKey::FileName => ("", "natural_key(c.file_name)"),
            SortKey::Title => ("ci.title = ''", "natural_key(ci.title)"),
            SortKey::Series => (
                "ci.series = ''",
                "natural_key(ci.series) || natural_key(ci.number)",
            ),
            SortKey::Number => ("ci.number = ''", "natural_key(ci.number)"),
            SortKey::Volume => ("ci.volume = ''", "natural_key(ci.volume)"),
            SortKey::Publisher => ("ci.publisher = ''", "natural_key(ci.publisher)"),
            SortKey::Year => ("ci.year IS NULL", "ci.year"),
            SortKey::Rating => ("", "ci.rating"),
            SortKey::PageCount => ("", "COALESCE(ci.num_pages, 0)"),
            SortKey::Size => ("", "c.size_bytes"),
            SortKey::Added => ("", "c.added"),
            SortKey::LastOpened => ("ci.last_time_opened IS NULL", "ci.last_time_opened"),
        }
    }

    /// 组合出 `ORDER BY`（缺失项在后 + 用户方向 + `c.id` 稳定次序）。
    fn order_by(self, direction: SortDirection) -> String {
        let (nulls, expression) = self.order_expressions();
        if nulls.is_empty() {
            format!("{expression} {}, c.id ASC", direction.as_sql())
        } else {
            format!("{nulls} ASC, {expression} {}, c.id ASC", direction.as_sql())
        }
    }
}

/// 网格查询参数（命名对象；命中范围 = 关键词 + 排序 + 侧栏筛选 + 标签/列表/目录范围）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchQuery {
    pub keyword: String,
    pub sort: SortKey,
    pub filter: LibraryFilter,
    /// 只看该标签（None = 不限）。
    pub label_id: Option<i64>,
    /// 只看该阅读列表（None = 不限）；选中列表时按列表顺序排列。
    pub list_id: Option<i64>,
    /// 只看该目录及其子目录（None = 整库）。
    pub folder_id: Option<i64>,
    /// 只看收藏（LIB-17）。
    pub favorites_only: bool,
    /// 排序方向（默认升序）。
    pub direction: SortDirection,
    /// 0 = 不限制。
    pub limit: u32,
}

const SELECT_COLUMNS: &str = "c.id, c.file_name, c.path, COALESCE(ci.num_pages, 0), ci.cover_file,
     COALESCE(ci.title, ''), COALESCE(ci.series, ''), COALESCE(ci.number, ''),
     COALESCE(ci.writer, ''), COALESCE(ci.publisher, ''), ci.year,
     ci.read, ci.current_page, ci.rating, ci.cover_page, ci.cover_stamp, c.missing,
     fav.comic_id IS NOT NULL, c.size_bytes, c.added";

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
        cover_stamp: row.get(15)?,
        missing: row.get::<_, i64>(16)? != 0,
        favorite: row.get::<_, i64>(17)? != 0,
        size_bytes: row.get(18)?,
        added_at: row.get(19)?,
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
        self.search(&SearchQuery {
            keyword: query.to_string(),
            sort,
            filter,
            limit,
            ..Default::default()
        })
    }

    /// 完整查询：关键词 + 排序 + 默认列表筛选 + 标签 / 阅读列表 / 目录范围。
    ///
    /// 关键词走搜索语法引擎（`docs/05` LIB-10）：词法 → AST → 参数化 SQL；语法错误返回
    /// `LibraryError::Search`（含出错位置），界面据此在搜索框下方提示并保留上次结果。
    /// 指定 `list_id` 时按 `comic_reading_list.ordering` 排列（拖拽排序的结果，见 LIB-16）。
    pub fn search(&self, params: &SearchQuery) -> Result<Vec<ComicRow>, LibraryError> {
        let connection = self.connection()?;
        // 时间只在 IO 边界读取一次（词典/日期字段语义需要）
        let now = comic_core::clock::SystemClock.now_unix();
        let compiled = crate::search::compile_query(&params.keyword, 1, now).map_err(|error| {
            LibraryError::Search {
                detail: error.detail(),
            }
        })?;
        let favorites_list_id = crate::favorites::FAVORITES_LIST_ID;
        let label_index = compiled.params.len() + 1;
        let list_index = label_index + 1;
        let limit_index = list_index + 1;
        let folder_index = limit_index + 1;
        let favorites_index = folder_index + 1;
        let rank_index = favorites_index + 1;
        // 裸文本查询（非列表视图）用 FTS 相关度优先排序；过滤仍走 LIKE 保证子串召回（见 search::fts）
        let rank = if params.list_id.is_none() {
            compiled
                .free_text
                .as_deref()
                .and_then(|text| LibraryStore::fts_rank_clause(text, rank_index))
        } else {
            None
        };
        let order_by = if let Some((rank_order, _)) = &rank {
            format!(
                "{rank_order},
{}",
                params.sort.order_by(params.direction)
            )
        } else if params.list_id.is_some() {
            format!(
                "(SELECT cr.ordering FROM comic_reading_list cr
                   WHERE cr.comic_id = c.id AND cr.reading_list_id = ?{list_index}) ASC, c.id ASC"
            )
        } else {
            params.sort.order_by(params.direction)
        };
        let sql = format!(
            "SELECT {SELECT_COLUMNS}
             FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
             LEFT JOIN comic_default_list fav
                    ON fav.comic_id = c.id AND fav.default_list_id = {favorites_list_id}
             WHERE ({})
               AND (?{label_index} IS NULL OR EXISTS (SELECT 1 FROM comic_label cl WHERE cl.comic_id = c.id AND cl.label_id = ?{label_index}))
               AND (?{list_index} IS NULL OR EXISTS (SELECT 1 FROM comic_reading_list cr WHERE cr.comic_id = c.id AND cr.reading_list_id = ?{list_index}))
               AND (?{folder_index} IS NULL OR c.parent_id IN (
                    WITH RECURSIVE subtree(id) AS (
                        SELECT ?{folder_index}
                        UNION ALL
                        SELECT child.id FROM folder child JOIN subtree ON child.parent_id = subtree.id
                    )
                    SELECT id FROM subtree))
               AND (?{favorites_index} = 0 OR fav.comic_id IS NOT NULL)
               AND ({})
             ORDER BY {}
             LIMIT ?{limit_index}",
            params.filter.where_clause(),
            compiled.where_sql,
            order_by
        );
        let mut statement = connection.prepare(&sql)?;
        let effective_limit = if params.limit == 0 {
            i64::MAX
        } else {
            i64::from(params.limit)
        };
        let mut bindings = compiled.params;
        bindings.push(match params.label_id {
            Some(label_id) => rusqlite::types::Value::Integer(label_id),
            None => rusqlite::types::Value::Null,
        });
        bindings.push(match params.list_id {
            Some(list_id) => rusqlite::types::Value::Integer(list_id),
            None => rusqlite::types::Value::Null,
        });
        bindings.push(rusqlite::types::Value::Integer(effective_limit));
        bindings.push(match params.folder_id {
            Some(folder_id) => rusqlite::types::Value::Integer(folder_id),
            None => rusqlite::types::Value::Null,
        });
        bindings.push(rusqlite::types::Value::Integer(i64::from(
            params.favorites_only,
        )));
        if let Some((_, match_value)) = rank {
            bindings.push(match_value);
        }
        let rows = statement.query_map(rusqlite::params_from_iter(bindings), row_from)?;
        let mut comics = Vec::new();
        for row in rows {
            comics.push(row?);
        }
        Ok(comics)
    }

    /// 命中总数（LIB-10：分页与「找到 N 部」用，单独 `COUNT(*)`）。
    pub fn search_count(&self, params: &SearchQuery) -> Result<u32, LibraryError> {
        let connection = self.connection()?;
        let now = comic_core::clock::SystemClock.now_unix();
        let compiled = crate::search::compile_query(&params.keyword, 1, now).map_err(|error| {
            LibraryError::Search {
                detail: error.detail(),
            }
        })?;
        let label_index = compiled.params.len() + 1;
        let list_index = label_index + 1;
        let folder_index = list_index + 1;
        let favorites_index = folder_index + 1;
        let favorites_list_id = crate::favorites::FAVORITES_LIST_ID;
        let sql = format!(
            "SELECT COUNT(*)
             FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
             LEFT JOIN comic_default_list fav
                    ON fav.comic_id = c.id AND fav.default_list_id = {favorites_list_id}
             WHERE ({})
               AND (?{label_index} IS NULL OR EXISTS (SELECT 1 FROM comic_label cl WHERE cl.comic_id = c.id AND cl.label_id = ?{label_index}))
               AND (?{list_index} IS NULL OR EXISTS (SELECT 1 FROM comic_reading_list cr WHERE cr.comic_id = c.id AND cr.reading_list_id = ?{list_index}))
               AND (?{folder_index} IS NULL OR c.parent_id IN (
                    WITH RECURSIVE subtree(id) AS (
                        SELECT ?{folder_index}
                        UNION ALL
                        SELECT child.id FROM folder child JOIN subtree ON child.parent_id = subtree.id
                    )
                    SELECT id FROM subtree))
               AND (?{favorites_index} = 0 OR fav.comic_id IS NOT NULL)
               AND ({})",
            params.filter.where_clause(),
            compiled.where_sql
        );
        let mut bindings = compiled.params;
        bindings.push(match params.label_id {
            Some(label_id) => rusqlite::types::Value::Integer(label_id),
            None => rusqlite::types::Value::Null,
        });
        bindings.push(match params.list_id {
            Some(list_id) => rusqlite::types::Value::Integer(list_id),
            None => rusqlite::types::Value::Null,
        });
        bindings.push(match params.folder_id {
            Some(folder_id) => rusqlite::types::Value::Integer(folder_id),
            None => rusqlite::types::Value::Null,
        });
        bindings.push(rusqlite::types::Value::Integer(i64::from(
            params.favorites_only,
        )));
        let mut statement = connection.prepare(&sql)?;
        let count: i64 =
            statement.query_row(rusqlite::params_from_iter(bindings), |row| row.get(0))?;
        Ok(count as u32)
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
                    "<ComicInfo><Series>{series}</Series><Number>{number}</Number><Writer>{writer}</Writer>\
                     <Penciller>Lee</Penciller><Count>12</Count><Year>2020</Year></ComicInfo>"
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

    /// 裸文本搜索覆盖**库内相对路径**（目录名）：用户 2026-10-01 反馈——
    /// 很多漫画按「社保日期 / 2026-9-4」这类目录名找，只搜文件名会「搜了几个都搜不到」。
    #[test]
    fn search_matches_library_relative_path_segments() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let folder = dir.path().join("社保日期").join("2026-9-4");
        std::fs::create_dir_all(&folder).expect("建目录");
        write_cbz(&folder, "c.cbz", "无关系列", "1", "无名");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

        for keyword in ["社保日期", "2026-9-4", "c.cbz"] {
            assert_eq!(
                store
                    .search_comics(keyword, SortKey::FileName, 0)
                    .expect("搜索")
                    .len(),
                1,
                "「{keyword}」应命中 1 部（目录名与文件名都在搜索范围内）"
            );
        }
    }

    /// NFC / NFD 规范化：macOS 的 readdir 给 **NFD**（`ギャル` = `キ` + U+3099），
    /// 输入法给 **NFC**，字节比较会让日文标题搜不到（用户 2026-10-01 反馈）。
    #[test]
    fn search_matches_across_nfc_and_nfd_forms() {
        use unicode_normalization::UnicodeNormalization;

        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let nfd_name: String = "ギャル.cbz".nfd().collect();
        assert_ne!(nfd_name, "ギャル.cbz", "夹具应是 NFD 形式（组合字符）");
        write_cbz(dir.path(), &nfd_name, "无关系列", "1", "无名");
        write_cbz(dir.path(), "ギャル 2.cbz", "另一系列", "2", "无名");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

        let stored: Vec<String> = store
            .list_comics(0)
            .expect("列表")
            .into_iter()
            .map(|comic| comic.file_name)
            .collect();
        assert!(
            stored.iter().any(|name| name.contains('\u{3099}')),
            "库里应存有一份 NFD 文件名（组合浊点），实际 {stored:?}"
        );

        // NFC 输入：NFD 与 NFC 两份文件都要命中
        assert_eq!(
            store
                .search_comics("ギャル", SortKey::FileName, 0)
                .expect("NFC 搜索")
                .len(),
            2,
            "NFC 输入应同时命中 NFD 与 NFC 文件名"
        );
        // NFD 输入：同样两份都命中
        let nfd_keyword: String = "ギャル".nfd().collect();
        assert_eq!(
            store
                .search_comics(&nfd_keyword, SortKey::FileName, 0)
                .expect("NFD 搜索")
                .len(),
            2,
            "NFD 输入同样应命中两份"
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
    fn sorts_series_number_naturally() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for number in ["10", "2", "1"] {
            write_cbz(
                dir.path(),
                &format!("n{number}.cbz"),
                "星落",
                number,
                "张三",
            );
        }
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

        let numbers: Vec<String> = store
            .search(&SearchQuery {
                sort: SortKey::Series,
                ..Default::default()
            })
            .expect("排序")
            .into_iter()
            .map(|comic| comic.number)
            .collect();
        assert_eq!(numbers, vec!["1", "2", "10"], "期号应按自然序而不是字典序");
    }

    #[test]
    fn supports_the_twelve_sort_keys() {
        let (_dir, store) = seeded_library();
        for key in [
            SortKey::FileName,
            SortKey::Title,
            SortKey::Series,
            SortKey::Number,
            SortKey::Volume,
            SortKey::Publisher,
            SortKey::Year,
            SortKey::Rating,
            SortKey::PageCount,
            SortKey::Size,
            SortKey::Added,
            SortKey::LastOpened,
        ] {
            let rows = store
                .search(&SearchQuery {
                    sort: key,
                    ..Default::default()
                })
                .unwrap_or_else(|error| panic!("排序键 {key:?} 失败：{error:?}"));
            assert_eq!(rows.len(), 2, "{key:?}");
        }
    }

    #[test]
    fn sort_direction_flips_order_and_keeps_missing_last() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "a.cbz", "甲", "1", "张三");
        write_cbz(dir.path(), "b.cbz", "乙", "2", "李四");
        write_cbz(dir.path(), "c.cbz", "丙", "3", "王五");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comics = store.list_comics(0).expect("列表");
        store.set_rating(comics[0].id, 2.0).expect("评分");
        store.set_rating(comics[1].id, 5.0).expect("评分");

        let asc: Vec<f64> = store
            .search(&SearchQuery {
                sort: SortKey::Rating,
                direction: SortDirection::Asc,
                ..Default::default()
            })
            .expect("升序")
            .into_iter()
            .map(|comic| comic.rating)
            .collect();
        assert_eq!(asc, vec![0.0, 2.0, 5.0]);

        let desc: Vec<f64> = store
            .search(&SearchQuery {
                sort: SortKey::Rating,
                direction: SortDirection::Desc,
                ..Default::default()
            })
            .expect("降序")
            .into_iter()
            .map(|comic| comic.rating)
            .collect();
        assert_eq!(desc, vec![5.0, 2.0, 0.0]);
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
            .search(&SearchQuery {
                label_id: Some(label.id),
                ..Default::default()
            })
            .expect("按标签");
        assert_eq!(by_label.len(), 1);
        assert_eq!(by_label[0].id, comics[0].id);

        let by_list = store
            .search(&SearchQuery {
                list_id: Some(list.id),
                ..Default::default()
            })
            .expect("按列表");
        assert_eq!(by_list.len(), 1);

        let none = store
            .search(&SearchQuery {
                label_id: Some(999),
                ..Default::default()
            })
            .expect("不存在的标签");
        assert!(none.is_empty());
    }

    #[test]
    fn folder_scope_includes_descendants() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        std::fs::create_dir_all(dir.path().join("连载/第一卷")).expect("建目录");
        write_cbz(dir.path(), "根.cbz", "根", "0", "张三");
        write_cbz(dir.path(), "连载/第一卷/01.cbz", "连载", "1", "张三");
        write_cbz(dir.path(), "连载/第二卷.cbz", "连载", "2", "张三");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

        let series = store
            .list_folders()
            .expect("目录树")
            .into_iter()
            .find(|node| node.path == "连载")
            .expect("连载目录");
        let scoped = store
            .search(&SearchQuery {
                folder_id: Some(series.id),
                ..Default::default()
            })
            .expect("按目录");
        let names: Vec<String> = scoped.into_iter().map(|comic| comic.file_name).collect();
        assert_eq!(
            names,
            vec!["01.cbz", "第二卷.cbz"],
            "应含子目录漫画，不含根目录漫画"
        );
    }

    #[test]
    fn list_scope_uses_manual_ordering() {
        let (_dir, store) = seeded_library();
        let comics = store.list_comics(0).expect("列表");
        let list = store.create_reading_list("待读").expect("列表");
        let second = comics.iter().find(|c| c.file_name == "b.cbz").expect("b");
        let first = comics.iter().find(|c| c.file_name == "a.cbz").expect("a");
        store
            .set_comic_in_list(second.id, list.id, true)
            .expect("加入");
        store
            .set_comic_in_list(first.id, list.id, true)
            .expect("加入");

        let ordered = store
            .search(&SearchQuery {
                list_id: Some(list.id),
                sort: SortKey::FileName,
                ..Default::default()
            })
            .expect("列表顺序");
        let names: Vec<String> = ordered.into_iter().map(|comic| comic.file_name).collect();
        assert_eq!(
            names,
            vec!["b.cbz", "a.cbz"],
            "列表视图按手工顺序，不受排序键影响"
        );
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

    #[test]
    fn search_syntax_filters_by_field_and_state() {
        let (_dir, store) = seeded_library();
        let comics = store.list_comics(0).expect("列表");
        store.set_rating(comics[0].id, 5.0).expect("评分");

        let by_series = store
            .search(&SearchQuery {
                keyword: "series:星落".to_string(),
                ..Default::default()
            })
            .expect("按系列");
        assert_eq!(by_series.len(), 1);
        assert_eq!(by_series[0].id, comics[0].id);

        let by_rating = store
            .search(&SearchQuery {
                keyword: "rating>=4".to_string(),
                ..Default::default()
            })
            .expect("按评分");
        assert_eq!(by_rating.len(), 1);

        let unread = store
            .search(&SearchQuery {
                keyword: "read:false hasBeenOpened:false".to_string(),
                ..Default::default()
            })
            .expect("按阅读状态");
        assert_eq!(unread.len(), 2);

        let recent = store
            .search(&SearchQuery {
                keyword: "added<7".to_string(),
                ..Default::default()
            })
            .expect("按添加时间");
        assert_eq!(recent.len(), 2, "刚入库的两本都在最近 7 天内");

        let older = store
            .search(&SearchQuery {
                keyword: "added>30".to_string(),
                ..Default::default()
            })
            .expect("30 天前");
        assert!(older.is_empty());
    }

    #[test]
    fn search_syntax_matches_labels_and_lists_by_name() {
        let (_dir, store) = seeded_library();
        let comics = store.list_comics(0).expect("列表");
        let label = store.create_label("待重读", None).expect("标签");
        let list = store.create_reading_list("周末读").expect("列表");
        store
            .set_comic_label(comics[0].id, label.id, true)
            .expect("打标签");
        store
            .set_comic_in_list(comics[1].id, list.id, true)
            .expect("加入列表");

        let by_label = store
            .search(&SearchQuery {
                keyword: "label:待重读".to_string(),
                ..Default::default()
            })
            .expect("按标签名");
        assert_eq!(by_label.len(), 1);
        assert_eq!(by_label[0].id, comics[0].id);

        let by_list = store
            .search(&SearchQuery {
                keyword: "list:\"周末读\"".to_string(),
                ..Default::default()
            })
            .expect("按列表名");
        assert_eq!(by_list.len(), 1);
        assert_eq!(by_list[0].id, comics[1].id);
    }

    #[test]
    fn search_syntax_reports_errors_without_touching_data() {
        let (_dir, store) = seeded_library();
        let error = store
            .search(&SearchQuery {
                keyword: "rating>=abc".to_string(),
                ..Default::default()
            })
            .expect_err("应报语法错误");
        match error {
            LibraryError::Search { detail } => {
                assert!(detail.contains("rating"), "{detail}");
                assert!(detail.contains("第"), "{detail}");
            }
            other => panic!("应为 Search 错误：{other:?}"),
        }
        assert_eq!(
            store.list_comics(0).expect("列表").len(),
            2,
            "数据不应受影响"
        );
    }

    #[test]
    fn search_syntax_covers_the_new_metadata_fields() {
        let (_dir, store) = seeded_library();
        let by_penciller = store
            .search(&SearchQuery {
                keyword: "penciller:Lee".to_string(),
                ..Default::default()
            })
            .expect("按画师");
        assert_eq!(by_penciller.len(), 2, "两本样本都写了 Penciller");

        let by_count = store
            .search(&SearchQuery {
                keyword: "count>=10".to_string(),
                ..Default::default()
            })
            .expect("按期数");
        assert_eq!(by_count.len(), 2);
    }

    #[test]
    fn search_syntax_escapes_like_wildcards() {
        let (_dir, store) = seeded_library();
        let wildcard = store
            .search(&SearchQuery {
                keyword: "filename:%".to_string(),
                ..Default::default()
            })
            .expect("通配符应被转义");
        assert!(wildcard.is_empty(), "% 不应匹配全部文件");
        let underscore = store
            .search(&SearchQuery {
                keyword: "filename:_".to_string(),
                ..Default::default()
            })
            .expect("下划线应被转义");
        assert!(underscore.is_empty(), "_ 不应匹配任意单字符");
    }
}
