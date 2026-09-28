//! 按当前顺序分配期号（见 `docs/05` LIB-28）：预览 → 应用 → 撤销。
//!
//! 数据来源：调用方传入的当前视图顺序（`comic_ids`）与分配参数（起始编号 / 步长 / 只处理未编号项）。
//! 唯一写入方：本模块（`comic_info.number` + `edited` / `last_time_metadata_set`，
//! 并在 `organize_run` / `organize_journal` 记批次与旧值快照）。
//! 消费方：`library_assign_numbers_*` IPC 与「按当前顺序分配期号」对话框。

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension};

use crate::error::LibraryError;
use crate::organize::UndoSummary;
use crate::store::LibraryStore;

/// 起始编号允许范围（避免负号/超大数写进期号，见 LIB-28 边界）。
pub const MIN_START: i64 = 0;
pub const MAX_START: i64 = 999_999;
/// 步长上限；0 与负数会让多部漫画得到同期号，直接拒绝。
pub const MAX_STEP: i64 = 1_000;

/// 分配参数（对话框三项：起始编号、步长、是否只处理未编号项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignNumbersOptions {
    pub start: i64,
    pub step: i64,
    pub only_empty: bool,
}

impl AssignNumbersOptions {
    pub fn validate(&self) -> Result<(), LibraryError> {
        if !(MIN_START..=MAX_START).contains(&self.start) {
            return Err(LibraryError::Invalid(format!(
                "起始编号必须在 {MIN_START}–{MAX_START} 之间（收到 {}）",
                self.start
            )));
        }
        if !(1..=MAX_STEP).contains(&self.step) {
            return Err(LibraryError::Invalid(format!(
                "步长必须在 1–{MAX_STEP} 之间（收到 {}）",
                self.step
            )));
        }
        Ok(())
    }

    /// 记进 `organize_run.template` 的口径说明（供「撤销上一次编号」列出参数）。
    pub fn describe(&self) -> String {
        let scope = if self.only_empty {
            "只处理未编号项"
        } else {
            "处理全部"
        };
        format!("起始 {} / 步长 {} / {scope}", self.start, self.step)
    }
}

/// 预览行的状态（docs/05 LIB-28：分配前列出冲突项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignNumberStatus {
    /// 将写入新期号。
    WillChange,
    /// 新期号与旧值相同。
    Unchanged,
    /// 已有期号，且勾选了「只处理未编号项」。
    Skipped,
    /// 新期号与同系列其它漫画（不在本批内）重复。
    Conflict,
    /// 漫画已不在库中（或与本次列表中的另一条记录共用元数据）。
    Missing,
}

impl AssignNumberStatus {
    pub fn key(self) -> &'static str {
        match self {
            AssignNumberStatus::WillChange => "will_change",
            AssignNumberStatus::Unchanged => "unchanged",
            AssignNumberStatus::Skipped => "skipped",
            AssignNumberStatus::Conflict => "conflict",
            AssignNumberStatus::Missing => "missing",
        }
    }

    /// IPC 字符串 → 状态（前端回传预览行时使用）。
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "will_change" => Some(AssignNumberStatus::WillChange),
            "unchanged" => Some(AssignNumberStatus::Unchanged),
            "skipped" => Some(AssignNumberStatus::Skipped),
            "conflict" => Some(AssignNumberStatus::Conflict),
            "missing" => Some(AssignNumberStatus::Missing),
            _ => None,
        }
    }
}

/// 预览行（按传入顺序逐行对应，`newNumber` 已含冲突判定结果）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignNumberRow {
    pub comic_id: i64,
    /// `comic_info.id`：同哈希副本共用，冲突检测与旧值快照都按它比较。
    pub comic_info_id: i64,
    pub file_name: String,
    pub series: String,
    pub old_number: String,
    pub new_number: String,
    pub status: AssignNumberStatus,
    pub detail: String,
}

/// 一个冲突项：新期号已被同系列、且不在本批内的漫画占用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignNumberConflict {
    pub comic_id: i64,
    pub series: String,
    pub number: String,
    pub occupied_by: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssignNumbersPreview {
    pub rows: Vec<AssignNumberRow>,
    pub conflicts: Vec<AssignNumberConflict>,
}

