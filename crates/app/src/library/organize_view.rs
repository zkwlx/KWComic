//! 整理对话框的展示层（LIB-26 重命名 / LIB-27 整理到文件夹）：
//! core 的 `RenameRow` / `RenameSummary` / `UndoSummary` → Slint 模型与中文文案。
//!
//! 数据来源：`comic_library_core::organize`（预览、应用、撤销）。
//! 被谁消费：`src/library/app/organize.rs` 的整理对话框回调。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_library_core::{RenameRow, RenameStatus, RenameSummary, UndoSummary};

use crate::OrganizeRow;

/// 状态 → 中文标签（预览表「状态」列）。
pub fn status_label(status: RenameStatus) -> String {
    match status {
        RenameStatus::WillRename => crate::tr!("将重命名"),
        RenameStatus::Unchanged => crate::tr!("无需变更"),
        RenameStatus::Conflict => crate::tr!("冲突"),
        RenameStatus::Missing => crate::tr!("源文件缺失"),
        RenameStatus::NoMetadata => crate::tr!("缺元数据"),
        RenameStatus::ManualChange => crate::tr!("手动改名"),
    }
}

/// core 行 → Slint 行。
pub fn row_of(row: &RenameRow) -> OrganizeRow {
    OrganizeRow {
        id: row.comic_id as i32,
        current_name: row.current_name.clone().into(),
        target_name: row.target_name.clone().into(),
        status: status_label(row.status).into(),
        detail: row.detail.clone().into(),
    }
}

/// 预览汇总文案：可应用 / 跳过 / 冲突各几行（「只显示需要变更的项」的计数也用它）。
pub fn preview_summary(rows: &[RenameRow]) -> String {
    let actionable = rows
        .iter()
        .filter(|row| {
            matches!(
                row.status,
                RenameStatus::WillRename | RenameStatus::ManualChange
            )
        })
        .count();
    let conflicts = rows
        .iter()
        .filter(|row| row.status == RenameStatus::Conflict)
        .count();
    let skipped = rows.len() - actionable;
    crate::tr!(
        "预览：可应用 {} · 跳过 {} · 冲突 {}",
        actionable,
        skipped,
        conflicts,
    )
}

/// 应用结果文案（docs/05 LIB-26：N 重命名 / M 跳过 / K 失败）。
pub fn apply_summary(summary: &RenameSummary) -> String {
    let mut text = crate::tr!(
        "已重命名 {} · 跳过 {} · 失败 {}",
        summary.renamed,
        summary.skipped,
        summary.failed,
    );
    if !summary.failures.is_empty() {
        text.push_str(&format!("（{}）", summary.failures.join("；")));
    }
    text
}

/// 撤销结果文案（未完成批次撤销也走这里）。
pub fn undo_summary(summary: &UndoSummary) -> String {
    let mut text = crate::tr!("已撤销 {} · 失败 {}", summary.restored, summary.failed);
    if !summary.failures.is_empty() {
        text.push_str(&format!("（{}）", summary.failures.join("；")));
    }
    text
}

/// 未完成批次的提示文案；没有未完成批次时返回空串。
///
/// `kind` 与启动批次时写进 `organize_run.kind` 的值一致（`rename` / `organize_folder` / `assign_numbers`）。
pub fn unfinished_text(runs: &[(i64, String, i64)]) -> String {
    let Some((run_id, kind, _)) = runs.first() else {
        return String::new();
    };
    let kind_label = match kind.as_str() {
        "rename" => crate::tr!("重命名"),
        "organize_folder" => crate::tr!("整理到文件夹"),
        "author_archive" => crate::tr!("归集到作者目录"),
        "assign_numbers" => crate::tr!("分配期号"),
        other => other.to_string(),
    };
    crate::tr!(
        "上次的「{}」批次 #{} 没有正常结束；可以先撤销它再继续。",
        kind_label,
        run_id,
    )
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn row(status: RenameStatus) -> RenameRow {
        RenameRow {
            comic_id: 7,
            current_name: "旧.cbz".to_string(),
            target_name: "新.cbz".to_string(),
            status,
            target_path: "新.cbz".to_string(),
            detail: String::new(),
        }
    }

    #[test]
    fn status_labels_cover_all_six_kinds() {
        let all = [
            RenameStatus::WillRename,
            RenameStatus::Unchanged,
            RenameStatus::Conflict,
            RenameStatus::Missing,
            RenameStatus::NoMetadata,
            RenameStatus::ManualChange,
        ];
        let labels: Vec<String> = all.iter().map(|status| status_label(*status)).collect();
        assert_eq!(
            labels,
            [
                "将重命名",
                "无需变更",
                "冲突",
                "源文件缺失",
                "缺元数据",
                "手动改名"
            ]
        );
    }

    #[test]
    fn summary_counts_actionable_and_conflicts() {
        let rows = vec![
            row(RenameStatus::WillRename),
            row(RenameStatus::ManualChange),
            row(RenameStatus::Conflict),
            row(RenameStatus::Missing),
        ];
        assert_eq!(preview_summary(&rows), "预览：可应用 2 · 跳过 2 · 冲突 1");
    }

    #[test]
    fn apply_and_undo_texts_include_failures() {
        let summary = RenameSummary {
            run_id: Some(3),
            renamed: 2,
            skipped: 1,
            failed: 1,
            failures: vec!["a.cbz: 目标已存在".to_string()],
        };
        assert_eq!(
            apply_summary(&summary),
            "已重命名 2 · 跳过 1 · 失败 1（a.cbz: 目标已存在）"
        );
        let undo = UndoSummary {
            restored: 2,
            failed: 0,
            failures: Vec::new(),
        };
        assert_eq!(undo_summary(&undo), "已撤销 2 · 失败 0");
    }

    #[test]
    fn unfinished_text_names_the_kind() {
        assert_eq!(unfinished_text(&[]), "");
        let runs = vec![(12, "assign_numbers".to_string(), 0)];
        assert_eq!(
            unfinished_text(&runs),
            "上次的「分配期号」批次 #12 没有正常结束；可以先撤销它再继续。"
        );
    }

    #[test]
    fn row_of_maps_fields() {
        let mapped = row_of(&row(RenameStatus::WillRename));
        assert_eq!(mapped.id, 7);
        assert_eq!(mapped.status.as_str(), "将重命名");
        assert_eq!(mapped.current_name.as_str(), "旧.cbz");
    }
}
