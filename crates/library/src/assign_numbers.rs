//! 按当前顺序分配期号（见 `docs/05` LIB-28）：预览 → 应用 → 撤销。
//!
//! 数据来源：调用方传入的当前视图顺序（`comic_ids`）与分配参数（起始编号 / 步长 / 只处理未编号项）。
//! 唯一写入方：本模块（`comic_info.number` + `edited` / `last_time_metadata_set`，
//! 并在 `organize_run` / `organize_journal` 记批次与旧值快照）。
//! 消费方：书库应用的「按当前顺序分配期号」对话框。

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

    /// 字符串 → 状态（界面回传预览行时使用）。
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
mod tests;
