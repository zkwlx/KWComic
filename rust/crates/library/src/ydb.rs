//! 漫画信息包导出/导入（见 `docs/05` LIB-31）：`.ydb` = SQLite，含 `db_info` + `comic_info`。
//!
//! 数据来源：库内 `comic_info` 元数据与用户状态（含标签 / 阅读列表 / 收藏）。
//! 唯一写入方：本模块（导出文件、导入时的 `comic_info` 与标签/列表关系）。
//! 消费方：`library_export_ydb` / `_ydb_preview` / `_ydb_import` IPC 与「导出/导入漫画信息…」对话框。
//!
//! 互通口径：导出写本项目的 snake_case 列；导入按列名读取，缺失列取默认值，
//! 同时接受 YACReader 的 camelCase 列名（`genere` / `synopsis` / `coverPage` / `lastTimeOpened` …）。

use std::collections::BTreeSet;
use std::path::Path;

use comic_core::clock::{Clock, SystemClock};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 本格式的版本号（`db_info.version` 写整数；TEXT 版本视为外来文件放行）。
pub const YDB_VERSION: i64 = 1;
/// `db_info.app` 里的应用名。
pub const YDB_APP: &str = "Comic Suite";
/// 预览返回的条目上限（界面只做匹配结果示意）。
pub const PREVIEW_LIMIT: usize = 200;

/// 导出结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YdbExportSummary {
    pub path: String,
    pub exported: u32,
    pub labels: u32,
    pub lists: u32,
}

/// 单条匹配结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YdbPreviewEntry {
    pub hash: String,
    pub title: String,
    pub series: String,
    pub number: String,
    /// `matched`（库内有同哈希文件）/ `unmatched`。
    pub status: &'static str,
}

/// 导入预览。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YdbPreview {
    pub total: u32,
    pub matched: u32,
    pub unmatched: u32,
    pub entries: Vec<YdbPreviewEntry>,
}

/// 导入结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YdbImportSummary {
    pub matched: u32,
    pub unmatched: u32,
    pub labels_added: u32,
    pub lists_added: u32,
}

/// `.ydb` 里一行的原始数据（列缺失时取默认值）。
#[derive(Debug, Clone, Default)]
struct YdbRow {
    hash: String,
    title: String,
    series: String,
    number: String,
    count: Option<i64>,
    volume: String,
    alternate_series: String,
    alternate_number: String,
    alternate_count: Option<i64>,
    writer: String,
    penciller: String,
    inker: String,
    colorist: String,
    letterer: String,
    cover_artist: String,
    editor: String,
    publisher: String,
    year: Option<i64>,
    genre: String,
    notes: String,
    summary: String,
    type_id: i64,
    read: bool,
    rating: f64,
    current_page: u32,
    has_been_opened: bool,
    last_time_opened: Option<i64>,
    added: Option<i64>,
    num_pages: Option<i64>,
    edited: bool,
    last_time_metadata_set: Option<i64>,
    labels: Vec<String>,
    lists: Vec<String>,
    favorite: bool,
}

