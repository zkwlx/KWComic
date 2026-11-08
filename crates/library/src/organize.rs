//! 按元数据重命名文件（见 `docs/05` LIB-26）：模板 → 预览 → 应用 → 撤销。
//!
//! 数据来源：库内元数据（`metadata_edit`）与磁盘现状。
//! 唯一写入方：本模块（文件系统改名 + `comic.path` / `file_name` + `organize_run` / `organize_journal`）。
//! 消费方：书库应用的整理/重命名对话框。

mod template;

use std::collections::HashMap;
use std::path::Path;

use crate::error::LibraryError;
use crate::store::LibraryStore;

pub use template::*;

/// 预览行的六类状态（docs/05 LIB-26 第 3 条，必须全部实现）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameStatus {
    /// 将重命名。
    WillRename,
    /// 新名与旧名相同。
    Unchanged,
    /// 目标已存在（或同批内重名）。
    Conflict,
    /// 源文件不存在。
    Missing,
    /// 模板所需字段为空（或模板非法）。
    NoMetadata,
    /// 用户手工改过目标名（应用时以手改值为准）。
    ManualChange,
}

impl RenameStatus {
    pub fn key(self) -> &'static str {
        match self {
            RenameStatus::WillRename => "will_rename",
            RenameStatus::Unchanged => "unchanged",
            RenameStatus::Conflict => "conflict",
            RenameStatus::Missing => "missing",
            RenameStatus::NoMetadata => "no_metadata",
            RenameStatus::ManualChange => "manual_change",
        }
    }

    /// 字符串 → 状态（界面手工改行时会回传 `manual_change`）。
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "will_rename" => Some(RenameStatus::WillRename),
            "unchanged" => Some(RenameStatus::Unchanged),
            "conflict" => Some(RenameStatus::Conflict),
            "missing" => Some(RenameStatus::Missing),
            "no_metadata" => Some(RenameStatus::NoMetadata),
            "manual_change" => Some(RenameStatus::ManualChange),
            _ => None,
        }
    }
}

/// 预览行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRow {
    pub comic_id: i64,
    pub current_name: String,
    pub target_name: String,
    pub status: RenameStatus,
    /// 目标相对库根的路径（与 `comic.path` 同口径）。
    pub target_path: String,
    /// 状态说明（冲突原因 / 缺哪个字段）。
    pub detail: String,
}

impl RenameRow {
    /// 用户在预览表里手工改了目标名（LIB-26 的 `manual_change`）：
    /// 应用时以手改值为准，但仍按目标是否已存在重新判定冲突。
    pub fn with_manual_target(&mut self, target_name: &str, target_exists: bool) {
        self.target_name = target_name.to_string();
        let parent = self
            .target_path
            .rsplit_once('/')
            .map(|(dir, _)| format!("{dir}/"))
            .unwrap_or_default();
        self.target_path = format!("{parent}{target_name}");
        if self.target_name == self.current_name {
            self.status = RenameStatus::Unchanged;
            self.detail = "新名与旧名相同".to_string();
            return;
        }
        if target_exists {
            self.status = RenameStatus::Conflict;
            self.detail = "目标文件已存在（或本批重名）".to_string();
            return;
        }
        self.status = RenameStatus::ManualChange;
        self.detail = "手工修改".to_string();
    }
}

/// 应用结果（LIB-26 的汇总：N 重命名 / M 跳过 / K 失败）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenameSummary {
    pub run_id: Option<i64>,
    pub renamed: u32,
    pub skipped: u32,
    pub failed: u32,
    /// 失败明细（复制用）。
    pub failures: Vec<String>,
}

/// 作者归集的一项：漫画 id + 相对库根的目标目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorArchiveTarget {
    pub comic_id: i64,
    pub target_dir: String,
}

/// 归集时遇到同名文件的处理策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    /// 自动追加 ` (2)`、` (3)`…，绝不覆盖。
    AutoSuffix,
    /// 标为冲突并跳过。
    Skip,
}

