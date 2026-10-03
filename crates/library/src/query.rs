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

    /// 按 id 读一行（信息面板刷新用）：直接读库，不依赖界面缓存的查询结果。
    ///
    /// 为什么需要它：改评分 / 收藏 / 已读之后，界面先异步重跑查询、再异步读详情；
    /// 详情若从「上一次查询结果」取行，会读到写库前的旧值（用户 2026-10-03 反馈的
    /// 「右栏评分与网格不同步」）。这里直接从 `comic` + `comic_info` 取当前值。
    ///
    /// 返回 `Ok(None)` = 该 id 不在库里；查询错误照常向上传播。
    pub fn comic_row(&self, comic_id: i64) -> Result<Option<ComicRow>, LibraryError> {
        let connection = self.connection()?;
        let favorites_list_id = crate::favorites::FAVORITES_LIST_ID;
        let mut statement = connection.prepare(&format!(
            "SELECT {SELECT_COLUMNS}
             FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
             LEFT JOIN comic_default_list fav
                    ON fav.comic_id = c.id AND fav.default_list_id = {favorites_list_id}
             WHERE c.id = ?1"
        ))?;
        let mut rows = statement.query_map([comic_id], row_from)?;
        match rows.next() {
            Some(row) => Ok(Some(row?)),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests;