impl LibraryStore {
    /// 导出选中（或全部可见）漫画的元数据与用户状态到 `path`（已存在则拒绝，避免覆盖用户文件）。
    pub fn export_ydb(
        &self,
        comic_ids: &[i64],
        path: &Path,
        now: i64,
    ) -> Result<YdbExportSummary, LibraryError> {
        if comic_ids.is_empty() {
            return Err(LibraryError::Invalid("没有选中任何漫画".to_string()));
        }
        if path.exists() {
            return Err(LibraryError::Invalid(format!(
                "目标文件已存在，请换一个名字: {}",
                path.display()
            )));
        }
        let connection = self.connection()?;
        let mut info_ids: Vec<i64> = Vec::new();
        for comic_id in comic_ids {
            let info_id: Option<i64> = connection
                .query_row(
                    "SELECT comic_info_id FROM comic WHERE id = ?1",
                    [comic_id],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(info_id) = info_id {
                if !info_ids.contains(&info_id) {
                    info_ids.push(info_id);
                }
            }
        }
        if info_ids.is_empty() {
            return Err(LibraryError::Invalid("选中的漫画都不在库中".to_string()));
        }

        let mut target = Connection::open(path)?;
        create_ydb_schema(&target, now)?;
        let transaction = target.transaction()?;
        let mut summary = YdbExportSummary {
            path: path.display().to_string(),
            exported: 0,
            labels: 0,
            lists: 0,
        };
        for info_id in info_ids {
            let labels = labels_of_info(&connection, info_id)?;
            let lists = lists_of_info(&connection, info_id)?;
            let favorite = info_is_favorite(&connection, info_id)?;
            summary.labels += labels.len() as u32;
            summary.lists += lists.len() as u32;
            let row = read_info_row(&connection, info_id, labels, lists, favorite)?;
            insert_export_row(&transaction, &row, now)?;
            summary.exported += 1;
        }
        transaction.commit()?;
        tracing::info!(
            path = %path.display(),
            exported = summary.exported,
            "漫画信息包已导出"
        );
        Ok(summary)
    }

    /// 只读预览：按哈希匹配库内记录，返回匹配 / 未匹配计数与条目。
    pub fn ydb_preview(&self, path: &Path) -> Result<YdbPreview, LibraryError> {
        let rows = read_ydb(path)?;
        let connection = self.connection()?;
        let mut preview = YdbPreview {
            total: rows.len() as u32,
            ..YdbPreview::default()
        };
        for row in rows.iter().take(PREVIEW_LIMIT) {
            let matched: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM comic_info WHERE hash = ?1)",
                [&row.hash],
                |select| select.get(0),
            )?;
            if matched {
                preview.matched += 1;
            } else {
                preview.unmatched += 1;
            }
            preview.entries.push(YdbPreviewEntry {
                hash: row.hash.clone(),
                title: row.title.clone(),
                series: row.series.clone(),
                number: row.number.clone(),
                status: if matched { "matched" } else { "unmatched" },
            });
        }
        // 超过预览上限时只统计剩余部分
        for row in rows.iter().skip(PREVIEW_LIMIT) {
            let matched: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM comic_info WHERE hash = ?1)",
                [&row.hash],
                |select| select.get(0),
            )?;
            if matched {
                preview.matched += 1;
            } else {
                preview.unmatched += 1;
            }
        }
        Ok(preview)
    }

    /// 导入：按哈希匹配；默认只填空白元数据，用户状态按「取并集」规则合并。
    ///
    /// 整批一个事务：任何一行出错都回滚，不产生半成品（LIB-31 边界）。
    pub fn import_ydb(
        &self,
        path: &Path,
        overwrite: bool,
        now: i64,
    ) -> Result<YdbImportSummary, LibraryError> {
        let rows = read_ydb(path)?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let mut summary = YdbImportSummary::default();
        for row in rows {
            let info_id: Option<i64> = transaction
                .query_row(
                    "SELECT id FROM comic_info WHERE hash = ?1",
                    [&row.hash],
                    |select| select.get(0),
                )
                .optional()?;
            let Some(info_id) = info_id else {
                summary.unmatched += 1;
                continue;
            };
            summary.matched += 1;
            apply_row(&transaction, info_id, &row, overwrite, now)?;
            let (labels_added, lists_added) = apply_taxonomy(&transaction, info_id, &row)?;
            summary.labels_added += labels_added;
            summary.lists_added += lists_added;
        }
        transaction.commit()?;
        tracing::info!(
            path = %path.display(),
            matched = summary.matched,
            unmatched = summary.unmatched,
            "漫画信息包已导入"
        );
        Ok(summary)
    }
}

/// 建导出文件的两张表（`db_info` 写版本与应用名）。
fn create_ydb_schema(target: &Connection, now: i64) -> Result<(), LibraryError> {
    target.execute_batch(
        "CREATE TABLE db_info (version INTEGER NOT NULL, app TEXT NOT NULL, exported_at INTEGER NOT NULL);
         CREATE TABLE comic_info (
             hash TEXT PRIMARY KEY,
             title TEXT NOT NULL DEFAULT '', series TEXT NOT NULL DEFAULT '',
             number TEXT NOT NULL DEFAULT '', count INTEGER, volume TEXT NOT NULL DEFAULT '',
             alternate_series TEXT NOT NULL DEFAULT '', alternate_number TEXT NOT NULL DEFAULT '',
             alternate_count INTEGER, writer TEXT NOT NULL DEFAULT '',
             penciller TEXT NOT NULL DEFAULT '', inker TEXT NOT NULL DEFAULT '',
             colorist TEXT NOT NULL DEFAULT '', letterer TEXT NOT NULL DEFAULT '',
             cover_artist TEXT NOT NULL DEFAULT '', editor TEXT NOT NULL DEFAULT '',
             publisher TEXT NOT NULL DEFAULT '', year INTEGER, genre TEXT NOT NULL DEFAULT '',
             notes TEXT NOT NULL DEFAULT '', summary TEXT NOT NULL DEFAULT '',
             type INTEGER NOT NULL DEFAULT 0, read INTEGER NOT NULL DEFAULT 0,
             rating REAL NOT NULL DEFAULT 0, current_page INTEGER NOT NULL DEFAULT 1,
             has_been_opened INTEGER NOT NULL DEFAULT 0, last_time_opened INTEGER,
             added INTEGER, num_pages INTEGER, cover_page INTEGER NOT NULL DEFAULT 1,
             edited INTEGER NOT NULL DEFAULT 0, last_time_metadata_set INTEGER,
             labels TEXT NOT NULL DEFAULT '[]', lists TEXT NOT NULL DEFAULT '[]',
             favorite INTEGER NOT NULL DEFAULT 0
         );",
    )?;
    target.execute(
        "INSERT INTO db_info (version, app, exported_at) VALUES (?1, ?2, ?3)",
        rusqlite::params![YDB_VERSION, YDB_APP, now],
    )?;
    Ok(())
}

