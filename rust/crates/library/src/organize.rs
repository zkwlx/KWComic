//! 按元数据重命名文件（见 `docs/05` LIB-26）：模板 → 预览 → 应用 → 撤销。
//!
//! 数据来源：库内元数据（`metadata_edit`）与磁盘现状。
//! 唯一写入方：本模块（文件系统改名 + `comic.path` / `file_name` + `organize_run` / `organize_journal`）。
//! 消费方：`library_organize_preview` / `_apply` / `_undo` IPC 与书库的重命名对话框。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::error::LibraryError;
use crate::metadata_edit::MetadataDetail;
use crate::store::LibraryStore;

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

    /// IPC 字符串 → 状态（前端手工改行时会回传 `manual_change`）。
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

/// 撤销结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UndoSummary {
    pub restored: u32,
    pub failed: u32,
    pub failures: Vec<String>,
}

/// 模板渲染结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedName {
    pub name: String,
    /// 模板里出现的字段（用于 no_metadata 提示）。
    pub fields: Vec<String>,
    /// 有字段为空（`{field}` 单独出现且为空 → 该行跳过）。
    pub missing_field: Option<String>,
}

/// 模板错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateError {
    /// 文件名格式里出现 `/`（docs/05 LIB-26：禁止，改用整理到文件夹）。
    PathSeparator,
    /// `<...>` 未闭合。
    UnclosedOptional,
}

impl std::fmt::Display for TemplateError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TemplateError::PathSeparator => {
                write!(
                    formatter,
                    "文件名格式里不能包含「/」（如需分目录请用「整理到文件夹」）"
                )
            }
            TemplateError::UnclosedOptional => write!(formatter, "可选段 <...> 没有闭合"),
        }
    }
}

/// 渲染模板（LIB-26 的权威语法）。
///
/// - `{field}` 原样插入；`{field:000}` 按位数补零（非数字原样）。
/// - `<...>` 可选段：段内**所有**字段为空时整段消失（含标点）。
/// - `{field}` 在可选段之外且为空 → `missing_field`（调用方标记 `no_metadata`）。
pub fn render_template(
    template: &str,
    fields: &HashMap<String, String>,
) -> Result<RenderedName, TemplateError> {
    render_template_impl(template, fields, false)
}

/// 模板渲染实现；`allow_slash = true` 用于路径模板（`/` 是目录分隔）。
fn render_template_impl(
    template: &str,
    fields: &HashMap<String, String>,
    allow_slash: bool,
) -> Result<RenderedName, TemplateError> {
    if !allow_slash && template.contains('/') {
        return Err(TemplateError::PathSeparator);
    }
    let mut rendered = String::new();
    let mut used: Vec<String> = Vec::new();
    let mut missing: Option<String> = None;
    let mut rest = template;

    while let Some(start) = rest.find('<') {
        let (head, tail) = rest.split_at(start);
        // 可选段之前的部分按普通文本渲染
        let (head_text, head_missing) = render_segment(head, fields, &mut used);
        rendered.push_str(&head_text);
        if missing.is_none() {
            missing = head_missing;
        }
        let Some(end) = tail.find('>') else {
            return Err(TemplateError::UnclosedOptional);
        };
        let inner = &tail[1..end];
        let (inner_text, inner_missing) = render_segment(inner, fields, &mut used);
        // 规则：段内**所有**字段都为空时整段消失；只要有一个有值就渲染（空值留白）
        let all_empty = inner_missing.is_some() && option_segment_all_empty(inner, fields);
        if !all_empty {
            rendered.push_str(&inner_text);
        }
        rest = &tail[end + 1..];
    }
    let (tail_text, tail_missing) = render_segment(rest, fields, &mut used);
    rendered.push_str(&tail_text);
    if missing.is_none() {
        missing = tail_missing;
    }

    used.sort();
    used.dedup();
    Ok(RenderedName {
        // 路径模板保留 `/` 分层，由调用方逐段清洗
        name: if allow_slash {
            rendered
        } else {
            sanitize_name(&rendered)
        },
        fields: used,
        missing_field: missing,
    })
}

