//! 重复漫画检测、忽略列表与同哈希记录合并（见 `docs/05` LIB-29，收口 LIB-21 的哈希冲突）。
//!
//! 数据来源：`comic` + `comic_info`（按内容哈希分组）与 `library_settings.duplicateIgnores`。
//! 唯一写入方：本模块（忽略列表、`comic_info` 的归并、`comic.comic_info_id` 重指向）。
//! 消费方：`library_duplicates*` IPC、「查找重复项」对话框，以及 `metadata_writeback` 的哈希冲突分支。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 忽略列表在 `library_settings` 里的键（JSON 数组，存哈希）。
pub const DUPLICATE_IGNORES_KEY: &str = "duplicateIgnores";
/// 一个分组至少要有这么多份副本才叫重复。
pub const MIN_GROUP_COPIES: u32 = 2;
pub const MAX_GROUP_COPIES: u32 = 100;

/// 组内一份副本。
#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateCopy {
    pub comic_id: i64,
    pub file_name: String,
    /// 相对库根的路径。
    pub path: String,
    pub size_bytes: i64,
    pub num_pages: Option<u32>,
    pub mtime: i64,
    pub read: bool,
    pub current_page: u32,
    pub last_time_opened: Option<i64>,
    pub missing: bool,
    /// 默认保留项（最近打开优先，其次路径最短）。
    pub suggested_keeper: bool,
}

/// 一组重复副本。
#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateGroup {
    pub hash: String,
    pub comic_info_id: i64,
    pub title: String,
    pub series: String,
    pub number: String,
    pub copies: Vec<DuplicateCopy>,
    /// 除保留项外可释放的字节数。
    pub wasted_bytes: i64,
    /// 同组副本之间的差异摘要（页数 / 体积 / 修改时间），供用户判断「不同版本」。
    pub differences: Vec<String>,
    pub ignored: bool,
}

/// 检测报告。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DuplicatesReport {
    pub groups: Vec<DuplicateGroup>,
    pub total_wasted_bytes: i64,
    /// 被忽略而未包含在 `groups` 里的分组数。
    pub ignored_group_count: u32,
}

/// 删除副本的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DuplicateDeleteSummary {
    pub deleted: u32,
    pub failures: Vec<String>,
}

impl LibraryStore {
    /// 按内容哈希分组（至少 `min_copies` 份）；默认略过忽略列表里的哈希。
    pub fn duplicate_groups(
        &self,
        min_copies: u32,
        include_ignored: bool,
    ) -> Result<DuplicatesReport, LibraryError> {
        if !(MIN_GROUP_COPIES..=MAX_GROUP_COPIES).contains(&min_copies) {
            return Err(LibraryError::Invalid(format!(
                "每组副本数下限必须在 {MIN_GROUP_COPIES}–{MAX_GROUP_COPIES} 之间（收到 {min_copies}）"
            )));
        }
        let ignored = self.duplicate_ignore_list()?;
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT info.hash, info.id, info.title, info.series, info.number, COUNT(*) AS copies
             FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
             GROUP BY info.hash
             HAVING copies >= ?1
             ORDER BY copies DESC, info.series, natural_key(info.number), info.hash",
        )?;
        let groups = statement
            .query_map([min_copies], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);