/// 从库内读一行导出数据（含归属）。
fn read_info_row(
    connection: &Connection,
    info_id: i64,
    labels: Vec<String>,
    lists: Vec<String>,
    favorite: bool,
) -> Result<YdbRow, LibraryError> {
    connection
        .query_row(
            "SELECT hash, title, series, number, count, volume, alternate_series,
                    alternate_number, alternate_count, writer, penciller, inker, colorist,
                    letterer, cover_artist, editor, publisher, year, genre, notes, summary,
                    type, read, rating, current_page, has_been_opened, last_time_opened,
                    added, num_pages, edited, last_time_metadata_set
             FROM comic_info WHERE id = ?1",
            [info_id],
            |row| {
                Ok(YdbRow {
                    hash: row.get(0)?,
                    title: row.get(1)?,
                    series: row.get(2)?,
                    number: row.get(3)?,
                    count: row.get(4)?,
                    volume: row.get(5)?,
                    alternate_series: row.get(6)?,
                    alternate_number: row.get(7)?,
                    alternate_count: row.get(8)?,
                    writer: row.get(9)?,
                    penciller: row.get(10)?,
                    inker: row.get(11)?,
                    colorist: row.get(12)?,
                    letterer: row.get(13)?,
                    cover_artist: row.get(14)?,
                    editor: row.get(15)?,
                    publisher: row.get(16)?,
                    year: row.get(17)?,
                    genre: row.get(18)?,
                    notes: row.get(19)?,
                    summary: row.get(20)?,
                    type_id: row.get(21)?,
                    read: row.get::<_, i64>(22)? != 0,
                    rating: row.get(23)?,
                    current_page: row.get::<_, i64>(24)? as u32,
                    has_been_opened: row.get::<_, i64>(25)? != 0,
                    last_time_opened: row.get(26)?,
                    added: row.get(27)?,
                    num_pages: row.get(28)?,
                    edited: row.get::<_, i64>(29)? != 0,
                    last_time_metadata_set: row.get(30)?,
                    labels,
                    lists,
                    favorite,
                })
            },
        )
        .map_err(|_| LibraryError::NotFound(format!("元数据记录 {info_id}")))
}

/// 写一行到导出文件（列顺序与建表一致）。
fn insert_export_row(target: &Connection, row: &YdbRow, now: i64) -> Result<(), LibraryError> {
    target.execute(
        "INSERT INTO comic_info (
            hash, title, series, number, count, volume, alternate_series, alternate_number,
            alternate_count, writer, penciller, inker, colorist, letterer, cover_artist,
            editor, publisher, year, genre, notes, summary, type, read, rating, current_page,
            has_been_opened, last_time_opened, added, num_pages, cover_page, edited,
            last_time_metadata_set, labels, lists, favorite)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                 ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, 1, ?30,
                 ?31, ?32, ?33, ?34)",
        rusqlite::params![
            row.hash,
            row.title,
            row.series,
            row.number,
            row.count,
            row.volume,
            row.alternate_series,
            row.alternate_number,
            row.alternate_count,
            row.writer,
            row.penciller,
            row.inker,
            row.colorist,
            row.letterer,
            row.cover_artist,
            row.editor,
            row.publisher,
            row.year,
            row.genre,
            row.notes,
            row.summary,
            row.type_id,
            if row.read { 1 } else { 0 },
            row.rating,
            row.current_page,
            if row.has_been_opened { 1 } else { 0 },
            row.last_time_opened,
            row.added.unwrap_or(now),
            row.num_pages,
            if row.edited { 1 } else { 0 },
            row.last_time_metadata_set,
            serde_json::to_string(&row.labels).unwrap_or_else(|_| "[]".to_string()),
            serde_json::to_string(&row.lists).unwrap_or_else(|_| "[]".to_string()),
            if row.favorite { 1 } else { 0 },
        ],
    )?;
    Ok(())
}

