//! 重复项的检测侧（`crates/library/src/duplicates.rs` 的子模块）：把同一 `hash` 的副本
//! 归组、挑出建议保留的那份、列出彼此差异。
//!
//! 数据来源：`comic` / `comic_info` / `comic_label` 等表的行；消费方：父模块的
//! `duplicate_groups` 与「删除副本 / 合并元数据」两条链路。这里只读库、不改库。

use rusqlite::Connection;

use super::*;

pub(super) struct InfoState {
    pub(super) read: i64,
    pub(super) rating: f64,
    pub(super) current_page: i64,
    pub(super) has_been_opened: i64,
    pub(super) last_time_opened: Option<i64>,
    pub(super) added: i64,
    pub(super) edited: i64,
    pub(super) last_time_metadata_set: Option<i64>,
    pub(super) num_pages: Option<i64>,
    pub(super) cover_file: Option<String>,
    pub(super) title: String,
    pub(super) series: String,
    pub(super) number: String,
    pub(super) volume: String,
    pub(super) writer: String,
    pub(super) publisher: String,
    pub(super) genre: String,
    pub(super) summary: String,
    pub(super) notes: String,
    pub(super) year: Option<i64>,
}

impl InfoState {
    /// 合并规则：用户状态取「更完整/更晚」的一方，元数据以存活记录优先、空值补齐。
    pub(super) fn merged_with(&self, merged: &InfoState) -> InfoState {
        let text = |survivor: &str, merged: &str| {
            if survivor.trim().is_empty() {
                merged.to_string()
            } else {
                survivor.to_string()
            }
        };
        InfoState {
            read: self.read.max(merged.read),
            rating: self.rating.max(merged.rating),
            current_page: self.current_page.max(merged.current_page),
            has_been_opened: self.has_been_opened.max(merged.has_been_opened),
            last_time_opened: self.last_time_opened.max(merged.last_time_opened),
            added: self.added.min(merged.added),
            edited: self.edited.max(merged.edited),
            last_time_metadata_set: self
                .last_time_metadata_set
                .max(merged.last_time_metadata_set),
            num_pages: self.num_pages.or(merged.num_pages),
            cover_file: self
                .cover_file
                .clone()
                .or_else(|| merged.cover_file.clone()),
            title: text(&self.title, &merged.title),
            series: text(&self.series, &merged.series),
            number: text(&self.number, &merged.number),
            volume: text(&self.volume, &merged.volume),
            writer: text(&self.writer, &merged.writer),
            publisher: text(&self.publisher, &merged.publisher),
            genre: text(&self.genre, &merged.genre),
            summary: text(&self.summary, &merged.summary),
            notes: text(&self.notes, &merged.notes),
            year: self.year.or(merged.year),
        }
    }
}

pub(super) fn load_info_state(
    connection: &Connection,
    comic_info_id: i64,
) -> Result<InfoState, LibraryError> {
    connection
        .query_row(
            "SELECT read, rating, current_page, has_been_opened, last_time_opened, added,
                    edited, last_time_metadata_set, num_pages, cover_file, title, series,
                    number, volume, writer, publisher, genre, summary, notes, year
             FROM comic_info WHERE id = ?1",
            [comic_info_id],
            |row| {
                Ok(InfoState {
                    read: row.get(0)?,
                    rating: row.get(1)?,
                    current_page: row.get(2)?,
                    has_been_opened: row.get(3)?,
                    last_time_opened: row.get(4)?,
                    added: row.get(5)?,
                    edited: row.get(6)?,
                    last_time_metadata_set: row.get(7)?,
                    num_pages: row.get(8)?,
                    cover_file: row.get(9)?,
                    title: row.get(10)?,
                    series: row.get(11)?,
                    number: row.get(12)?,
                    volume: row.get(13)?,
                    writer: row.get(14)?,
                    publisher: row.get(15)?,
                    genre: row.get(16)?,
                    summary: row.get(17)?,
                    notes: row.get(18)?,
                    year: row.get(19)?,
                })
            },
        )
        .map_err(|_| LibraryError::NotFound(format!("元数据记录 {comic_info_id}")))
}

pub(super) fn load_copies(
    connection: &Connection,
    comic_info_id: i64,
) -> Result<Vec<DuplicateCopy>, LibraryError> {
    let mut statement = connection.prepare(
        "SELECT c.id, c.file_name, c.path, c.size_bytes, c.mtime, c.added, c.missing,
                info.num_pages, info.read, info.current_page, info.last_time_opened
         FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
         WHERE c.comic_info_id = ?1
         ORDER BY c.path",
    )?;
    let rows = statement.query_map([comic_info_id], |row| {
        Ok(DuplicateCopy {
            comic_id: row.get(0)?,
            file_name: row.get(1)?,
            path: row.get(2)?,
            size_bytes: row.get(3)?,
            mtime: row.get(4)?,
            added_at: row.get(5)?,
            missing: row.get::<_, i64>(6)? != 0,
            num_pages: row.get::<_, Option<i64>>(7)?.map(|pages| pages as u32),
            read: row.get::<_, i64>(8)? != 0,
            current_page: row.get::<_, i64>(9)? as u32,
            last_time_opened: row.get(10)?,
            suggested_keeper: false,
        })
    })?;
    let mut copies = Vec::new();
    for row in rows {
        copies.push(row?);
    }
    Ok(copies)
}

/// 默认保留项：最近打开优先，其次路径最短（越靠库根越省事），最后 id 小的优先。
pub(super) fn suggested_keeper(copies: &[DuplicateCopy]) -> Option<&DuplicateCopy> {
    copies.iter().min_by_key(|copy| {
        (
            std::cmp::Reverse(copy.last_time_opened.unwrap_or(0)),
            copy.path.chars().count(),
            copy.path.clone(),
            copy.comic_id,
        )
    })
}

/// 组内差异摘要（页数 / 体积 / 修改时间）；全部一致时为空。
pub(super) fn differences_of(copies: &[DuplicateCopy]) -> Vec<String> {
    let mut differences = Vec::new();
    let pages: BTreeSet<Option<u32>> = copies.iter().map(|copy| copy.num_pages).collect();
    if pages.len() > 1 {
        let list: Vec<String> = pages
            .iter()
            .map(|pages| pages.map_or("未知".to_string(), |value| value.to_string()))
            .collect();
        differences.push(format!("页数不同：{}", list.join(" / ")));
    }
    let sizes: BTreeSet<i64> = copies.iter().map(|copy| copy.size_bytes).collect();
    if sizes.len() > 1 {
        let list: Vec<String> = sizes.iter().map(|size| format_bytes(*size)).collect();
        differences.push(format!("体积不同：{}", list.join(" / ")));
    }
    let mtimes: BTreeSet<i64> = copies.iter().map(|copy| copy.mtime).collect();
    if mtimes.len() > 1 {
        let newest = mtimes.iter().next_back().copied().unwrap_or_default();
        let oldest = mtimes.iter().next().copied().unwrap_or_default();
        differences.push(format!("修改时间相差 {} 天", (newest - oldest) / 86_400));
    }
    differences
}