        let mut report = DuplicatesReport::default();
        for (hash, comic_info_id, title, series, number) in groups {
            let is_ignored = ignored.contains(&hash);
            if is_ignored && !include_ignored {
                report.ignored_group_count += 1;
                continue;
            }
            let copies = load_copies(&connection, comic_info_id)?;
            let keeper_id = suggested_keeper(&copies).map(|copy| copy.comic_id);
            let copies: Vec<DuplicateCopy> = copies
                .into_iter()
                .map(|mut copy| {
                    copy.suggested_keeper = Some(copy.comic_id) == keeper_id;
                    copy
                })
                .collect();
            let wasted_bytes = copies
                .iter()
                .filter(|copy| !copy.suggested_keeper)
                .map(|copy| copy.size_bytes)
                .sum();
            report.total_wasted_bytes += wasted_bytes;
            report.groups.push(DuplicateGroup {
                hash,
                comic_info_id,
                title,
                series,
                number,
                differences: differences_of(&copies),
                copies,
                wasted_bytes,
                ignored: is_ignored,
            });
        }
        Ok(report)
    }

    /// 忽略 / 取消忽略一组（按哈希写进 `library_settings.duplicateIgnores`）。
    pub fn set_duplicate_ignored(&self, hash: &str, ignored: bool) -> Result<(), LibraryError> {
        if hash.trim().is_empty() {
            return Err(LibraryError::Invalid("哈希不能为空".to_string()));
        }
        let mut hashes = self.duplicate_ignore_list()?;
        if ignored {
            hashes.insert(hash.to_string());
        } else {
            hashes.remove(hash);
        }
        let list: Vec<&String> = hashes.iter().collect();
        let json = serde_json::to_string(&list)
            .map_err(|error| LibraryError::Database(format!("忽略列表序列化失败: {error}")))?;
        self.set_setting(DUPLICATE_IGNORES_KEY, &json)
    }

    /// 忽略列表（内容不是字符串数组时按空表处理，并记日志）。
    pub fn duplicate_ignore_list(&self) -> Result<BTreeSet<String>, LibraryError> {
        let raw = self.setting(DUPLICATE_IGNORES_KEY)?;
        let Some(raw) = raw else {
            return Ok(BTreeSet::new());
        };
        match serde_json::from_str::<BTreeSet<String>>(&raw) {
            Ok(list) => Ok(list),
            Err(error) => {
                tracing::warn!(error = %error, "忽略列表内容不是字符串数组，按空表处理");
                Ok(BTreeSet::new())
            }
        }
    }

    /// 导出 CSV 报告到目录（返回写入的文件路径）。
    pub fn export_duplicates_csv(
        &self,
        dir: &Path,
        include_ignored: bool,
    ) -> Result<PathBuf, LibraryError> {
        let report = self.duplicate_groups(MIN_GROUP_COPIES, include_ignored)?;
        std::fs::create_dir_all(dir)?;
        let mut csv = String::from(
            "hash,series,number,file_name,path,size_bytes,pages,mtime,read,current_page,last_opened,kept,ignored\n",
        );
        for group in &report.groups {
            for copy in &group.copies {
                csv.push_str(&format!(
                    "{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                    escape_csv(&group.hash),
                    escape_csv(&group.series),
                    escape_csv(&group.number),
                    escape_csv(&copy.file_name),
                    escape_csv(&copy.path),
                    copy.size_bytes,
                    copy.num_pages
                        .map_or(String::new(), |pages| pages.to_string()),
                    copy.mtime,
                    if copy.read { 1 } else { 0 },
                    copy.current_page,
                    copy.last_time_opened
                        .map_or(String::new(), |value| value.to_string()),
                    if copy.suggested_keeper { 1 } else { 0 },
                    if group.ignored { 1 } else { 0 },
                ));
            }
        }
        let path = dir.join("duplicates.csv");
        std::fs::write(&path, csv)?;
        tracing::info!(path = %path.display(), groups = report.groups.len(), "重复项报告已导出");
        Ok(path)
    }

    /// 删除一组里的其它副本：保留项必须与待删项同哈希，且至少留下一份。
    pub fn delete_duplicate_copies(
        &self,
        keep_comic_id: i64,
        delete_comic_ids: &[i64],
    ) -> Result<DuplicateDeleteSummary, LibraryError> {
        if delete_comic_ids.is_empty() {
            return Err(LibraryError::Invalid("没有要删除的副本".to_string()));
        }
        if delete_comic_ids.contains(&keep_comic_id) {
            return Err(LibraryError::Invalid(
                "保留项不能在删除列表里（至少保留一份副本）".to_string(),
            ));
        }
        let keep_hash = self.content_hash_of(keep_comic_id)?;
        for comic_id in delete_comic_ids {
            let hash = self.content_hash_of(*comic_id)?;
            if hash != keep_hash {
                return Err(LibraryError::Invalid(format!(
                    "漫画 {comic_id} 与保留项不是同一份内容，已取消删除"
                )));
            }
        }
        let mut summary = DuplicateDeleteSummary::default();
        for comic_id in delete_comic_ids {
            match self.delete_comic(*comic_id) {
                Ok(()) => summary.deleted += 1,
                Err(error) => {
                    summary.failures.push(format!("漫画 {comic_id}: {error}"));
                    tracing::warn!(comic_id, error = %error, "删除重复副本失败");
                }
            }
        }
        Ok(summary)
    }

    /// 内容哈希（不存在的漫画报 NotFound）。
    pub fn content_hash_of(&self, comic_id: i64) -> Result<String, LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT info.hash FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
                 WHERE c.id = ?1",
                [comic_id],
                |row| row.get(0),
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))
    }

    /// 写回后的哈希登记：新哈希已被占用时并入已有记录（用户状态取并集），返回存活记录 id。
    ///
    /// 这是 LIB-21 里「哈希冲突」的收口：合并后两份文件共享一条 `comic_info`，
    /// 此后由重复检测（LIB-29）把它们显示成同一组副本。
    pub fn merge_comic_info_into_hash(
        &self,
        comic_info_id: i64,
        new_hash: &str,
        now: i64,
    ) -> Result<Option<i64>, LibraryError> {
        let survivor_id: Option<i64> = {
            let connection = self.connection()?;
            connection
                .query_row(
                    "SELECT id FROM comic_info WHERE hash = ?1 AND id != ?2",
                    rusqlite::params![new_hash, comic_info_id],
                    |row| row.get(0),
                )
                .optional()?
        };
        let Some(survivor_id) = survivor_id else {
            let connection = self.connection()?;
            let affected = connection.execute(
                "UPDATE comic_info SET hash = ?1 WHERE id = ?2",
                rusqlite::params![new_hash, comic_info_id],
            )?;
            if affected == 0 {
                return Err(LibraryError::NotFound(format!(
                    "元数据记录 {comic_info_id}"
                )));
            }
            return Ok(None);
        };
        self.merge_comic_info(survivor_id, comic_info_id, new_hash, now)?;
        Ok(Some(survivor_id))
    }

    /// 把 `merged_id` 并入 `survivor_id`：用户状态取并集、空元数据补齐、副本重指向后删掉被并记录。
    pub fn merge_comic_info(
        &self,
        survivor_id: i64,
        merged_id: i64,
        hash: &str,
        now: i64,
    ) -> Result<(), LibraryError> {
        if survivor_id == merged_id {
            return Err(LibraryError::Invalid("不能把记录并入自己".to_string()));
        }
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let survivor = load_info_state(&transaction, survivor_id)?;
        let merged = load_info_state(&transaction, merged_id)?;
        let state = survivor.merged_with(&merged);
        transaction.execute(
            "UPDATE comic_info SET read = ?1, rating = ?2, current_page = ?3,
                has_been_opened = ?4, last_time_opened = ?5, added = ?6, edited = ?7,
                last_time_metadata_set = ?8, num_pages = ?9, cover_file = ?10, title = ?11,
                series = ?12, number = ?13, volume = ?14, writer = ?15, publisher = ?16,
                genre = ?17, summary = ?18, notes = ?19, year = ?20
             WHERE id = ?21",
            rusqlite::params![
                state.read,
                state.rating,
                state.current_page,
                state.has_been_opened,
                state.last_time_opened,
                state.added,
                state.edited,
                state.last_time_metadata_set,
                state.num_pages,
                state.cover_file,
                state.title,
                state.series,
                state.number,
                state.volume,
                state.writer,
                state.publisher,
                state.genre,
                state.summary,
                state.notes,
                state.year,
                survivor_id,
            ],
        )?;
        transaction.execute(
            "UPDATE comic SET comic_info_id = ?1 WHERE comic_info_id = ?2",
            rusqlite::params![survivor_id, merged_id],
        )?;
        transaction.execute("DELETE FROM comic_info WHERE id = ?1", [merged_id])?;
        transaction.execute(
            "INSERT INTO organize_journal (at, action, comic_id, detail)
             VALUES (?1, 'merge_comic_info', NULL, ?2)",
            rusqlite::params![now, format!("{merged_id} → {survivor_id}（hash {hash}）")],
        )?;
        transaction.commit()?;
        tracing::info!(survivor_id, merged_id, hash, "同哈希记录已合并");
        Ok(())
    }
}