/// 读 `.ydb`（校验 `db_info` 版本；列名缺失时取默认值，多余列忽略）。
fn read_ydb(path: &Path) -> Result<Vec<YdbRow>, LibraryError> {
    if !path.exists() {
        return Err(LibraryError::NotFound(format!(
            "找不到信息包: {}",
            path.display()
        )));
    }
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| LibraryError::Invalid(format!("无法打开信息包: {error}")))?;
    let check: String = connection
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|error| LibraryError::Invalid(format!("信息包不可读: {error}")))?;
    if check != "ok" {
        return Err(LibraryError::Invalid(format!(
            "信息包未通过完整性检查: {check}"
        )));
    }
    let has_table: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'comic_info')",
        [],
        |row| row.get(0),
    )?;
    if !has_table {
        return Err(LibraryError::Invalid(
            "信息包里没有 comic_info 表".to_string(),
        ));
    }
    check_version(&connection)?;

    let mut statement = connection.prepare("SELECT * FROM comic_info")?;
    let column_names: Vec<String> = statement
        .column_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let mut rows = Vec::new();
    let mut cursor = statement.query([])?;
    while let Some(row) = cursor.next()? {
        let get_text = |candidates: &[&str]| -> String {
            for name in candidates {
                if let Some(index) = column_index(&column_names, name) {
                    if let Ok(value) = row.get::<_, Option<String>>(index) {
                        return value.unwrap_or_default();
                    }
                }
            }
            String::new()
        };
        let get_int = |candidates: &[&str]| -> Option<i64> {
            for name in candidates {
                if let Some(index) = column_index(&column_names, name) {
                    if let Ok(value) = row.get::<_, Option<i64>>(index) {
                        return value;
                    }
                }
            }
            None
        };
        let get_float = |candidates: &[&str]| -> f64 {
            for name in candidates {
                if let Some(index) = column_index(&column_names, name) {
                    if let Ok(value) = row.get::<_, Option<f64>>(index) {
                        return value.unwrap_or(0.0);
                    }
                }
            }
            0.0
        };
        let hash = get_text(&["hash"]);
        if hash.trim().is_empty() {
            return Err(LibraryError::Invalid(
                "信息包里有一行缺少 hash，无法按内容匹配".to_string(),
            ));
        }
        rows.push(YdbRow {
            hash,
            title: get_text(&["title"]),
            series: get_text(&["series"]),
            number: get_text(&["number", "isBis"]),
            count: get_int(&["count"]),
            volume: get_text(&["volume"]),
            alternate_series: get_text(&["alternate_series", "alternateSeries"]),
            alternate_number: get_text(&["alternate_number", "alternateNumber"]),
            alternate_count: get_int(&["alternate_count", "alternateCount"]),
            writer: get_text(&["writer"]),
            penciller: get_text(&["penciller"]),
            inker: get_text(&["inker"]),
            colorist: get_text(&["colorist"]),
            letterer: get_text(&["letterer"]),
            cover_artist: get_text(&["cover_artist", "coverArtist"]),
            editor: get_text(&["editor"]),
            publisher: get_text(&["publisher"]),
            year: get_int(&["year", "date"]),
            genre: get_text(&["genre", "genere"]),
            notes: get_text(&["notes"]),
            summary: get_text(&["summary", "synopsis"]),
            type_id: get_int(&["type"]).unwrap_or(0),
            read: get_int(&["read"]).unwrap_or(0) != 0,
            rating: get_float(&["rating"]),
            current_page: get_int(&["current_page", "currentPage"])
                .unwrap_or(1)
                .max(0) as u32,
            has_been_opened: get_int(&["has_been_opened", "hasBeenOpened"]).unwrap_or(0) != 0,
            last_time_opened: get_int(&["last_time_opened", "lastTimeOpened"]),
            added: get_int(&["added"]),
            num_pages: get_int(&["num_pages", "numPages"]),
            edited: get_int(&["edited"]).unwrap_or(0) != 0,
            last_time_metadata_set: get_int(&["last_time_metadata_set", "lastTimeMetadataSet"]),
            labels: parse_string_list(&get_text(&["labels"])),
            lists: parse_string_list(&get_text(&["lists"])),
            favorite: get_int(&["favorite"]).unwrap_or(0) != 0,
        });
    }
    Ok(rows)
}

/// 版本校验：整数版本高于当前 → 提示升级应用；TEXT 版本（YACReader 等外来文件）放行。
fn check_version(connection: &Connection) -> Result<(), LibraryError> {
    let has_db_info: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'db_info')",
        [],
        |row| row.get(0),
    )?;
    if !has_db_info {
        return Ok(());
    }
    let version: Option<rusqlite::types::Value> = connection
        .query_row("SELECT version FROM db_info LIMIT 1", [], |row| row.get(0))
        .optional()?;
    if let Some(rusqlite::types::Value::Integer(number)) = version {
        if number > YDB_VERSION {
            return Err(LibraryError::Invalid(format!(
                "信息包版本 {number} 高于当前支持的 {YDB_VERSION}，请更新应用"
            )));
        }
    }
    Ok(())
}

fn column_index(columns: &[String], name: &str) -> Option<usize> {
    columns.iter().position(|column| column == name)
}

fn parse_string_list(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_else(|_| {
        // 兼容逗号分隔的旧写法
        raw.split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .collect()
    })
}

