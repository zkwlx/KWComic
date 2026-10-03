//! 「按当前顺序分配期号」对话框的展示层（LIB-28）：
//! core 的 `AssignNumberRow` / `AssignNumbersSummary` / `AssignNumbersLastRun` → Slint 模型与中文文案。
//!
//! 数据来源：`comic_library_core::assign_numbers`。
//! 被谁消费：`src/library/app/numbers.rs` 的编号对话框回调。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_library_core::{
    AssignNumberRow, AssignNumberStatus, AssignNumbersLastRun, AssignNumbersSummary,
};

use crate::NumberRow;

/// 状态 → 中文标签（预览表「状态」列）。
pub fn status_label(status: AssignNumberStatus) -> String {
    match status {
        AssignNumberStatus::WillChange => crate::tr!("将写入"),
        AssignNumberStatus::Unchanged => crate::tr!("无需变更"),
        AssignNumberStatus::Skipped => crate::tr!("跳过"),
        AssignNumberStatus::Conflict => crate::tr!("冲突"),
        AssignNumberStatus::Missing => crate::tr!("缺失"),
    }
}

/// core 行 → Slint 行。
pub fn row_of(row: &AssignNumberRow) -> NumberRow {
    NumberRow {
        id: row.comic_id as i32,
        file_name: row.file_name.clone().into(),
        series: row.series.clone().into(),
        old_number: row.old_number.clone().into(),
        new_number: row.new_number.clone().into(),
        status: status_label(row.status).into(),
        detail: row.detail.clone().into(),
    }
}

/// 预览汇总：将写入 / 跳过 / 冲突各几行。
pub fn preview_summary(rows: &[AssignNumberRow], conflicts: usize) -> String {
    let will_change = rows
        .iter()
        .filter(|row| row.status == AssignNumberStatus::WillChange)
        .count();
    let skipped = rows
        .iter()
        .filter(|row| {
            matches!(
                row.status,
                AssignNumberStatus::Skipped | AssignNumberStatus::Unchanged
            )
        })
        .count();
    crate::tr!(
        "预览：将写入 {} · 跳过 {} · 冲突 {} / 共 {} 部",
        will_change,
        skipped,
        conflicts,
        rows.len()
    )
}

/// 应用结果文案。
pub fn apply_summary(summary: &AssignNumbersSummary) -> String {
    let mut text = crate::tr!(
        "已编号 {} · 跳过 {} · 失败 {}",
        summary.assigned,
        summary.skipped,
        summary.failed,
    );
    if !summary.failures.is_empty() {
        text.push_str(&format!("（{}）", summary.failures.join("；")));
    }
    text
}

/// 底部「撤销上一次批量编号」按钮文案；没有可撤销批次时返回空串。
pub fn last_run_text(last: Option<AssignNumbersLastRun>) -> String {
    match last {
        Some(run) => crate::tr!("撤销上一次批量编号（{} 部）", run.assigned),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn row(status: AssignNumberStatus) -> AssignNumberRow {
        AssignNumberRow {
            comic_id: 3,
            comic_info_id: 2,
            file_name: "a.cbz".to_string(),
            series: "系列".to_string(),
            old_number: "1".to_string(),
            new_number: "2".to_string(),
            status,
            detail: String::new(),
        }
    }

    #[test]
    fn status_labels_cover_all_kinds() {
        let all = [
            AssignNumberStatus::WillChange,
            AssignNumberStatus::Unchanged,
            AssignNumberStatus::Skipped,
            AssignNumberStatus::Conflict,
            AssignNumberStatus::Missing,
        ];
        let labels: Vec<String> = all.iter().map(|status| status_label(*status)).collect();
        assert_eq!(labels, ["将写入", "无需变更", "跳过", "冲突", "缺失"]);
    }

    #[test]
    fn preview_counts_will_change_and_skips() {
        let rows = vec![
            row(AssignNumberStatus::WillChange),
            row(AssignNumberStatus::WillChange),
            row(AssignNumberStatus::Skipped),
            row(AssignNumberStatus::Conflict),
        ];
        assert_eq!(
            preview_summary(&rows, 1),
            "预览：将写入 2 · 跳过 1 · 冲突 1 / 共 4 部"
        );
    }

    #[test]
    fn apply_text_and_last_run_text() {
        let summary = AssignNumbersSummary {
            run_id: Some(9),
            assigned: 3,
            skipped: 1,
            failed: 0,
            failures: Vec::new(),
        };
        assert_eq!(apply_summary(&summary), "已编号 3 · 跳过 1 · 失败 0");
        assert_eq!(last_run_text(None), "");
        let last = AssignNumbersLastRun {
            run_id: 9,
            started_at: 0,
            assigned: 3,
        };
        assert_eq!(last_run_text(Some(last)), "撤销上一次批量编号（3 部）");
    }

    #[test]
    fn row_of_maps_fields() {
        let mapped = row_of(&row(AssignNumberStatus::WillChange));
        assert_eq!(mapped.id, 3);
        assert_eq!(mapped.new_number.as_str(), "2");
        assert_eq!(mapped.status.as_str(), "将写入");
    }
}