/// `comic_info` 里参与合并的列（用户状态 + 元数据 + 封面）。
struct InfoState {
    read: i64,
    rating: f64,
    current_page: i64,
    has_been_opened: i64,
    last_time_opened: Option<i64>,
    added: i64,
    edited: i64,
    last_time_metadata_set: Option<i64>,
    num_pages: Option<i64>,
    cover_file: Option<String>,
    title: String,
    series: String,
    number: String,
    volume: String,
    writer: String,
    publisher: String,
    genre: String,
    summary: String,
    notes: String,
    year: Option<i64>,
}

impl InfoState {
    /// 合并规则：用户状态取「更完整/更晚」的一方，元数据以存活记录优先、空值补齐。
    fn merged_with(&self, merged: &InfoState) -> InfoState {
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

fn load_info_state(connection: &Connection, comic_info_id: i64) -> Result<InfoState, LibraryError> {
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

fn load_copies(
    connection: &Connection,
    comic_info_id: i64,
) -> Result<Vec<DuplicateCopy>, LibraryError> {
    let mut statement = connection.prepare(
        "SELECT c.id, c.file_name, c.path, c.size_bytes, c.mtime, c.missing,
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
            missing: row.get::<_, i64>(5)? != 0,
            num_pages: row.get::<_, Option<i64>>(6)?.map(|pages| pages as u32),
            read: row.get::<_, i64>(7)? != 0,
            current_page: row.get::<_, i64>(8)? as u32,
            last_time_opened: row.get(9)?,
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
fn suggested_keeper(copies: &[DuplicateCopy]) -> Option<&DuplicateCopy> {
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
fn differences_of(copies: &[DuplicateCopy]) -> Vec<String> {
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

/// 人类可读体积（报告里的差异摘要用；精确值仍走 CSV 的字节数）。
fn format_bytes(bytes: i64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    let value = bytes as f64;
    if value >= MIB {
        format!("{:.1} MB", value / MIB)
    } else if value >= KIB {
        format!("{:.0} KB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// CSV 字段转义（逗号 / 引号 / 换行用双引号包裹）。
fn escape_csv(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// 写一个 zip；`tag` 相同 → 内容完全相同（哈希相同），不同 → 独立记录。
    fn write_book(dir: &Path, file_name: &str, tag: u8) {
        let file = std::fs::File::create(dir.join(file_name)).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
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
        write_book(dir.path(), "a.cbz", 1);
        write_book(dir.path(), "b.cbz", 1);
        write_book(dir.path(), "c.cbz", 1);
        write_book(dir.path(), "other.cbz", 2);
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
    fn groups_identical_files_and_suggests_keeper() {
        let (_dir, store) = seeded();
        let report = store.duplicate_groups(2, false).expect("检测");
        assert_eq!(report.groups.len(), 1, "只有 3 份同内容的一组");
        let group = &report.groups[0];
        assert_eq!(group.copies.len(), 3);
        assert!(
            group
                .copies
                .iter()
                .filter(|copy| copy.suggested_keeper)
                .count()
                == 1
        );
        let keeper = group
            .copies
            .iter()
            .find(|copy| copy.suggested_keeper)
            .expect("保留项");
        assert_eq!(keeper.file_name, "a.cbz", "都没打开过时保留路径最短的");
        assert_eq!(
            report.total_wasted_bytes,
            group
                .copies
                .iter()
                .filter(|copy| !copy.suggested_keeper)
                .map(|copy| copy.size_bytes)
                .sum::<i64>()
        );
        assert!(group.differences.is_empty(), "同内容副本默认没有差异摘要");
        // 副本共享同一条 comic_info（阅读进度/最近打开也共享），保留项因此回落到路径规则
        assert_eq!(keeper.path, "a.cbz");
    }

    #[test]
    fn reports_differences_between_stale_copies() {
        let (_dir, store) = seeded();
        let c_id = comic_id(&store, "c.cbz");
        store
            .connection()
            .expect("连接")
            .execute(
                "UPDATE comic SET size_bytes = size_bytes + 4096, mtime = mtime + 86400 * 3
                 WHERE id = ?1",
                [c_id],
            )
            .expect("制造差异");
        let report = store.duplicate_groups(2, false).expect("检测");
        let differences = &report.groups[0].differences;
        assert!(
            differences.iter().any(|text| text.contains("体积不同")),
            "{differences:?}"
        );
        assert!(
            differences.iter().any(|text| text.contains("修改时间")),
            "{differences:?}"
        );
    }

    #[test]
    fn ignore_list_hides_group_until_explicitly_included() {
        let (_dir, store) = seeded();
        let hash = store.duplicate_groups(2, false).expect("检测").groups[0]
            .hash
            .clone();
        store.set_duplicate_ignored(&hash, true).expect("忽略");
        let report = store.duplicate_groups(2, false).expect("检测");
        assert!(report.groups.is_empty());
        assert_eq!(report.ignored_group_count, 1);
        let report = store.duplicate_groups(2, true).expect("含忽略");
        assert!(report.groups[0].ignored);
        store.set_duplicate_ignored(&hash, false).expect("取消");
        assert_eq!(
            store.duplicate_groups(2, false).expect("检测").groups.len(),
            1
        );
    }

    #[test]
    fn exports_csv_report() {
        let (dir, store) = seeded();
        let target = dir.path().join("reports");
        let path = store.export_duplicates_csv(&target, false).expect("导出");
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("duplicates.csv")
        );
        let csv = std::fs::read_to_string(&path).expect("读取");
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 4, "表头 + 3 份副本");
        assert!(lines[0].starts_with("hash,series,number,file_name"));
        assert!(csv.contains("a.cbz") && csv.contains("b.cbz") && csv.contains("c.cbz"));
    }

    #[test]
    fn delete_requires_same_hash_and_keeps_one_copy() {
        let (dir, store) = seeded();
        let a_id = comic_id(&store, "a.cbz");
        let b_id = comic_id(&store, "b.cbz");
        let c_id = comic_id(&store, "c.cbz");
        let other_id = comic_id(&store, "other.cbz");

        // 保留项不能在删除列表里（否则会删光）
        assert!(store.delete_duplicate_copies(a_id, &[a_id, b_id]).is_err());
        // 不同哈希不能一起删
        assert!(store.delete_duplicate_copies(a_id, &[other_id]).is_err());
        assert!(dir.path().join("other.cbz").exists(), "校验失败时不动磁盘");

        let summary = store
            .delete_duplicate_copies(a_id, &[b_id, c_id])
            .expect("删除副本");
        assert_eq!(summary.deleted, 2);
        assert!(summary.failures.is_empty());
        assert!(!dir.path().join("b.cbz").exists());
        assert!(!dir.path().join("c.cbz").exists());
        assert!(dir.path().join("a.cbz").exists(), "保留项必须还在");
        let remaining = store.duplicate_groups(2, false).expect("检测");
        assert!(remaining.groups.is_empty(), "只剩一份就不算重复组");
    }

    #[test]
    fn removing_last_copy_cleans_up_orphan_record() {
        let (_dir, store) = seeded();
        let other_id = comic_id(&store, "other.cbz");
        let info_id: i64 = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT comic_info_id FROM comic WHERE id = ?1",
                [other_id],
                |row| row.get(0),
            )
            .expect("查询");
        store.remove_comic(other_id).expect("移除");
        let left: i64 = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT COUNT(*) FROM comic_info WHERE id = ?1",
                [info_id],
                |row| row.get(0),
            )
            .expect("查询");
        assert_eq!(left, 0, "无人引用的元数据记录应被清理");
    }

    #[test]
    fn merges_same_hash_records_and_keeps_user_state() {
        let (_dir, store) = seeded();
        let a_id = comic_id(&store, "a.cbz");
        let other_id = comic_id(&store, "other.cbz");
        let (_, survivor_info_id, survivor_hash) = store.comic_location(a_id).expect("位置");
        let (_, merged_info_id, merged_hash) = store.comic_location(other_id).expect("位置");
        assert_ne!(survivor_info_id, merged_info_id);

        // 被合并记录带进度与评分；存活记录只有 0 值 → 合并后取并集
        // （样本是单页文件，set_progress 会被页数钳制，这里直接写库模拟已读到第 5 页）
        store
            .connection()
            .expect("连接")
            .execute(
                "UPDATE comic_info SET current_page = 5 WHERE id = ?1",
                [merged_info_id],
            )
            .expect("进度");
        store.set_rating(other_id, 4.0).expect("评分");
        store.set_progress(a_id, 2, false).expect("存活记录进度");

        let merged = store
            .merge_comic_info_into_hash(merged_info_id, &survivor_hash, 1_700_000_000)
            .expect("合并");
        assert_eq!(merged, Some(survivor_info_id));
        let (_, info_id, hash) = store.comic_location(other_id).expect("位置");
        assert_eq!(info_id, survivor_info_id, "副本重指向存活记录");
        assert_eq!(hash, survivor_hash);
        let (total, page, rating): (i64, i64, f64) = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT (SELECT COUNT(*) FROM comic_info WHERE hash = ?1), current_page, rating
                 FROM comic_info WHERE id = ?2",
                rusqlite::params![survivor_hash, survivor_info_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("查询");
        assert_eq!(total, 1, "两条记录已并成一条（原 hash 记录已删除）");
        assert_eq!(page, 5, "进度取较大值");
        assert_eq!(rating, 4.0, "评分取较高值");
        assert_ne!(merged_hash, survivor_hash);

        // 合并后的两份文件在重复检测里成为一组
        let report = store.duplicate_groups(2, false).expect("检测");
        let group = report
            .groups
            .iter()
            .find(|group| group.hash == survivor_hash)
            .expect("合并后的组");
        assert_eq!(group.copies.len(), 4, "原先三份同内容 + 刚并入的一份");

        // 哈希未被占用时只登记哈希
        let (_, free_info_id, _) = store.comic_location(other_id).expect("位置");
        let outcome = store
            .merge_comic_info_into_hash(free_info_id, "brand-new-hash", 1_700_000_100)
            .expect("登记");
        assert_eq!(outcome, None);
        let (_, _, hash) = store.comic_location(other_id).expect("位置");
        assert_eq!(hash, "brand-new-hash");
    }
}