/// 写一行：默认只填空白（`overwrite = false`），用户状态始终按并集规则合并。
fn apply_row(
    connection: &Connection,
    info_id: i64,
    row: &YdbRow,
    overwrite: bool,
    now: i64,
) -> Result<(), LibraryError> {
    connection.execute(
        "UPDATE comic_info SET
            title = CASE WHEN ?2 OR TRIM(title) = '' THEN ?3 ELSE title END,
            series = CASE WHEN ?2 OR TRIM(series) = '' THEN ?4 ELSE series END,
            number = CASE WHEN ?2 OR TRIM(number) = '' THEN ?5 ELSE number END,
            count = COALESCE(CASE WHEN ?2 THEN ?6 ELSE NULL END, count, ?6),
            volume = CASE WHEN ?2 OR TRIM(volume) = '' THEN ?7 ELSE volume END,
            alternate_series = CASE WHEN ?2 OR TRIM(alternate_series) = '' THEN ?8 ELSE alternate_series END,
            alternate_number = CASE WHEN ?2 OR TRIM(alternate_number) = '' THEN ?9 ELSE alternate_number END,
            alternate_count = COALESCE(CASE WHEN ?2 THEN ?10 ELSE NULL END, alternate_count, ?10),
            writer = CASE WHEN ?2 OR TRIM(writer) = '' THEN ?11 ELSE writer END,
            penciller = CASE WHEN ?2 OR TRIM(penciller) = '' THEN ?12 ELSE penciller END,
            inker = CASE WHEN ?2 OR TRIM(inker) = '' THEN ?13 ELSE inker END,
            colorist = CASE WHEN ?2 OR TRIM(colorist) = '' THEN ?14 ELSE colorist END,
            letterer = CASE WHEN ?2 OR TRIM(letterer) = '' THEN ?15 ELSE letterer END,
            cover_artist = CASE WHEN ?2 OR TRIM(cover_artist) = '' THEN ?16 ELSE cover_artist END,
            editor = CASE WHEN ?2 OR TRIM(editor) = '' THEN ?17 ELSE editor END,
            publisher = CASE WHEN ?2 OR TRIM(publisher) = '' THEN ?18 ELSE publisher END,
            year = COALESCE(CASE WHEN ?2 THEN ?19 ELSE NULL END, year, ?19),
            genre = CASE WHEN ?2 OR TRIM(genre) = '' THEN ?20 ELSE genre END,
            notes = CASE WHEN ?2 OR TRIM(notes) = '' THEN ?21 ELSE notes END,
            summary = CASE WHEN ?2 OR TRIM(summary) = '' THEN ?22 ELSE summary END,
            type = CASE WHEN ?2 THEN ?23 ELSE type END,
            edited = MAX(edited, ?24),
            last_time_metadata_set = MAX(COALESCE(last_time_metadata_set, 0), COALESCE(?25, 0)),
            -- 用户状态：进度/评分/最近打开取较大值，布尔取或
            read = MAX(read, ?26),
            rating = MAX(rating, ?27),
            current_page = MAX(current_page, ?28),
            has_been_opened = MAX(has_been_opened, ?29),
            last_time_opened = MAX(COALESCE(last_time_opened, 0), COALESCE(?30, 0)),
            added = MIN(COALESCE(added, ?31), ?31)
         WHERE id = ?1",
        rusqlite::params![
            info_id,
            if overwrite { 1 } else { 0 },
            row.title,
            row.series,
            row.number,
            row.count,
            row.volume,
            row.alternate_series,
            row.alternate_number,
            row.alternate_count,
            row.writer,
            row.penciller,
            row.inker,
            row.colorist,
            row.letterer,
            row.cover_artist,
            row.editor,
            row.publisher,
            row.year,
            row.genre,
            row.notes,
            row.summary,
            row.type_id,
            if row.edited { 1 } else { 0 },
            row.last_time_metadata_set,
            if row.read { 1 } else { 0 },
            row.rating,
            row.current_page,
            if row.has_been_opened { 1 } else { 0 },
            row.last_time_opened,
            row.added.unwrap_or(now),
        ],
    )?;
    // 页数/封面页只在库内为空时补齐（文件自身仍是权威）
    connection.execute(
        "UPDATE comic_info SET num_pages = COALESCE(num_pages, ?2),
            cover_page = CASE WHEN cover_page <= 1 AND ?3 > 1 THEN ?3 ELSE cover_page END
         WHERE id = ?1",
        rusqlite::params![info_id, row.num_pages, row.num_pages.unwrap_or(0)],
    )?;
    Ok(())
}

/// 标签 / 列表 / 收藏合并（按名字，关系缺失则补建；返回新增关系数）。
fn apply_taxonomy(
    connection: &Connection,
    info_id: i64,
    row: &YdbRow,
) -> Result<(u32, u32), LibraryError> {
    let mut labels_added = 0;
    for name in &row.labels {
        if name.trim().is_empty() {
            continue;
        }
        let label_id: i64 = ensure_named_row(connection, "label", name)?;
        let comic_ids: Vec<i64> = comic_ids_of_info(connection, info_id)?;
        for comic_id in comic_ids {
            let inserted = connection.execute(
                "INSERT OR IGNORE INTO comic_label (comic_id, label_id) VALUES (?1, ?2)",
                rusqlite::params![comic_id, label_id],
            )?;
            labels_added += inserted as u32;
        }
    }
    let mut lists_added = 0;
    for name in &row.lists {
        if name.trim().is_empty() {
            continue;
        }
        let list_id: i64 = ensure_named_row(connection, "reading_list", name)?;
        let comic_ids: Vec<i64> = comic_ids_of_info(connection, info_id)?;
        for comic_id in comic_ids {
            let next: i64 = connection.query_row(
                "SELECT COALESCE(MAX(ordering), -1) + 1 FROM comic_reading_list WHERE reading_list_id = ?1",
                [list_id],
                |select| select.get(0),
            )?;
            let inserted = connection.execute(
                "INSERT OR IGNORE INTO comic_reading_list (comic_id, reading_list_id, ordering)
                 VALUES (?1, ?2, ?3)",
                rusqlite::params![comic_id, list_id, next],
            )?;
            lists_added += inserted as u32;
        }
    }
    if row.favorite {
        for comic_id in comic_ids_of_info(connection, info_id)? {
            connection.execute(
                "INSERT OR IGNORE INTO comic_default_list (comic_id, default_list_id, ordering, added_at)
                 VALUES (?1, ?2, 0, ?3)",
                rusqlite::params![
                    comic_id,
                    crate::favorites::FAVORITES_LIST_ID,
                    SystemClock.now_unix()
                ],
            )?;
        }
    }
    Ok((labels_added, lists_added))
}