/// 渲染普通片段：返回（文本，缺失字段）。可选段内只看是否**全部**为空，因此这里把
/// 「有值的字段」也算进 `used`，缺失字段只在段外才致命。
fn render_segment(
    segment: &str,
    fields: &HashMap<String, String>,
    used: &mut Vec<String>,
) -> (String, Option<String>) {
    let mut output = String::new();
    let mut missing: Option<String> = None;
    let mut rest = segment;
    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            output.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let token = &rest[start + 1..start + end];
        let (field, format) = match token.split_once(':') {
            Some((field, format)) => (field.trim(), Some(format)),
            None => (token.trim(), None),
        };
        used.push(field.to_string());
        let value = fields.get(field).cloned().unwrap_or_default();
        if value.trim().is_empty() {
            if missing.is_none() {
                missing = Some(field.to_string());
            }
        } else {
            output.push_str(&apply_format(&value, format));
        }
        rest = &rest[start + end + 1..];
    }
    output.push_str(rest);
    (output, missing)
}

/// `{number:000}` → 位数不足补零；非数字或没写格式则原样。
fn apply_format(value: &str, format: Option<&str>) -> String {
    let Some(format) = format else {
        return value.to_string();
    };
    let width = format.trim_matches('0').len();
    let digits = format.chars().filter(|character| *character == '0').count();
    if width > 0 || digits == 0 {
        return value.to_string();
    }
    match value.parse::<i64>() {
        Ok(number) => {
            let negative = number < 0;
            let text = number.abs().to_string();
            let padded = if text.len() >= digits {
                text
            } else {
                format!("{}{}", "0".repeat(digits - text.len()), text)
            };
            if negative {
                format!("-{padded}")
            } else {
                padded
            }
        }
        Err(_) => value.to_string(),
    }
}

/// 非法字符替换与长度保护（LIB-26 边界：`:`、`/`、前导 `.`、>255 字节）。
pub fn sanitize_name(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|character| match character {
            '/' | ':' => '_',
            other => other,
        })
        .collect();
    let trimmed = replaced.trim().trim_matches('.').trim().to_string();
    let mut result = if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed
    };
    // 255 字节上限（UTF-8 按字节截断，保留完整字符）
    while result.len() > 255 {
        result.pop();
    }
    result
}

/// 模板可用字段（`docs/03` 列名 + 标题/年份）。
pub fn fields_of(detail: &MetadataDetail) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    let mut put = |key: &str, value: &str| {
        if !value.trim().is_empty() {
            fields.insert(key.to_string(), value.to_string());
        }
    };
    put("title", &detail.title);
    put("series", &detail.series);
    put("number", &detail.number);
    put("volume", &detail.volume);
    put("publisher", &detail.publisher);
    put("writer", &detail.writer);
    put("penciller", &detail.penciller);
    put("inker", &detail.inker);
    put("colorist", &detail.colorist);
    put("letterer", &detail.letterer);
    put("cover_artist", &detail.cover_artist);
    put("editor", &detail.editor);
    put("genre", &detail.genre);
    put("alternate_series", &detail.alternate_series);
    put("alternate_number", &detail.alternate_number);
    if let Some(year) = detail.year {
        fields.insert("year".to_string(), year.to_string());
    }
    if let Some(count) = detail.count {
        fields.insert("count".to_string(), count.to_string());
    }
    fields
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
            match self.move_one(row, now) {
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

    /// 移动一部漫画到目标路径（同卷 rename；跨目录失败时复制 + 校验 + 删除）。
    fn move_one(&self, row: &RenameRow, now: i64) -> Result<(), LibraryError> {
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
            "organize_folder",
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
                 WHERE action IN ('rename', 'organize_folder') AND at = ?1 AND comic_id IS NOT NULL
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

/// 目标路径的扩展名（预览用）。
pub fn with_extension(base: &Path, extension: &str) -> PathBuf {
    if extension.is_empty() {
        PathBuf::from(base)
    } else {
        PathBuf::from(format!("{}.{extension}", base.display()))
    }
}

/// 路径模板渲染结果（`/` 分层，段内语法与文件名模板一致）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPath {
    pub segments: Vec<String>,
    pub fields: Vec<String>,
    pub missing_field: Option<String>,
}

/// 渲染路径模板（LIB-27）：按 `/` 分段，逐段套用 LIB-26 的文件名语法。
pub fn render_path_template(
    template: &str,
    fields: &HashMap<String, String>,
) -> Result<RenderedPath, TemplateError> {
    let trimmed = template.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Err(TemplateError::PathSeparator);
    }
    // 先整体渲染（允许 `/`），这样可选段里带目录分隔也能正确消失
    let rendered = render_template_impl(trimmed, fields, true)?;
    let segments: Vec<String> = rendered
        .name
        .split('/')
        .map(|segment| sanitize_name(segment.trim()))
        .filter(|segment| !segment.is_empty())
        .collect();
    Ok(RenderedPath {
        segments,
        fields: rendered.fields,
        missing_field: rendered.missing_field,
    })
}