/// 应用结果（N 已编号 / M 跳过 / K 失败 + 失败明细 + 批次 id）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssignNumbersSummary {
    pub run_id: Option<i64>,
    pub assigned: u32,
    pub skipped: u32,
    pub failed: u32,
    pub failures: Vec<String>,
}

/// 最近一次可撤销的编号批次（「撤销上一次批量编号」入口）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssignNumbersLastRun {
    pub run_id: i64,
    pub assigned: u32,
    pub started_at: i64,
}

/// 库内一行的原始数据（预览与冲突检测的输入）。
struct ComicNumberRecord {
    comic_info_id: i64,
    file_name: String,
    series: String,
    number: String,
}

fn load_record(
    connection: &Connection,
    comic_id: i64,
) -> Result<Option<ComicNumberRecord>, LibraryError> {
    let record = connection
        .query_row(
            "SELECT info.id, c.file_name, info.series, info.number
             FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
             WHERE c.id = ?1",
            [comic_id],
            |row| {
                Ok(ComicNumberRecord {
                    comic_info_id: row.get(0)?,
                    file_name: row.get(1)?,
                    series: row.get(2)?,
                    number: row.get(3)?,
                })
            },
        )
        .optional()?;
    Ok(record)
}

impl LibraryStore {
    /// 只读预览：按传入顺序生成新期号，并标出与同系列已有期号冲突的行。
    pub fn assign_numbers_preview(
        &self,
        comic_ids: &[i64],
        options: AssignNumbersOptions,
    ) -> Result<AssignNumbersPreview, LibraryError> {
        options.validate()?;
        if comic_ids.is_empty() {
            return Err(LibraryError::Invalid("没有选中任何漫画".to_string()));
        }
        let connection = self.connection()?;
        let mut rows: Vec<AssignNumberRow> = Vec::with_capacity(comic_ids.len());
        let mut planned: Vec<usize> = Vec::new();
        let mut seen_info_ids: Vec<i64> = Vec::new();
        let mut next = options.start;
        for comic_id in comic_ids {
            let Some(record) = load_record(&connection, *comic_id)? else {
                rows.push(AssignNumberRow {
                    comic_id: *comic_id,
                    comic_info_id: 0,
                    file_name: String::new(),
                    series: String::new(),
                    old_number: String::new(),
                    new_number: String::new(),
                    status: AssignNumberStatus::Missing,
                    detail: "漫画已不在库中".to_string(),
                });
                continue;
            };
            if seen_info_ids.contains(&record.comic_info_id) {
                rows.push(AssignNumberRow {
                    comic_id: *comic_id,
                    comic_info_id: record.comic_info_id,
                    file_name: record.file_name,
                    series: record.series,
                    old_number: record.number,
                    new_number: String::new(),
                    status: AssignNumberStatus::Missing,
                    detail: "与本次列表中的另一条记录共用元数据（同一内容哈希），跳过".to_string(),
                });
                continue;
            }
            if options.only_empty && !record.number.trim().is_empty() {
                rows.push(AssignNumberRow {
                    comic_id: *comic_id,
                    comic_info_id: record.comic_info_id,
                    file_name: record.file_name,
                    series: record.series,
                    old_number: record.number,
                    new_number: String::new(),
                    status: AssignNumberStatus::Skipped,
                    detail: "已有期号（只处理未编号项）".to_string(),
                });
                continue;
            }
            seen_info_ids.push(record.comic_info_id);
            let new_number = next.to_string();
            next += options.step;
            let status = if new_number == record.number {
                AssignNumberStatus::Unchanged
            } else {
                AssignNumberStatus::WillChange
            };
            if status == AssignNumberStatus::WillChange {
                planned.push(rows.len());
            }
            rows.push(AssignNumberRow {
                comic_id: *comic_id,
                comic_info_id: record.comic_info_id,
                file_name: record.file_name,
                series: record.series,
                old_number: record.number,
                new_number,
                status,
                detail: String::new(),
            });
        }

        // 冲突检测：新期号被同系列、且不在「将被改写」之列的漫画占用。
        // 只改写的行才会腾出旧期号，因此排除它们；同批内其余行（跳过/未变）的期号仍可能被撞上。
        let rewritten_ids: Vec<i64> = planned.iter().map(|index| rows[*index].comic_id).collect();
        let mut series: Vec<String> = planned
            .iter()
            .map(|index| rows[*index].series.clone())
            .collect();
        series.sort();
        series.dedup();
        let occupied = load_occupied_numbers(&connection, &series, &rewritten_ids)?;
        let mut conflicts = Vec::new();
        for index in planned {
            let row = &mut rows[index];
            let Some(file_names) = occupied.get(&(row.series.clone(), row.new_number.clone()))
            else {
                continue;
            };
            row.status = AssignNumberStatus::Conflict;
            row.detail = format!(
                "期号 {} 已被同系列的「{}」占用",
                row.new_number,
                file_names.join("」、「")
            );
            conflicts.push(AssignNumberConflict {
                comic_id: row.comic_id,
                series: row.series.clone(),
                number: row.new_number.clone(),
                occupied_by: file_names.clone(),
            });
        }
        Ok(AssignNumbersPreview { rows, conflicts })
    }