/// 按名字取 id，没有就建一条（标签从调色板取色，列表追加到末尾）。
fn ensure_named_row(connection: &Connection, table: &str, name: &str) -> Result<i64, LibraryError> {
    // 表名来自本函数的字面量分支，不接受外部输入
    match table {
        "label" => {
            if let Some(id) = named_id(connection, "label", name)? {
                return Ok(id);
            }
            let next: i64 =
                connection.query_row("SELECT COUNT(*) FROM label", [], |row| row.get(0))?;
            let color =
                crate::taxonomy::LABEL_COLORS[next as usize % crate::taxonomy::LABEL_COLORS.len()];
            let ordering: i64 = connection.query_row(
                "SELECT COALESCE(MAX(ordering), -1) + 1 FROM label",
                [],
                |row| row.get(0),
            )?;
            connection.execute(
                "INSERT INTO label (name, color, ordering) VALUES (?1, ?2, ?3)",
                rusqlite::params![name, color, ordering],
            )?;
        }
        "reading_list" => {
            if let Some(id) = named_id(connection, "reading_list", name)? {
                return Ok(id);
            }
            let ordering: i64 = connection.query_row(
                "SELECT COALESCE(MAX(ordering), -1) + 1 FROM reading_list",
                [],
                |row| row.get(0),
            )?;
            connection.execute(
                "INSERT INTO reading_list (name, ordering) VALUES (?1, ?2)",
                rusqlite::params![name, ordering],
            )?;
        }
        other => {
            return Err(LibraryError::Invalid(format!("未知的归属表: {other}")));
        }
    }
    Ok(connection.last_insert_rowid())
}

fn named_id(connection: &Connection, table: &str, name: &str) -> Result<Option<i64>, LibraryError> {
    let sql = match table {
        "label" => "SELECT id FROM label WHERE name = ?1",
        "reading_list" => "SELECT id FROM reading_list WHERE name = ?1",
        other => {
            return Err(LibraryError::Invalid(format!("未知的归属表: {other}")));
        }
    };
    Ok(connection
        .query_row(sql, [name], |row| row.get(0))
        .optional()?)
}