/// 可选段内的字段是否**全部**为空（没有字段时返回 false，按字面文本处理）。
fn option_segment_all_empty(segment: &str, fields: &HashMap<String, String>) -> bool {
    let mut found = false;
    let mut rest = segment;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}') else {
            break;
        };
        let token = &rest[start + 1..start + end];
        let field = token.split(':').next().unwrap_or(token).trim();
        found = true;
        if !fields
            .get(field)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false)
        {
            rest = &rest[start + end + 1..];
            continue;
        }
        return false;
    }
    found
}

/// 目标相对路径是否仍在库根内（禁止 `..` / 绝对路径 / 空段）。
pub fn safe_relative(path: &str) -> Option<()> {
    if path.is_empty() || path.starts_with('/') {
        return None;
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata_edit::MetadataPatch;
    use std::io::Write;

    fn fields(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn renders_templates_with_padding_and_optional_segments() {
        // docs/05 LIB-26 的三个示例
        let full = render_template(
            "{series} ({year}) - {number:000}< - {title}>",
            &fields(&[("series", "Starfall"), ("year", "2024"), ("number", "7")]),
        )
        .expect("渲染");
        assert_eq!(full.name, "Starfall (2024) - 007");
        assert!(full.missing_field.is_none());

        let no_year = render_template(
            "{series} ({year}) - {number:000}< - {title}>",
            &fields(&[("series", "Starfall"), ("number", "7"), ("title", "Dark")]),
        )
        .expect("渲染");
        assert_eq!(no_year.name, "Starfall () - 007 - Dark");

        let empty_series = render_template(
            "{series} ({year}) - {number:000}",
            &fields(&[("number", "1")]),
        )
        .expect("渲染");
        assert_eq!(empty_series.missing_field.as_deref(), Some("series"));

        // 可选段内全空 → 整段消失（含标点）
        let optional = render_template("{series}< ({year})>", &fields(&[("series", "Starfall")]))
            .expect("渲染");
        assert_eq!(optional.name, "Starfall");
        assert!(optional.missing_field.is_none(), "可选段内缺失不算致命");

        // Unicode / 空格 / # / & / 前导零
        let tricky = render_template(
            "{series} #{number:000} & {writer}",
            &fields(&[
                ("series", "星落 第二部"),
                ("number", "7"),
                ("writer", "A & B"),
            ]),
        )
        .expect("渲染");
        assert_eq!(tricky.name, "星落 第二部 #007 & A & B");

        // 非数字的 number 原样保留
        let alpha = render_template("{number:000}", &fields(&[("number", "7A")])).expect("渲染");
        assert_eq!(alpha.name, "7A");

        assert_eq!(
            render_template("a/b", &fields(&[])).expect_err("斜杠应报错"),
            TemplateError::PathSeparator
        );
        assert_eq!(
            render_template("<a", &fields(&[])).expect_err("未闭合应报错"),
            TemplateError::UnclosedOptional
        );
    }

    #[test]
    fn sanitizes_forbidden_characters_and_length() {
        assert_eq!(sanitize_name("a:b/c"), "a_b_c");
        assert_eq!(sanitize_name("..hidden"), "hidden");
        assert_eq!(sanitize_name("   "), "untitled");
        let long = "长".repeat(200);
        assert!(sanitize_name(&long).len() <= 255);
    }

    /// 建库 + 三本漫画（可指定的元数据与文件名）。
    fn seeded() -> (tempfile::TempDir, LibraryStore, Vec<i64>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for (index, series) in ["Starfall", "Starfall", ""].iter().enumerate() {
            let path = dir.path().join(format!("messy{index}.cbz"));
            let file = std::fs::File::create(&path).expect("创建");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("ComicInfo.xml", options).expect("条目");
            writer
                .write_all(
                    format!(
                        "<ComicInfo><Series>{series}</Series><Number>{}</Number></ComicInfo>",
                        index + 6
                    )
                    .as_bytes(),
                )
                .expect("元数据");
            writer.start_file("001.png", options).expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([9, 9, 9, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("图片");
            writer.finish().expect("收尾");
        }
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let ids = store
            .list_comics(10)
            .expect("列表")
            .into_iter()
            .map(|row| row.id)
            .collect();
        (dir, store, ids)
    }

    #[test]
    fn preview_reports_missing_conflict_and_no_metadata() {
        let (dir, store, ids) = seeded();
        // 目标名被占用 → conflict；源文件被删 → missing；缺 series → no_metadata
        std::fs::write(dir.path().join("Starfall 007.cbz"), b"occupied").expect("占位");
        std::fs::remove_file(dir.path().join("messy0.cbz")).expect("删除源文件");

        let rows = store
            .organize_preview(&ids, "{series} {number:000}")
            .expect("预览");
        assert_eq!(rows.len(), 3);
        let statuses: Vec<RenameStatus> = rows.iter().map(|row| row.status).collect();
        assert!(
            statuses.contains(&RenameStatus::Missing),
            "应含 missing：{rows:?}"
        );
        assert!(
            statuses.contains(&RenameStatus::Conflict),
            "应含 conflict（目标已存在）：{rows:?}"
        );
        assert!(
            statuses.contains(&RenameStatus::NoMetadata),
            "应含 no_metadata（缺 series）：{rows:?}"
        );
    }

    #[test]
    fn preview_reports_unchanged_and_manual_change() {
        let (_dir, store, ids) = seeded();
        let rows = store
            .organize_preview(&[ids[1]], "{series} {number:000}")
            .expect("预览");
        assert_eq!(rows[0].status, RenameStatus::WillRename);
        store
            .organize_apply(&rows, "{series} {number:000}", 1_700_000_600)
            .expect("应用");

        // unchanged：已经是目标名
        let again = store
            .organize_preview(&[ids[1]], "{series} {number:000}")
            .expect("再次预览");
        assert_eq!(again[0].status, RenameStatus::Unchanged);

        // manual_change：用户手工改名（第六类状态），冲突时自动降级为 conflict
        let mut manual = again[0].clone();
        manual.with_manual_target("我改的名字.cbz", false);
        assert_eq!(manual.status, RenameStatus::ManualChange);
        assert!(manual.target_path.ends_with("我改的名字.cbz"));
        let mut conflict = again[0].clone();
        conflict.with_manual_target("已被占用.cbz", true);
        assert_eq!(conflict.status, RenameStatus::Conflict);
    }

    #[test]
    fn apply_renames_and_undo_restores_names() {
        let (dir, store, ids) = seeded();
        let before: Vec<String> = ["messy0.cbz", "messy1.cbz", "messy2.cbz"]
            .iter()
            .map(|name| {
                let path = dir.path().join(name);
                format!(
                    "{}:{}",
                    name,
                    std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
                )
            })
            .collect();

        let rows = store
            .organize_preview(&ids[..2], "{series} {number:000}")
            .expect("预览");
        assert!(
            rows.iter()
                .all(|row| row.status == RenameStatus::WillRename)
        );
        let summary = store
            .organize_apply(&rows, "{series} {number:000}", 1_700_000_000)
            .expect("应用");
        assert_eq!(summary.renamed, 2);
        assert_eq!(summary.skipped, 0);
        assert!(dir.path().join("Starfall 006.cbz").exists());
        assert!(dir.path().join("Starfall 007.cbz").exists());
        assert!(!dir.path().join("messy0.cbz").exists());

        // 数据库与磁盘一致
        let rows = store.list_comics(10).expect("列表");
        let names: Vec<String> = rows.iter().map(|row| row.file_name.clone()).collect();
        assert!(names.contains(&"Starfall 006.cbz".to_string()));

        // 撤销：文件名与体积逐项回到操作前
        let undo = store
            .organize_undo(summary.run_id.expect("run id"), 1_700_000_100)
            .expect("撤销");
        assert_eq!(undo.restored, 2);
        assert_eq!(undo.failed, 0);
        let after: Vec<String> = ["messy0.cbz", "messy1.cbz", "messy2.cbz"]
            .iter()
            .map(|name| {
                let path = dir.path().join(name);
                format!(
                    "{}:{}",
                    name,
                    std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
                )
            })
            .collect();
        assert_eq!(after, before, "撤销后应与操作前一致");
    }

    #[test]
    fn case_only_rename_uses_two_steps() {
        let (dir, store, ids) = seeded();
        store
            .update_metadata(
                ids[0],
                &MetadataPatch {
                    series: Some("STARFALL".to_string()),
                    ..MetadataPatch::default()
                },
                None,
                1_700_000_200,
            )
            .expect("改元数据");
        let rows = store
            .organize_preview(&[ids[0]], "{series} {number:000}")
            .expect("预览");
        assert_eq!(rows[0].status, RenameStatus::WillRename);
        let summary = store
            .organize_apply(&rows, "{series} {number:000}", 1_700_000_300)
            .expect("应用");
        assert_eq!(summary.renamed, 1, "仅大小写变化也应完成");
        assert!(dir.path().join("STARFALL 006.cbz").exists());
    }

    #[test]
    fn undo_reports_rows_whose_file_disappeared() {
        let (dir, store, ids) = seeded();
        let rows = store
            .organize_preview(&[ids[0]], "{series} {number:000}")
            .expect("预览");
        let summary = store
            .organize_apply(&rows, "{series} {number:000}", 1_700_000_400)
            .expect("应用");
        std::fs::remove_file(dir.path().join("Starfall 006.cbz")).expect("用户删除");
        let undo = store
            .organize_undo(summary.run_id.expect("run id"), 1_700_000_500)
            .expect("撤销");
        assert_eq!(undo.restored, 0);
        assert_eq!(undo.failed, 1);
        assert!(
            undo.failures[0].contains("无法撤销"),
            "失败明细应可复制：{:?}",
            undo.failures
        );
    }

    #[test]
    fn renders_path_templates_and_rejects_escapes() {
        let rendered = render_path_template(
            "{series}/Vol.{volume}",
            &fields(&[("series", "Starfall"), ("volume", "3")]),
        )
        .expect("路径模板");
        assert_eq!(rendered.segments, vec!["Starfall", "Vol.3"]);
        // 以 `/` 结尾 → 只给目录（调用方沿用原文件名）
        let dirs_only = render_path_template(
            "{series}/Vol.{volume}/",
            &fields(&[("series", "Starfall"), ("volume", "3")]),
        )
        .expect("路径模板");
        assert_eq!(dirs_only.segments, vec!["Starfall", "Vol.3"]);
        assert!(rendered.missing_field.is_none());

        // 段内缺失字段 → 沿用 LIB-26 的 no_metadata 语义
        let missing = render_path_template("{series}/Vol.{volume}", &fields(&[])).expect("渲染");
        assert_eq!(missing.missing_field.as_deref(), Some("series"));

        assert!(safe_relative("Series/Vol.1/book.cbz").is_some());
        assert!(safe_relative("../outside/book.cbz").is_none());
        assert!(safe_relative("/absolute/book.cbz").is_none());
        assert!(safe_relative("Series//book.cbz").is_none());
    }

    #[test]
    fn organizes_into_folders_and_undo_restores_paths() {
        let (dir, store, ids) = seeded();
        let rows = store
            .organize_folder_preview(&ids[..2], "{series}/Vol.{volume}")
            .expect("预览");
        // 第 1、2 本都是 Starfall，volume 为空 → no_metadata（可选段未用，字段为空）
        assert!(rows.iter().all(|row| matches!(
            row.status,
            RenameStatus::NoMetadata | RenameStatus::WillRename
        )));

        // 用带可选段、以 `/` 结尾的模板：volume 为空时只留 series 目录并沿用原文件名
        let rows = store
            .organize_folder_preview(&ids[..2], "{series}< / Vol.{volume}>/")
            .expect("预览");
        assert_eq!(rows[0].status, RenameStatus::WillRename);
        assert!(
            rows[0].detail.contains("新目录"),
            "需要新建目录时应标记：{rows:?}"
        );
        assert_eq!(
            rows[0].target_path, "Starfall/messy0.cbz",
            "最后一段沿用原名"
        );

        let summary = store
            .organize_folder_apply(&rows, "{series}< / Vol.{volume}>/", 1_700_000_700)
            .expect("整理");
        assert_eq!(summary.renamed, 2);
        assert!(dir.path().join("Starfall/messy0.cbz").exists());
        assert!(dir.path().join("Starfall/messy1.cbz").exists());
        assert!(!dir.path().join("messy0.cbz").exists());

        // folder 表应建立目录记录，comic.parent_id 指向它
        let (folder_id, parent_id): (i64, i64) = {
            let connection = store.connection().expect("连接");
            let folder_id = connection
                .query_row("SELECT id FROM folder WHERE name = 'Starfall'", [], |row| {
                    row.get(0)
                })
                .expect("目录记录");
            let parent_id = connection
                .query_row(
                    "SELECT parent_id FROM comic WHERE id = ?1",
                    [ids[0]],
                    |row| row.get(0),
                )
                .expect("漫画");
            (folder_id, parent_id)
        };
        assert_eq!(parent_id, folder_id, "应同步 parent_id");

        // 撤销：文件回到库根
        let undo = store
            .organize_undo(summary.run_id.expect("run id"), 1_700_000_800)
            .expect("撤销");
        let listing: Vec<String> = std::fs::read_dir(dir.path())
            .expect("读目录")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        let journal: Vec<String> = {
            let connection = store.connection().expect("连接");
            let mut statement = connection
                .prepare("SELECT action, detail FROM organize_journal ORDER BY id")
                .expect("语句");
            let rows = statement
                .query_map([], |row| {
                    Ok(format!(
                        "{}: {}",
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?
                    ))
                })
                .expect("查询");
            rows.filter_map(Result::ok).collect()
        };
        assert_eq!(
            undo.restored, 2,
            "撤销应成功：{undo:?} / 目录：{listing:?} / 日志：{journal:?}"
        );
        assert!(
            dir.path().join("messy0.cbz").exists(),
            "目录：{listing:?} / 日志：{journal:?}"
        );
        assert!(dir.path().join("messy1.cbz").exists());
    }
}
