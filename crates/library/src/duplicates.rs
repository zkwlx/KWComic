//! 重复漫画检测、忽略列表与同哈希记录合并（见 `docs/05` LIB-29，收口 LIB-21 的哈希冲突）。
//!
//! 数据来源：`comic` + `comic_info`（按内容哈希分组）与 `library_settings.duplicateIgnores`。
//! 唯一写入方：本模块（忽略列表、`comic_info` 的归并、`comic.comic_info_id` 重指向）。
//! 消费方：书库应用的「查找重复项」对话框，以及 `metadata_writeback` 的哈希冲突分支。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rusqlite::OptionalExtension;

use crate::error::LibraryError;
use crate::store::LibraryStore;

mod detect;

use detect::*;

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
    /// 文件修改时间（UTC 秒，0 = 未知）。
    pub mtime: i64,
    /// 这个**文件**入库的时间（UTC 秒）：同一组副本里"谁先入库"就是它——
    /// 判断「哪份是后来的副本」比文件修改时间更贴近用户直觉（2026-10-03 重复文件管理）。
    pub added_at: i64,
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
            "hash,series,number,file_name,path,size_bytes,pages,mtime,added,read,current_page,last_opened,kept,ignored\n",
        );
        for group in &report.groups {
            for copy in &group.copies {
                csv.push_str(&format!(
                    "{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                    escape_csv(&group.hash),
                    escape_csv(&group.series),
                    escape_csv(&group.number),
                    escape_csv(&copy.file_name),
                    escape_csv(&copy.path),
                    copy.size_bytes,
                    copy.num_pages
                        .map_or(String::new(), |pages| pages.to_string()),
                    copy.mtime,
                    copy.added_at,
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
mod tests;