    /// 应用：只写 `will_change` 行；整批一个事务，成功后在 `organize_journal` 留旧值快照。
    pub fn assign_numbers_apply(
        &self,
        rows: &[AssignNumberRow],
        options: AssignNumbersOptions,
        now: i64,
    ) -> Result<AssignNumbersSummary, LibraryError> {
        options.validate()?;
        let actionable: Vec<&AssignNumberRow> = rows
            .iter()
            .filter(|row| row.status == AssignNumberStatus::WillChange)
            .collect();
        let mut summary = AssignNumbersSummary {
            skipped: (rows.len() - actionable.len()) as u32,
            ..AssignNumbersSummary::default()
        };
        if actionable.is_empty() {
            return Ok(summary);
        }
        let run_id = self.start_organize_run("assign_numbers", &options.describe(), now)?;
        summary.run_id = Some(run_id);
        {
            let mut connection = self.connection()?;
            let transaction = connection.transaction()?;
            for row in actionable {
                match apply_one(&transaction, row, run_id, now) {
                    Ok(()) => summary.assigned += 1,
                    Err(error) => {
                        summary.failed += 1;
                        summary.failures.push(format!("{}: {error}", row.file_name));
                        tracing::warn!(comic_id = row.comic_id, error = %error, "分配期号失败");
                    }
                }
            }
            transaction.commit()?;
        }
        self.finish_organize_run(run_id, now)?;
        tracing::info!(
            run_id,
            assigned = summary.assigned,
            skipped = summary.skipped,
            failed = summary.failed,
            "分配期号完成"
        );
        Ok(summary)
    }