fn comic_ids_of_info(connection: &Connection, info_id: i64) -> Result<Vec<i64>, LibraryError> {
    let mut statement = connection.prepare("SELECT id FROM comic WHERE comic_info_id = ?1")?;
    let rows = statement.query_map([info_id], |row| row.get::<_, i64>(0))?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn labels_of_info(connection: &Connection, info_id: i64) -> Result<Vec<String>, LibraryError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT l.name FROM comic c
         JOIN comic_label cl ON cl.comic_id = c.id
         JOIN label l ON l.id = cl.label_id
         WHERE c.comic_info_id = ?1 ORDER BY l.name",
    )?;
    let rows = statement.query_map([info_id], |row| row.get::<_, String>(0))?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn lists_of_info(connection: &Connection, info_id: i64) -> Result<Vec<String>, LibraryError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT r.name FROM comic c
         JOIN comic_reading_list cr ON cr.comic_id = c.id
         JOIN reading_list r ON r.id = cr.reading_list_id
         WHERE c.comic_info_id = ?1 ORDER BY r.name",
    )?;
    let rows = statement.query_map([info_id], |row| row.get::<_, String>(0))?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn info_is_favorite(connection: &Connection, info_id: i64) -> Result<bool, LibraryError> {
    let comic_ids = comic_ids_of_info(connection, info_id)?;
    let mut favorites: BTreeSet<i64> = BTreeSet::new();
    for comic_id in comic_ids {
        let is_favorite: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM comic_default_list WHERE comic_id = ?1 AND default_list_id = ?2)",
            rusqlite::params![comic_id, crate::favorites::FAVORITES_LIST_ID],
            |row| row.get(0),
        )?;
        if is_favorite {
            favorites.insert(comic_id);
        }
    }
    Ok(!favorites.is_empty())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::metadata_edit::MetadataPatch;

    fn write_book(dir: &Path, file_name: &str, tag: u8) {
        let file = std::fs::File::create(dir.join(file_name)).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        writer
            .write_all(
                format!("<ComicInfo><Series>Starfall</Series><Number>{tag}</Number></ComicInfo>")
                    .as_bytes(),
            )
            .expect("元数据");
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([tag, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
    }

    fn seeded(books: usize) -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for index in 0..books {
            write_book(dir.path(), &format!("book{index}.cbz"), index as u8 + 1);
        }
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

    fn info_id_of(store: &LibraryStore, comic_id: i64) -> i64 {
        store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT comic_info_id FROM comic WHERE id = ?1",
                [comic_id],
                |row| row.get(0),
            )
            .expect("查询")
    }

    #[test]
    fn export_then_wipe_then_import_restores_metadata_and_state() {
        let (dir, store) = seeded(1);
        let target = comic_id(&store, "book0.cbz");
        store
            .update_metadata(
                target,
                &MetadataPatch {
                    title: Some("星落 7".to_string()),
                    series: Some("星落".to_string()),
                    number: Some("7".to_string()),
                    writer: Some("Smith".to_string()),
                    year: Some(Some(2024)),
                    ..MetadataPatch::default()
                },
                None,
                1_700_000_000,
            )
            .expect("编辑");
        store.set_rating(target, 4.5).expect("评分");
        store.set_read(target, true).expect("已读");
        let label = store.create_label("待重读", None).expect("标签");
        let list = store.create_reading_list("2026 待读").expect("列表");
        store
            .set_comic_label(target, label.id, true)
            .expect("标签关系");
        store
            .set_comic_in_list(target, list.id, true)
            .expect("列表关系");
        store.set_comic_favorite(target, true).expect("收藏");

        let file = dir.path().join("info.ydb");
        let exported = store
            .export_ydb(&[target], &file, 1_700_000_100)
            .expect("导出");
        assert_eq!(exported.exported, 1);
        assert!(file.exists());

        // 「清库」：元数据与用户状态清空，关系删掉（文件记录保留，导入按哈希匹配）
        {
            let info_id = info_id_of(&store, target);
            let connection = store.connection().expect("连接");
            connection
                .execute(
                    "UPDATE comic_info SET title = '', series = '', number = '', writer = '',
                        year = NULL, rating = 0, read = 0, current_page = 1, edited = 0,
                        has_been_opened = 0, last_time_opened = NULL
                     WHERE id = ?1",
                    [info_id],
                )
                .expect("清空");
            connection
                .execute("DELETE FROM comic_label", [])
                .expect("清标签");
            connection
                .execute("DELETE FROM comic_reading_list", [])
                .expect("清列表");
            connection
                .execute("DELETE FROM comic_default_list", [])
                .expect("清收藏");
        }

        let preview = store.ydb_preview(&file).expect("预览");
        assert_eq!(
            (preview.total, preview.matched, preview.unmatched),
            (1, 1, 0)
        );
        assert_eq!(preview.entries[0].status, "matched");

        let summary = store.import_ydb(&file, false, 1_700_000_200).expect("导入");
        assert_eq!((summary.matched, summary.unmatched), (1, 0));

        let detail = store.metadata_detail(target).expect("详情");
        assert_eq!(detail.title, "星落 7");
        assert_eq!(detail.series, "星落");
        assert_eq!(detail.number, "7");
        assert_eq!(detail.writer, "Smith");
        assert_eq!(detail.year, Some(2024));
        let row = store
            .list_comics(10)
            .expect("列表")
            .into_iter()
            .find(|row| row.id == target)
            .expect("记录");
        assert_eq!(row.rating, 4.5);
        assert!(row.read);
        let taxonomy = store.taxonomy_of_comic(target).expect("归属");
        assert!(taxonomy.favorite);
        assert_eq!(
            taxonomy
                .label_ids
                .iter()
                .filter_map(|id| store
                    .list_labels()
                    .expect("标签")
                    .into_iter()
                    .find(|label| label.id == *id))
                .map(|label| label.name)
                .collect::<Vec<_>>(),
            vec!["待重读"]
        );
        assert_eq!(
            taxonomy
                .list_ids
                .iter()
                .filter_map(|id| store
                    .list_reading_lists()
                    .expect("列表")
                    .into_iter()
                    .find(|list| list.id == *id))
                .map(|list| list.name)
                .collect::<Vec<_>>(),
            vec!["2026 待读"]
        );
    }

    #[test]
    fn preview_counts_unmatched_rows_and_export_refuses_overwrite() {
        let (dir, store) = seeded(1);
        let target = comic_id(&store, "book0.cbz");
        let file = dir.path().join("info.ydb");
        store
            .export_ydb(&[target], &file, 1_700_000_000)
            .expect("导出");
        assert!(
            store.export_ydb(&[target], &file, 1_700_000_000).is_err(),
            "已存在的目标文件不覆盖"
        );

        {
            let connection = Connection::open(&file).expect("打开");
            connection
                .execute(
                    "INSERT INTO comic_info (hash, title, series, number) VALUES ('missing-hash', '不在库里', 'X', '1')",
                    [],
                )
                .expect("插入");
        }
        let preview = store.ydb_preview(&file).expect("预览");
        assert_eq!(
            (preview.total, preview.matched, preview.unmatched),
            (2, 1, 1)
        );
        let summary = store.import_ydb(&file, false, 1_700_000_100).expect("导入");
        assert_eq!((summary.matched, summary.unmatched), (1, 1));
    }

    #[test]
    fn import_keeps_existing_metadata_unless_overwrite_is_on() {
        let (dir, store) = seeded(1);
        let target = comic_id(&store, "book0.cbz");
        let file = dir.path().join("info.ydb");
        store
            .export_ydb(&[target], &file, 1_700_000_000)
            .expect("导出");
        {
            let connection = Connection::open(&file).expect("打开");
            connection
                .execute("UPDATE comic_info SET title = '包里的标题'", [])
                .expect("改包");
        }
        store
            .update_metadata(
                target,
                &MetadataPatch {
                    title: Some("库里的标题".to_string()),
                    ..MetadataPatch::default()
                },
                None,
                1_700_000_050,
            )
            .expect("编辑");

        store.import_ydb(&file, false, 1_700_000_100).expect("导入");
        assert_eq!(
            store.metadata_detail(target).expect("详情").title,
            "库里的标题",
            "默认不覆盖已有值"
        );
        store
            .import_ydb(&file, true, 1_700_000_200)
            .expect("覆盖导入");
        assert_eq!(
            store.metadata_detail(target).expect("详情").title,
            "包里的标题",
            "显式开启覆盖后按包内容写入"
        );
    }

    #[test]
    fn rejects_future_version_and_files_without_comic_info() {
        let (dir, store) = seeded(0);
        let future = dir.path().join("future.ydb");
        {
            let connection = Connection::open(&future).expect("建文件");
            connection
                .execute_batch(
                    "CREATE TABLE db_info (version INTEGER NOT NULL, app TEXT NOT NULL);
                     CREATE TABLE comic_info (hash TEXT PRIMARY KEY, title TEXT);
                     INSERT INTO db_info (version, app) VALUES (99, 'Comic Suite');",
                )
                .expect("建表");
        }
        let error = store.ydb_preview(&future).expect_err("应拒绝");
        assert!(error.to_string().contains("请更新应用"), "{error}");

        let empty = dir.path().join("empty.ydb");
        {
            let connection = Connection::open(&empty).expect("建文件");
            connection
                .execute_batch("CREATE TABLE db_info (version INTEGER NOT NULL, app TEXT NOT NULL)")
                .expect("建表");
        }
        let error = store.ydb_preview(&empty).expect_err("应拒绝");
        assert!(error.to_string().contains("没有 comic_info 表"), "{error}");
    }

    #[test]
    fn imports_yacreader_style_package_by_column_aliases() {
        let (dir, store) = seeded(1);
        let target = comic_id(&store, "book0.cbz");
        let hash = store.content_hash_of(target).expect("哈希");
        let file = dir.path().join("yacreader.ydb");
        {
            let connection = Connection::open(&file).expect("建文件");
            // YACReader：db_info 只有 TEXT 版本、列名 camelCase、还有我们不认识的列
            connection
                .execute_batch(
                    "CREATE TABLE db_info (version TEXT NOT NULL);
                     INSERT INTO db_info (version) VALUES ('9.13.0');
                     CREATE TABLE comic_info (
                        id INTEGER PRIMARY KEY, hash TEXT, title TEXT, series TEXT,
                        number TEXT, genere TEXT, synopsis TEXT, date INTEGER,
                        coverPage INTEGER, numPages INTEGER, rating REAL,
                        currentPage INTEGER, hasBeenOpened INTEGER, lastTimeOpened INTEGER,
                        lastTimeMetadataSet INTEGER, comicVineID INTEGER, unknownColumn TEXT);
                     INSERT INTO comic_info (hash, title, series, number, genere, synopsis, date,
                        coverPage, numPages, rating, currentPage, hasBeenOpened, lastTimeOpened,
                        lastTimeMetadataSet, comicVineID, unknownColumn)
                     VALUES (?1, 'YAC 标题', 'YAC 系列', '3', '科幻', '来自 YACReader',
                        2019, 2, 24, 3.5, 8, 1, 1_600_000_000, 1_600_000_100, 42, '忽略我');",
                )
                .expect("建表");
            connection
                .execute("UPDATE comic_info SET hash = ?1", [hash])
                .expect("补哈希");
        }

        let preview = store.ydb_preview(&file).expect("预览");
        assert_eq!((preview.matched, preview.unmatched), (1, 0));
        let summary = store.import_ydb(&file, true, 1_700_000_000).expect("导入");
        assert_eq!(summary.matched, 1);
        let detail = store.metadata_detail(target).expect("详情");
        assert_eq!(detail.title, "YAC 标题");
        assert_eq!(detail.genre, "科幻", "genere → genre");
        assert_eq!(detail.summary, "来自 YACReader", "synopsis → summary");
        assert_eq!(detail.year, Some(2019), "date → year");
        let row = store
            .list_comics(10)
            .expect("列表")
            .into_iter()
            .find(|row| row.id == target)
            .expect("记录");
        assert_eq!(row.rating, 3.5);
        assert_eq!(row.current_page, 8, "currentPage → current_page");
    }

    #[test]
    fn invalid_package_is_rejected_before_any_write() {
        let (dir, store) = seeded(1);
        let target = comic_id(&store, "book0.cbz");
        let hash = store.content_hash_of(target).expect("哈希");
        let file = dir.path().join("broken.ydb");
        {
            let connection = Connection::open(&file).expect("建文件");
            connection
                .execute_batch(
                    "CREATE TABLE comic_info (hash TEXT PRIMARY KEY, title TEXT);
                     INSERT INTO comic_info (hash, title) VALUES ('', '缺哈希');",
                )
                .expect("建表");
            connection
                .execute(
                    "UPDATE comic_info SET hash = ?1 WHERE title = '缺哈希'",
                    [hash],
                )
                .expect("补哈希");
            connection
                .execute(
                    "INSERT INTO comic_info (hash, title) VALUES ('', '空哈希行')",
                    [],
                )
                .expect("插入坏行");
        }
        let error = store
            .import_ydb(&file, true, 1_700_000_000)
            .expect_err("应拒绝");
        assert!(error.to_string().contains("hash"), "{error}");
        assert_eq!(
            store.metadata_detail(target).expect("详情").title,
            "",
            "整包校验失败时不写入任何一行"
        );
    }
}