/// 撤销结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UndoSummary {
    pub restored: u32,
    pub failed: u32,
    pub failures: Vec<String>,
}

impl LibraryStore {
    /// 整理到文件夹的预览（LIB-27）：路径模板用 `/` 分层，最后一段是文件名。
    ///
    /// 额外状态沿用 [`RenameStatus`]：需要新建目录记在 `detail` 里（`新目录: …`），
    /// 目标在库外或跨卷直接判为 `conflict` 并说明原因（LIB-27 边界）。
    pub fn organize_folder_preview(
        &self,
        comic_ids: &[i64],
        template: &str,
    ) -> Result<Vec<RenameRow>, LibraryError> {
        let mut rows = Vec::new();
        let mut seen: HashMap<String, i64> = HashMap::new();
        for comic_id in comic_ids {
            let absolute_path = self.comic_location(*comic_id)?.0;
            let relative = self
                .comic_relative_path(*comic_id)?
                .unwrap_or_else(|| absolute_path.to_string_lossy().to_string());
            let current_name = absolute_path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let detail_meta = self.metadata_detail(*comic_id)?;
            let rendered = match render_path_template(template, &fields_of(&detail_meta)) {
                Ok(rendered) => rendered,
                Err(err) => {
                    rows.push(RenameRow {
                        comic_id: *comic_id,
                        current_name: current_name.clone(),
                        target_name: current_name,
                        status: RenameStatus::NoMetadata,
                        target_path: relative,
                        detail: err.to_string(),
                    });
                    continue;
                }
            };
            if let Some(field) = rendered.missing_field {
                rows.push(RenameRow {
                    comic_id: *comic_id,
                    current_name: current_name.clone(),
                    target_name: current_name,
                    status: RenameStatus::NoMetadata,
                    target_path: relative,
                    detail: format!("模板字段 {field} 为空"),
                });
                continue;
            }

            // 模板以 `/` 结尾 = 只给目录，沿用原文件名（LIB-27 的「最后一段不含 {...} 则沿用原名」延伸）
            let directories_only = template.trim_end().ends_with('/');
            // 最后一段若是文件名（不含扩展名占位）→ 沿用原扩展名；否则沿用原名
            let mut segments: Vec<String> = rendered.segments.clone();
            let last = if directories_only {
                String::new()
            } else {
                segments.pop().unwrap_or_default()
            };
            let extension = absolute_path
                .extension()
                .map(|value| value.to_string_lossy().to_string())
                .unwrap_or_default();
            // 空段（以 `/` 结尾）或末段自带扩展名时沿用原名/原样
            let has_extension = Path::new(&last).extension().is_some();
            let file_name = if last.trim().is_empty() {
                current_name.clone()
            } else if has_extension || extension.is_empty() {
                last.clone()
            } else {
                format!("{last}.{extension}")
            };
            let mut target_path = segments.join("/");
            if !target_path.is_empty() {
                target_path.push('/');
            }
            target_path.push_str(&file_name);

            let target_absolute = self.root().join(&target_path);
            let directory = target_absolute
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.root().to_path_buf());
            let new_folder = !directory.exists();
            let same_path = target_path == relative;
            let conflict_in_batch = seen.insert(target_path.clone(), *comic_id);
            let target_relative_check = safe_relative(&target_path);

            let (status, detail_text) = if target_relative_check.is_none() {
                (
                    RenameStatus::Conflict,
                    "目标在库根之外（禁止移出库）".to_string(),
                )
            } else if !absolute_path.exists() {
                (RenameStatus::Missing, "源文件不存在".to_string())
            } else if same_path {
                (RenameStatus::Unchanged, "位置未变化".to_string())
            } else if target_absolute.exists() || conflict_in_batch.is_some() {
                (
                    RenameStatus::Conflict,
                    "目标位置已存在（或本批重名）".to_string(),
                )
            } else {
                let note = if new_folder {
                    format!("新目录: {}", directory.display())
                } else {
                    String::new()
                };
                (RenameStatus::WillRename, note)
            };
            rows.push(RenameRow {
                comic_id: *comic_id,
                current_name,
                target_name: file_name,
                status,
                target_path,
                detail: detail_text,
            });
        }
        Ok(rows)
    }

    /// 作者归集的预览：目标目录由调用方逐部给出，文件名保持不变。
    ///
    /// 目标目录必须是库内相对路径；`AutoSuffix` 下目标重名会自动追加序号，
    /// `Skip` 下保持 conflict。其余状态与 LIB-26/27 共用 `RenameStatus`。
    pub fn organize_author_preview(
        &self,
        targets: &[AuthorArchiveTarget],
        conflict_policy: ConflictPolicy,
    ) -> Result<Vec<RenameRow>, LibraryError> {
        let mut rows = Vec::with_capacity(targets.len());
        let mut seen: HashMap<String, i64> = HashMap::new();
        for target in targets {
            let (absolute_path, _info_id, _hash) = self.comic_location(target.comic_id)?;
            let relative = self
                .comic_relative_path(target.comic_id)?
                .unwrap_or_else(|| absolute_path.to_string_lossy().to_string());
            let current_name = absolute_path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let target_dir = target.target_dir.trim_end_matches('/');
            let invalid_dir = target.target_dir.starts_with('/')
                || (!target_dir.is_empty() && safe_relative(target_dir).is_none());
            let mut target_path = if target_dir.is_empty() {
                current_name.clone()
            } else {
                format!("{target_dir}/{current_name}")
            };
            let mut target_name = current_name.clone();
            let source_exists = absolute_path.exists();
            let same_path = target_path == relative;
            if !invalid_dir && !same_path && source_exists {
                let target_absolute = self.root().join(&target_path);
                let conflict = target_absolute.exists() || seen.contains_key(&target_path);
                if conflict && conflict_policy == ConflictPolicy::Skip {
                    rows.push(RenameRow {
                        comic_id: target.comic_id,
                        current_name,
                        target_name,
                        status: RenameStatus::Conflict,
                        target_path,
                        detail: "目标位置已存在（或本批重名）".to_string(),
                    });
                    continue;
                }
                if conflict {
                    let mut suffix = 2_u32;
                    loop {
                        target_name = suffixed_name(&current_name, suffix);
                        target_path = if target_dir.is_empty() {
                            target_name.clone()
                        } else {
                            format!("{target_dir}/{target_name}")
                        };
                        let absolute = self.root().join(&target_path);
                        if !absolute.exists() && !seen.contains_key(&target_path) {
                            break;
                        }
                        suffix += 1;
                    }
                }
            }
            let target_absolute = self.root().join(&target_path);
            let directory = target_absolute
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.root().to_path_buf());
            let (status, detail) = if invalid_dir {
                (
                    RenameStatus::Conflict,
                    "目标在库根之外（禁止移出库）".to_string(),
                )
            } else if !source_exists {
                (RenameStatus::Missing, "源文件不存在".to_string())
            } else if same_path {
                (RenameStatus::Unchanged, "位置未变化".to_string())
            } else {
                (
                    RenameStatus::WillRename,
                    if directory.exists() {
                        String::new()
                    } else {
                        format!("新目录: {}", directory.display())
                    },
                )
            };
            // Skip 分支已提前 continue；这里只记录真正的目标，供本批重名检测。
            if status == RenameStatus::WillRename {
                seen.insert(target_path.clone(), target.comic_id);
            }
            rows.push(RenameRow {
                comic_id: target.comic_id,
                current_name,
                target_name,
                status,
                target_path,
                detail,
            });
        }
        Ok(rows)
    }

    /// 应用整理（LIB-27）：建目录 + 移动文件 + 同步 `comic.path` / `parent_id` / `folder` 表。
    pub fn organize_folder_apply(
        &self,
        rows: &[RenameRow],
        template: &str,
        now: i64,
    ) -> Result<RenameSummary, LibraryError> {
        let run_id = self.start_organize_run("organize_folder", template, now)?;
        let mut summary = RenameSummary {
            run_id: Some(run_id),
            ..RenameSummary::default()
        };
        for row in rows {
            if !matches!(
                row.status,
                RenameStatus::WillRename | RenameStatus::ManualChange
            ) {
                summary.skipped += 1;
                continue;
            }
            match self.move_one(row, now, "organize_folder") {
                Ok(()) => summary.renamed += 1,
                Err(err) => {
                    summary.failed += 1;
                    summary
                        .failures
                        .push(format!("{}: {err}", row.current_name));
                }
            }
        }
        self.finish_organize_run(run_id, now)?;
        tracing::info!(
            run_id,
            moved = summary.renamed,
            skipped = summary.skipped,
            failed = summary.failed,
            "整理完成"
        );
        Ok(summary)
    }

    /// 应用作者归集：与文件夹整理共用移动与 journal，但批次类型单独标记。
    pub fn organize_author_apply(
        &self,
        rows: &[RenameRow],
        now: i64,
    ) -> Result<RenameSummary, LibraryError> {
        let run_id = self.start_organize_run("author_archive", "author archive", now)?;
        let mut summary = RenameSummary {
            run_id: Some(run_id),
            ..RenameSummary::default()
        };
        for row in rows {
            if !matches!(
                row.status,
                RenameStatus::WillRename | RenameStatus::ManualChange
            ) {
                summary.skipped += 1;
                continue;
            }
            match self.move_one(row, now, "author_archive") {
                Ok(()) => summary.renamed += 1,
                Err(err) => {
                    summary.failed += 1;
                    summary
                        .failures
                        .push(format!("{}: {err}", row.current_name));
                }
            }
        }
        self.finish_organize_run(run_id, now)?;
        tracing::info!(
            run_id,
            moved = summary.renamed,
            skipped = summary.skipped,
            failed = summary.failed,
            "作者归集完成"
        );
        Ok(summary)
    }

    /// 移动一部漫画到目标路径（同卷 rename；跨目录失败时复制 + 校验 + 删除）。
    fn move_one(
        &self,
        row: &RenameRow,
        now: i64,
        journal_action: &str,
    ) -> Result<(), LibraryError> {
        let source = self.comic_location(row.comic_id)?.0;
        let target = self.root().join(&row.target_path);
        if source == target {
            return Ok(());
        }
        if let Some(directory) = target.parent() {
            std::fs::create_dir_all(directory)?;
        }
        if std::fs::rename(&source, &target).is_err() {
            // 跨目录/卷：复制 → 校验大小 → 删除原文件（任一步失败保留原文件）
            std::fs::copy(&source, &target)?;
            let source_len = std::fs::metadata(&source)?.len();
            let target_len = std::fs::metadata(&target)?.len();
            if source_len != target_len {
                let _ = std::fs::remove_file(&target);
                return Err(LibraryError::Invalid(
                    "移动后大小不一致，已保留原文件".to_string(),
                ));
            }
            std::fs::remove_file(&source)?;
        }
        let parent_id = self.ensure_folder_record(&row.target_path, now)?;
        let from_relative = self
            .comic_relative_path(row.comic_id)
            .ok()
            .flatten()
            .unwrap_or_else(|| row.current_name.clone());
        let connection = self.connection()?;
        connection.execute(
            "UPDATE comic SET path = ?1, file_name = ?2, parent_id = ?3 WHERE id = ?4",
            rusqlite::params![row.target_path, row.target_name, parent_id, row.comic_id],
        )?;
        drop(connection);
        self.record_journal(
            now,
            journal_action,
            Some(row.comic_id),
            &format!("{from_relative} → {}", row.target_path),
        )?;
        Ok(())
    }

    /// 确保目标目录在 `folder` 表里存在（逐级 upsert），返回叶子目录 id（库根为 0）。
    fn ensure_folder_record(&self, target_path: &str, _now: i64) -> Result<i64, LibraryError> {
        let Some((directory, _)) = target_path.rsplit_once('/') else {
            return Ok(0);
        };
        let mut parent_id = 0_i64;
        let mut accumulated = String::new();
        for segment in directory.split('/') {
            accumulated = if accumulated.is_empty() {
                segment.to_string()
            } else {
                format!("{accumulated}/{segment}")
            };
            let connection = self.connection()?;
            let existing: Option<i64> = connection
                .query_row(
                    "SELECT id FROM folder WHERE parent_id = ?1 AND name = ?2",
                    rusqlite::params![parent_id, segment],
                    |row| row.get(0),
                )
                .ok();
            parent_id = match existing {
                Some(id) => id,
                None => {
                    connection.execute(
                        "INSERT INTO folder (parent_id, name, path) VALUES (?1, ?2, ?3)",
                        rusqlite::params![parent_id, segment, accumulated],
                    )?;
                    connection.last_insert_rowid()
                }
            };
        }
        Ok(parent_id)
    }

    /// 预览（只读）：算出每部漫画的新名与状态（六类之一）。
    pub fn organize_preview(
        &self,
        comic_ids: &[i64],
        template: &str,
    ) -> Result<Vec<RenameRow>, LibraryError> {
        let mut rows = Vec::new();
        let mut seen_names: HashMap<String, i64> = HashMap::new();
        for comic_id in comic_ids {
            let (absolute_path, _info_id, _hash) = self.comic_location(*comic_id)?;
            let relative = self
                .comic_relative_path(*comic_id)?
                .unwrap_or_else(|| absolute_path.to_string_lossy().to_string());
            let absolute = self.root().join(&relative);
            let current_name = absolute
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let parent = relative
                .rsplit_once('/')
                .map(|(dir, _)| format!("{dir}/"))
                .unwrap_or_default();
            let extension = absolute
                .extension()
                .map(|value| value.to_string_lossy().to_string())
                .unwrap_or_default();

            let detail = self.metadata_detail(*comic_id)?;
            let rendered = match render_template(template, &fields_of(&detail)) {
                Ok(rendered) => rendered,
                Err(err) => {
                    rows.push(RenameRow {
                        comic_id: *comic_id,
                        current_name: current_name.clone(),
                        target_name: current_name,
                        status: RenameStatus::NoMetadata,
                        target_path: relative,
                        detail: err.to_string(),
                    });
                    continue;
                }
            };
            if let Some(field) = rendered.missing_field {
                rows.push(RenameRow {
                    comic_id: *comic_id,
                    current_name: current_name.clone(),
                    target_name: current_name,
                    status: RenameStatus::NoMetadata,
                    target_path: relative,
                    detail: format!("模板字段 {field} 为空"),
                });
                continue;
            }
            let target_name = if extension.is_empty() {
                rendered.name.clone()
            } else {
                format!("{}.{extension}", rendered.name)
            };
            let target_path = format!("{parent}{target_name}");
            let source_exists = absolute.exists();
            let same_name = target_name == current_name;
            let target_absolute = self.root().join(&target_path);
            let conflict_with_disk = !same_name && target_absolute.exists();
            let conflict_in_batch = seen_names.insert(target_name.clone(), *comic_id);

            let (status, detail_text) = if !source_exists {
                (RenameStatus::Missing, "源文件不存在".to_string())
            } else if same_name {
                (RenameStatus::Unchanged, "新名与旧名相同".to_string())
            } else if conflict_with_disk || conflict_in_batch.is_some() {
                (
                    RenameStatus::Conflict,
                    "目标文件已存在（或本批重名）".to_string(),
                )
            } else {
                (RenameStatus::WillRename, String::new())
            };
            rows.push(RenameRow {
                comic_id: *comic_id,
                current_name,
                target_name,
                status,
                target_path,
                detail: detail_text,
            });
        }
        Ok(rows)
    }

    /// 应用：逐行改名并写库；成功记入 `organize_journal`（供撤销）。
    ///
    /// 只处理 `will_rename` 与 `manual_change`；其余状态计入 `skipped`。
    pub fn organize_apply(
        &self,
        rows: &[RenameRow],
        template: &str,
        now: i64,
    ) -> Result<RenameSummary, LibraryError> {
        let run_id = self.start_organize_run("rename", template, now)?;
        let mut summary = RenameSummary {
            run_id: Some(run_id),
            ..RenameSummary::default()
        };
        for row in rows {
            let actionable = matches!(
                row.status,
                RenameStatus::WillRename | RenameStatus::ManualChange
            );
            if !actionable {
                summary.skipped += 1;
                continue;
            }
            match self.rename_one(row, now) {
                Ok(()) => summary.renamed += 1,
                Err(err) => {
                    summary.failed += 1;
                    summary
                        .failures
                        .push(format!("{}: {err}", row.current_name));
                    tracing::warn!(comic_id = row.comic_id, error = %err, "重命名失败");
                }
            }
        }
        self.finish_organize_run(run_id, now)?;
        tracing::info!(
            run_id,
            renamed = summary.renamed,
            skipped = summary.skipped,
            failed = summary.failed,
            "重命名完成"
        );
        Ok(summary)
    }

    /// 改名一部（大小写不敏感文件系统上的「仅大小写变化」走两步改名）。
    fn rename_one(&self, row: &RenameRow, now: i64) -> Result<(), LibraryError> {
        let (relative, _info_id, _hash) = self.comic_location(row.comic_id)?;
        let source = self.root().join(&relative);
        let target = self.root().join(&row.target_path);
        if !source.exists() {
            return Err(LibraryError::NotFound(row.current_name.clone()));
        }
        if source.file_name() != target.file_name() {
            let lower_source = source.to_string_lossy().to_lowercase();
            let lower_target = target.to_string_lossy().to_lowercase();
            if lower_source == lower_target {
                // 仅大小写变化：APFS 大小写不敏感，需要经由临时名
                let temporary = source.with_file_name(format!(".{}.tmp", row.current_name));
                std::fs::rename(&source, &temporary)?;
                std::fs::rename(&temporary, &target)?;
            } else {
                std::fs::rename(&source, &target)?;
            }
        }
        let from_relative = self
            .comic_relative_path(row.comic_id)
            .ok()
            .flatten()
            .unwrap_or_else(|| row.current_name.clone());
        let connection = self.connection()?;
        connection.execute(
            "UPDATE comic SET path = ?1, file_name = ?2 WHERE id = ?3",
            rusqlite::params![row.target_path, row.target_name, row.comic_id],
        )?;
        drop(connection);
        self.record_journal(
            now,
            "rename",
            Some(row.comic_id),
            &format!("{from_relative} → {}", row.target_path),
        )?;
        Ok(())
    }

    /// 撤销一次运行：按相反顺序把文件名改回去；单行失败不影响其它行。
    pub fn organize_undo(&self, run_id: i64, now: i64) -> Result<UndoSummary, LibraryError> {
        let entries: Vec<(i64, String, String)> = {
            let connection = self.connection()?;
            let started_at: i64 = connection
                .query_row(
                    "SELECT started_at FROM organize_run WHERE id = ?1",
                    [run_id],
                    |row| row.get(0),
                )
                .map_err(|_| LibraryError::NotFound(format!("整理批次 {run_id}")))?;
            let mut statement = connection.prepare(
                "SELECT comic_id, detail FROM organize_journal
                 WHERE action IN ('rename', 'organize_folder', 'author_archive')
                   AND at = ?1 AND comic_id IS NOT NULL
                 ORDER BY id DESC",
            )?;
            let rows = statement.query_map([started_at], |row| {
                let comic_id: i64 = row.get(0)?;
                let detail: String = row.get(1)?;
                Ok((comic_id, detail))
            })?;
            rows.filter_map(Result::ok)
                .filter_map(|(comic_id, detail)| {
                    detail
                        .split_once(" → ")
                        .map(|(from, to)| (comic_id, from.to_string(), to.to_string()))
                })
                .collect()
        };

        let mut summary = UndoSummary::default();
        for (comic_id, from_name, to_name) in entries {
            let current_path: Option<String> = self.connection().ok().and_then(|connection| {
                connection
                    .query_row("SELECT path FROM comic WHERE id = ?1", [comic_id], |row| {
                        row.get(0)
                    })
                    .ok()
            });
            let Some(current_path) = current_path else {
                summary.failed += 1;
                summary.failures.push(format!("漫画 {comic_id} 已不在库中"));
                continue;
            };
            let current = self.root().join(&current_path);
            // 日志里的 from 是操作前的相对路径（含原目录），撤销时原样还原
            let restore = self.root().join(&from_name);
            if !current.exists() {
                summary.failed += 1;
                summary
                    .failures
                    .push(format!("{to_name}: 文件已被移动或删除，无法撤销"));
                continue;
            }
            let rename = std::fs::rename(&current, &restore);
            match rename {
                Ok(()) => {
                    let file_name = restore
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let connection = self.connection()?;
                    connection.execute(
                        "UPDATE comic SET path = ?1, file_name = ?2 WHERE id = ?3",
                        rusqlite::params![from_name, file_name, comic_id],
                    )?;
                    drop(connection);
                    summary.restored += 1;
                }
                Err(err) => {
                    summary.failed += 1;
                    summary.failures.push(format!("{to_name}: {err}"));
                }
            }
        }
        let connection = self.connection()?;
        connection.execute(
            "UPDATE organize_run SET status = 'undone', ended_at = ?1 WHERE id = ?2",
            rusqlite::params![now, run_id],
        )?;
        drop(connection);
        tracing::info!(
            run_id,
            restored = summary.restored,
            failed = summary.failed,
            "已撤销重命名"
        );
        Ok(summary)
    }

    /// 打开一个整理批次（`running`），崩溃后可用于提示「上次整理未完成」。
    pub fn start_organize_run(
        &self,
        kind: &str,
        template: &str,
        now: i64,
    ) -> Result<i64, LibraryError> {
        let connection = self.connection()?;
        connection.execute(
            "INSERT INTO organize_run (kind, template, status, started_at) VALUES (?1, ?2, 'running', ?3)",
            rusqlite::params![kind, template, now],
        )?;
        Ok(connection.last_insert_rowid())
    }

    /// 结束批次。
    pub fn finish_organize_run(&self, run_id: i64, now: i64) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE organize_run SET status = 'done', ended_at = ?1 WHERE id = ?2",
            rusqlite::params![now, run_id],
        )?;
        Ok(())
    }

    /// 未完成的批次（应用崩溃后用于提示继续/撤销）。
    pub fn unfinished_organize_runs(&self) -> Result<Vec<(i64, String, i64)>, LibraryError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT id, kind, started_at FROM organize_run WHERE status = 'running' ORDER BY id DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }
}

/// `name.cbz` → `name (2).cbz`；无扩展名时直接追加。
fn suffixed_name(name: &str, suffix: u32) -> String {
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    match path.extension().and_then(|value| value.to_str()) {
        Some(extension) => format!("{stem} ({suffix}).{extension}"),
        None => format!("{stem} ({suffix})"),
    }
}

#[cfg(test)]
mod tests;