    /// 撤销一次编号批次：按批次内每份元数据的最早快照恢复 `number`。
    pub fn assign_numbers_undo(&self, run_id: i64, now: i64) -> Result<UndoSummary, LibraryError> {
        let entries: Vec<(i64, String)> = {
            let connection = self.connection()?;
            let (kind, status): (String, String) = connection
                .query_row(
                    "SELECT kind, status FROM organize_run WHERE id = ?1",
                    [run_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| LibraryError::NotFound(format!("编号批次 {run_id}")))?;
            if kind != "assign_numbers" {
                return Err(LibraryError::Invalid(format!(
                    "批次 {run_id} 不是分配期号批次"
                )));
            }
            if status == "undone" {
                return Err(LibraryError::Invalid("该编号批次已经撤销过".to_string()));
            }
            let mut statement = connection.prepare(
                "SELECT comic_id, detail FROM organize_journal
                 WHERE run_id = ?1 AND action = 'assign_number' ORDER BY id",
            )?;
            let rows = statement.query_map([run_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.filter_map(Result::ok).collect()
        };

        let mut summary = UndoSummary::default();
        let mut restored_info_ids: Vec<i64> = Vec::new();
        {
            let mut connection = self.connection()?;
            let transaction = connection.transaction()?;
            for (comic_id, detail) in entries {
                let snapshot: NumberSnapshot = serde_json::from_str(&detail)
                    .map_err(|error| LibraryError::Database(format!("编号快照损坏: {error}")))?;
                let info_id: Option<i64> = transaction
                    .query_row(
                        "SELECT comic_info_id FROM comic WHERE id = ?1",
                        [comic_id],
                        |row| row.get(0),
                    )
                    .optional()?;
                let Some(info_id) = info_id else {
                    summary.failed += 1;
                    summary.failures.push(format!("漫画 {comic_id} 已不在库中"));
                    continue;
                };
                // 同一份元数据被多行改写时，只有最早的快照才是原值。
                if restored_info_ids.contains(&info_id) {
                    continue;
                }
                restored_info_ids.push(info_id);
                transaction.execute(
                    "UPDATE comic_info SET number = ?1, edited = 1, last_time_metadata_set = ?2
                     WHERE id = ?3",
                    rusqlite::params![snapshot.old, now, info_id],
                )?;
                summary.restored += 1;
            }
            transaction.commit()?;
        }
        {
            let connection = self.connection()?;
            connection.execute(
                "UPDATE organize_run SET status = 'undone', ended_at = ?1 WHERE id = ?2",
                rusqlite::params![now, run_id],
            )?;
        }
        tracing::info!(
            run_id,
            restored = summary.restored,
            failed = summary.failed,
            "已撤销分配期号"
        );
        Ok(summary)
    }

    /// 最近一次未撤销的编号批次（供对话框的「撤销上一次批量编号」）。
    pub fn last_assign_numbers_run(&self) -> Result<Option<AssignNumbersLastRun>, LibraryError> {
        let connection = self.connection()?;
        let run = connection
            .query_row(
                "SELECT r.id, r.started_at, COUNT(j.id)
                 FROM organize_run r LEFT JOIN organize_journal j ON j.run_id = r.id
                 WHERE r.kind = 'assign_numbers' AND r.status = 'done'
                 GROUP BY r.id ORDER BY r.id DESC LIMIT 1",
                [],
                |row| {
                    Ok(AssignNumbersLastRun {
                        run_id: row.get(0)?,
                        started_at: row.get(1)?,
                        assigned: row.get::<_, i64>(2)? as u32,
                    })
                },
            )
            .optional()?;
        Ok(run)
    }
}

/// 旧值快照（`organize_journal.detail` 的 JSON 形状）。
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct NumberSnapshot {
    old: String,
    new: String,
}

/// 同系列、且不在 `excluded_ids` 内的已有期号 → 占用它的文件名。
fn load_occupied_numbers(
    connection: &Connection,
    series: &[String],
    excluded_ids: &[i64],
) -> Result<HashMap<(String, String), Vec<String>>, LibraryError> {
    let mut occupied: HashMap<(String, String), Vec<String>> = HashMap::new();
    if series.is_empty() {
        return Ok(occupied);
    }
    // 占位符由本函数的字面量模板生成，值全部走绑定参数。
    let series_placeholders = vec!["?"; series.len()].join(", ");
    let excluded_clause = if excluded_ids.is_empty() {
        String::new()
    } else {
        let placeholders = vec!["?"; excluded_ids.len()].join(", ");
        format!(" AND c.id NOT IN ({placeholders})")
    };
    let sql = format!(
        "SELECT info.series, info.number, c.file_name
         FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
         WHERE info.series IN ({series_placeholders}) AND TRIM(info.number) <> ''{excluded_clause}
         ORDER BY c.file_name"
    );
    let mut values: Vec<rusqlite::types::Value> = series
        .iter()
        .map(|value| rusqlite::types::Value::Text(value.clone()))
        .collect();
    values.extend(
        excluded_ids
            .iter()
            .map(|value| rusqlite::types::Value::Integer(*value)),
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(values), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (series, number, file_name) = row?;
        occupied
            .entry((series, number))
            .or_default()
            .push(file_name);
    }
    Ok(occupied)
}

fn apply_one(
    transaction: &rusqlite::Transaction<'_>,
    row: &AssignNumberRow,
    run_id: i64,
    now: i64,
) -> Result<(), LibraryError> {
    let info_id: i64 = transaction
        .query_row(
            "SELECT comic_info_id FROM comic WHERE id = ?1",
            [row.comic_id],
            |select| select.get(0),
        )
        .map_err(|_| LibraryError::NotFound(format!("漫画 {} 已不在库中", row.comic_id)))?;
    let old: String = transaction.query_row(
        "SELECT number FROM comic_info WHERE id = ?1",
        [info_id],
        |select| select.get(0),
    )?;
    transaction.execute(
        "UPDATE comic_info SET number = ?1, edited = 1, last_time_metadata_set = ?2 WHERE id = ?3",
        rusqlite::params![row.new_number, now, info_id],
    )?;
    let detail = serde_json::to_string(&NumberSnapshot {
        old,
        new: row.new_number.clone(),
    })
    .map_err(|error| LibraryError::Database(format!("编号快照序列化失败: {error}")))?;
    transaction.execute(
        "INSERT INTO organize_journal (at, action, comic_id, detail, run_id)
         VALUES (?1, 'assign_number', ?2, ?3, ?4)",
        rusqlite::params![now, row.comic_id, detail, run_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::query::{SearchQuery, SortKey};

    /// 建一个库：每本一个 zip，`ComicInfo.xml` 带系列与期号（标题带序号，保证内容哈希互不相同）。
    fn seeded(books: &[(&str, &str, &str)]) -> (tempfile::TempDir, LibraryStore, Vec<i64>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for (index, (file_name, series, number)) in books.iter().enumerate() {
            let path = dir.path().join(file_name);
            let file = std::fs::File::create(&path).expect("创建");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("ComicInfo.xml", options).expect("条目");
            writer
                .write_all(
                    format!(
                        "<ComicInfo><Title>Book {index}</Title><Series>{series}</Series><Number>{number}</Number></ComicInfo>"
                    )
                    .as_bytes(),
                )
                .expect("元数据");
            writer.start_file("001.png", options).expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([10, 20, 30, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("图片");
            writer.finish().expect("收尾");
        }
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let ids: Vec<i64> = store
            .list_comics(100)
            .expect("列表")
            .into_iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(ids.len(), books.len(), "应全部入库");
        (dir, store, ids)
    }

    /// 文件名 → `comic.id`（`list_comics` 按文件名排序，测试里按名字定位更稳）。
    fn comic_id(store: &LibraryStore, file_name: &str) -> i64 {
        store
            .list_comics(100)
            .expect("列表")
            .into_iter()
            .find(|row| row.file_name == file_name)
            .expect("存在该文件")
            .id
    }

    /// 库内 id → (系列, 期号)，供断言使用。
    fn numbers(store: &LibraryStore) -> Vec<(String, String)> {
        store
            .list_comics(100)
            .expect("列表")
            .into_iter()
            .map(|row| (row.series, row.number))
            .collect()
    }

    fn options(start: i64, step: i64, only_empty: bool) -> AssignNumbersOptions {
        AssignNumbersOptions {
            start,
            step,
            only_empty,
        }
    }

    #[test]
    fn rejects_invalid_options() {
        let (_dir, store, ids) = seeded(&[("a.cbz", "Starfall", "")]);
        assert!(
            store
                .assign_numbers_preview(&ids, options(-1, 1, false))
                .is_err()
        );
        assert!(
            store
                .assign_numbers_preview(&ids, options(1, 0, false))
                .is_err()
        );
        assert!(
            store
                .assign_numbers_preview(&[], options(1, 1, false))
                .is_err()
        );
    }

    #[test]
    fn preview_numbers_in_order_and_skips_numbered_rows() {
        let (_dir, store, ids) = seeded(&[
            ("a.cbz", "Starfall", ""),
            ("b.cbz", "Starfall", "9"),
            ("c.cbz", "Starfall", ""),
        ]);
        let preview = store
            .assign_numbers_preview(&ids, options(1, 1, true))
            .expect("预览");
        assert_eq!(
            preview
                .rows
                .iter()
                .map(|row| row.status)
                .collect::<Vec<_>>(),
            vec![
                AssignNumberStatus::WillChange,
                AssignNumberStatus::Skipped,
                AssignNumberStatus::WillChange
            ]
        );
        assert_eq!(preview.rows[0].new_number, "1", "跳过的行不占号");
        assert_eq!(preview.rows[2].new_number, "2");
        assert!(preview.conflicts.is_empty());
    }

    #[test]
    fn preview_reports_conflicts_with_same_series_outside_batch() {
        let (_dir, store, _ids) = seeded(&[
            ("taken.cbz", "Starfall", "2"),
            ("new.cbz", "Starfall", ""),
            ("other.cbz", "Moonfall", "2"),
        ]);
        // 只给 new.cbz 分配：起始 2 → 与库里的 Starfall #2 冲突；Moonfall 的同号不算冲突。
        let preview = store
            .assign_numbers_preview(&[comic_id(&store, "new.cbz")], options(2, 1, false))
            .expect("预览");
        assert_eq!(preview.rows[0].status, AssignNumberStatus::Conflict);
        assert!(preview.rows[0].detail.contains("taken.cbz"));
        assert_eq!(preview.conflicts.len(), 1);
        assert_eq!(preview.conflicts[0].number, "2");
        assert_eq!(preview.conflicts[0].occupied_by, vec!["taken.cbz"]);

        // 整批一起分配时不报冲突：被改写的行会腾出旧期号。
        let preview = store
            .assign_numbers_preview(
                &[comic_id(&store, "taken.cbz"), comic_id(&store, "new.cbz")],
                options(1, 1, false),
            )
            .expect("预览");
        assert!(preview.conflicts.is_empty());
    }

    #[test]
    fn apply_writes_numbers_and_undo_restores_original_values() {
        let (_dir, store, ids) = seeded(&[
            ("a.cbz", "Starfall", "5"),
            ("b.cbz", "Starfall", ""),
            ("c.cbz", "Starfall", "Annual 1"),
        ]);
        let preview = store
            .assign_numbers_preview(&ids, options(1, 1, false))
            .expect("预览");
        let summary = store
            .assign_numbers_apply(&preview.rows, options(1, 1, false), 1_700_000_000)
            .expect("应用");
        assert_eq!(summary.assigned, 3);
        assert_eq!(summary.skipped, 0);
        assert_eq!(summary.failed, 0);
        let run_id = summary.run_id.expect("批次 id");

        let after = numbers(&store);
        assert_eq!(
            after
                .iter()
                .map(|(_series, number)| number.as_str())
                .collect::<Vec<_>>(),
            vec!["1", "2", "3"]
        );
        // 分配期号同样是「用户编辑」，扫描不再覆盖。
        let edited: i64 = store
            .connection()
            .expect("连接")
            .query_row("SELECT edited FROM comic_info LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("查询");
        assert_eq!(edited, 1);

        let last = store
            .last_assign_numbers_run()
            .expect("最近批次")
            .expect("存在");
        assert_eq!(last.run_id, run_id);
        assert_eq!(last.assigned, 3);

        let undo = store
            .assign_numbers_undo(run_id, 1_700_000_100)
            .expect("撤销");
        assert_eq!(undo.restored, 3);
        assert_eq!(undo.failed, 0);
        let numbers: Vec<String> = store
            .list_comics(100)
            .expect("列表")
            .into_iter()
            .map(|row| row.number)
            .collect();
        assert!(
            numbers.contains(&"".to_string()) && numbers.contains(&"Annual 1".to_string()),
            "撤销后恢复原值: {numbers:?}"
        );
        assert!(store.last_assign_numbers_run().expect("查询").is_none());
        assert!(
            store.assign_numbers_undo(run_id, 1_700_000_200).is_err(),
            "不能撤销两次"
        );
    }

    #[test]
    fn apply_without_changes_creates_no_run() {
        let (_dir, store, ids) = seeded(&[("a.cbz", "Starfall", "1")]);
        let preview = store
            .assign_numbers_preview(&ids, options(1, 1, false))
            .expect("预览");
        assert_eq!(preview.rows[0].status, AssignNumberStatus::Unchanged);
        let summary = store
            .assign_numbers_apply(&preview.rows, options(1, 1, false), 1_700_000_000)
            .expect("应用");
        assert_eq!(summary.run_id, None);
        assert_eq!(summary.assigned, 0);
        assert_eq!(summary.skipped, 1);
        assert!(store.last_assign_numbers_run().expect("查询").is_none());
    }

    #[test]
    fn conflicts_are_skipped_and_step_is_honoured() {
        let (_dir, store, _ids) = seeded(&[
            ("taken.cbz", "Starfall", "3"),
            ("a.cbz", "Starfall", ""),
            ("b.cbz", "Starfall", ""),
            ("c.cbz", "Starfall", ""),
        ]);
        let preview = store
            .assign_numbers_preview(
                &[
                    comic_id(&store, "a.cbz"),
                    comic_id(&store, "b.cbz"),
                    comic_id(&store, "c.cbz"),
                ],
                AssignNumbersOptions {
                    start: 1,
                    step: 2,
                    only_empty: false,
                },
            )
            .expect("预览");
        assert_eq!(preview.rows[0].new_number, "1");
        assert_eq!(preview.rows[1].new_number, "3");
        assert_eq!(preview.rows[1].status, AssignNumberStatus::Conflict);
        assert_eq!(preview.rows[2].new_number, "5");
        let summary = store
            .assign_numbers_apply(
                &preview.rows,
                AssignNumbersOptions {
                    start: 1,
                    step: 2,
                    only_empty: false,
                },
                1_700_000_000,
            )
            .expect("应用");
        assert_eq!(summary.assigned, 2);
        assert_eq!(summary.skipped, 1, "冲突行计入跳过");
        let target_ids: Vec<i64> = ["a.cbz", "b.cbz", "c.cbz"]
            .iter()
            .map(|file_name| comic_id(&store, file_name))
            .collect();
        let assigned: Vec<String> = {
            let connection = store.connection().expect("连接");
            target_ids
                .iter()
                .map(|comic_id| {
                    connection
                        .query_row(
                            "SELECT info.number FROM comic c JOIN comic_info info ON info.id = c.comic_info_id WHERE c.id = ?1",
                            [comic_id],
                            |row| row.get::<_, String>(0),
                        )
                        .expect("查询")
                })
                .collect()
        };
        assert_eq!(
            assigned,
            vec!["1", "", "5"],
            "冲突行保持原值（b.cbz 原为空期号）"
        );
        assert_eq!(
            store
                .list_comics(100)
                .expect("列表")
                .into_iter()
                .find(|row| row.file_name == "taken.cbz")
                .expect("存在")
                .number,
            "3",
            "被占用的那本不受影响"
        );
    }

    #[test]
    fn assigned_order_matches_natural_sort_in_grid() {
        // LIB-28 验收：20 部漫画按当前顺序分配 1..20 后，网格的自然序与拖拽顺序一致。
        let books: Vec<(String, String, String)> = (0..20)
            .map(|index| {
                (
                    format!("book{index:02}.cbz"),
                    "Starfall".to_string(),
                    format!("{}", 100 - index),
                )
            })
            .collect();
        let borrowed: Vec<(&str, &str, &str)> = books
            .iter()
            .map(|(file_name, series, number)| {
                (file_name.as_str(), series.as_str(), number.as_str())
            })
            .collect();
        let (_dir, store, ids) = seeded(&borrowed);
        // list_comics 默认按文件名排序（book00..book19），与传入顺序一致。
        let preview = store
            .assign_numbers_preview(&ids, options(1, 1, false))
            .expect("预览");
        store
            .assign_numbers_apply(&preview.rows, options(1, 1, false), 1_700_000_000)
            .expect("应用");

        let sorted: Vec<String> = store
            .search(&SearchQuery {
                sort: SortKey::Series,
                limit: 0,
                ..SearchQuery::default()
            })
            .expect("查询")
            .into_iter()
            .map(|row| row.file_name)
            .collect();
        let expected: Vec<String> = (0..20).map(|index| format!("book{index:02}.cbz")).collect();
        assert_eq!(sorted, expected, "自然序应与分配顺序一致");
    }
}
