//! 维护对话框的展示层（GAP-P1-5 / LIB-30）：
//! core 的 `BackupEntry` / `RepairReport` / `RebuildReport` / `LibraryDiagnosis` → 中文文案与 Slint 行。
//!
//! 数据来源：`comic_library_core::maintenance`。
//! 被谁消费：`src/library/app/maintenance.rs` 的维护对话框回调。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use comic_library_core::{
    BackupEntry, BackupKind, LibraryDiagnosis, RebuildReport, RepairReport, RestoreOutcome,
};

use crate::BackupRow;

/// 备份类型 → 中文标签。
pub fn kind_label(kind: &str) -> String {
    match BackupKind::from_key(kind) {
        Some(BackupKind::Auto) => crate::tr!("自动"),
        Some(BackupKind::Manual) => crate::tr!("手动"),
        Some(BackupKind::PreMigration) => crate::tr!("迁移前"),
        None => crate::tr!("未知"),
    }
}

/// 备份记录 → 列表行。
pub fn backup_row(entry: &BackupEntry) -> BackupRow {
    let size = crate::common::format_bytes(entry.size_bytes);
    let state = if entry.exists {
        size
    } else {
        crate::tr!("{} · 文件已丢失", size,)
    };
    BackupRow {
        id: entry.id as i32,
        text: format!(
            "{} · {} · {}",
            crate::common::format_day(entry.created_at),
            kind_label(&entry.kind),
            state
        )
        .into(),
        exists: entry.exists,
    }
}

/// 「库受损」向导里的备份行（LIB-30）：库文件坏了读不出 `backup_history`，
/// 只有备份文件本身——`id` 用行号（恢复按路径走 `restore_library_file`），
/// 文案给「时间 · 体积 · 文件名」。
pub fn backup_file_row(index: usize, entry: &BackupEntry) -> BackupRow {
    let file_name = Path::new(&entry.file_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&entry.file_path);
    BackupRow {
        id: index as i32,
        text: format!(
            "{} · {} · {}",
            crate::common::format_day(entry.created_at),
            crate::common::format_bytes(entry.size_bytes),
            file_name
        )
        .into(),
        exists: entry.exists,
    }
}

/// 备份完成的提示。
pub fn backup_done(entry: &BackupEntry) -> String {
    crate::tr!(
        "已备份（{}）：{} · {}",
        kind_label(&entry.kind),
        entry.file_path,
        crate::common::format_bytes(entry.size_bytes),
    )
}

/// 恢复结果文案（附恢复前隔离副本路径，便于回退）。
pub fn restore_done(outcome: &RestoreOutcome) -> String {
    let mut text = crate::tr!(
        "已从备份恢复：{}（结构版本 {} → {}）",
        outcome.source,
        outcome.version_before,
        outcome.version_after,
    );
    if let Some(copy) = &outcome.recovery_copy {
        text.push_str(&crate::tr!("；恢复前的库另存于 {}", copy));
    }
    text
}

/// 修复报告文案（actions / problems 都给出）。
pub fn repair_report(report: &RepairReport) -> String {
    let mut text = crate::tr!(
        "检查：{} · {}",
        if report.ok {
            crate::tr!("通过")
        } else {
            crate::tr!("未通过")
        },
        report.quick_check,
    );
    if let Some(integrity) = &report.integrity_check {
        text.push_str(&crate::tr!(" · 深度检查：{}", integrity));
    }
    if !report.actions.is_empty() {
        text.push_str(&crate::tr!(" · 已修复：{}", report.actions.join("；")));
    }
    if !report.problems.is_empty() {
        text.push_str(&crate::tr!(" · 问题：{}", report.problems.join("；")));
    }
    text
}

/// 重建报告文案。
pub fn rebuild_report(report: &RebuildReport) -> String {
    crate::tr!(
        "已重建索引：{} 部漫画 · 标签归属 {} · 阅读列表归属 {} · 收藏 {}；状态快照已导出到 {}",
        report.comics,
        report.labels_relinked,
        report.lists_relinked,
        report.favorites_relinked,
        report.exported_state,
    )
}

/// 体检报告文案（打不开的库也能跑）。
pub fn diagnosis_report(path: &str, diagnosis: &LibraryDiagnosis) -> String {
    let mut parts = vec![crate::tr!("库目录：{}", path)];
    parts.push(if diagnosis.db_exists {
        crate::tr!("library.db：存在").to_string()
    } else {
        crate::tr!("library.db：不存在").to_string()
    });
    parts.push(crate::tr!(
        "检查：{} · {}",
        if diagnosis.ok { "通过" } else { "未通过" },
        diagnosis.quick_check,
    ));
    if let Some(version) = diagnosis.version {
        parts.push(crate::tr!("结构版本：{}", version));
    }
    if let Some(comics) = diagnosis.comics {
        parts.push(crate::tr!("漫画：{} 部", comics));
    }
    parts.push(crate::tr!("备份：{} 份", diagnosis.backups.len()));
    if !diagnosis.problems.is_empty() {
        parts.push(crate::tr!("问题：{}", diagnosis.problems.join("；")));
    }
    parts.join(" · ")
}

/// 备份列表的汇总文案。
pub fn backups_summary(entries: &[BackupEntry]) -> String {
    if entries.is_empty() {
        return crate::tr!("还没有备份；「立即备份」会在 <库>/.kwcomic/backups/ 生成快照。")
            .to_string();
    }
    let total: i64 = entries.iter().map(|entry| entry.size_bytes).sum();
    crate::tr!(
        "备份 {} 份 · 合计 {}（自动保留 5 / 手动 10 / 迁移前 3）",
        entries.len(),
        crate::common::format_bytes(total),
    )
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use comic_library_core::{BackupEntry, LibraryDiagnosis, RebuildReport, RepairReport};

    fn entry(exists: bool) -> BackupEntry {
        BackupEntry {
            id: 3,
            file_path: "/库/.kwcomic/backups/2026.db".to_string(),
            kind: "auto".to_string(),
            size_bytes: 4096,
            created_at: 1_790_000_000,
            exists,
        }
    }

    #[test]
    fn backup_rows_include_kind_and_missing_state() {
        let row = backup_row(&entry(true));
        assert!(row.text.as_str().contains("自动"));
        assert!(row.exists);
        let missing = backup_row(&entry(false));
        assert!(missing.text.as_str().contains("文件已丢失"));
        assert!(!missing.exists);
    }

    #[test]
    fn summaries_and_reports_cover_all_fields() {
        assert!(backups_summary(&[]).contains("还没有备份"));
        assert!(backups_summary(&[entry(true)]).contains("备份 1 份"));
        let report = RepairReport {
            ok: true,
            quick_check: "ok".to_string(),
            integrity_check: Some("ok".to_string()),
            actions: vec!["VACUUM".to_string()],
            problems: Vec::new(),
        };
        let text = repair_report(&report);
        assert!(text.contains("通过"));
        assert!(text.contains("VACUUM"));
        let rebuild = RebuildReport {
            exported_state: "/库/.kwcomic/rebuilt-state.json".to_string(),
            comics: 12,
            labels_relinked: 3,
            lists_relinked: 1,
            favorites_relinked: 2,
        };
        assert!(rebuild_report(&rebuild).contains("12 部漫画"));
        let diagnosis = LibraryDiagnosis {
            db_exists: true,
            ok: false,
            quick_check: "数据库磁盘映像格式错误".to_string(),
            problems: vec!["检查失败".to_string()],
            version: Some(13),
            comics: Some(5),
            backups: vec![entry(true)],
        };
        let text = diagnosis_report("/库", &diagnosis);
        assert!(text.contains("未通过"));
        assert!(text.contains("备份：1 份"));
    }

    #[test]
    fn kind_labels_cover_known_kinds() {
        assert_eq!(kind_label("auto"), "自动");
        assert_eq!(kind_label("manual"), "手动");
        assert_eq!(kind_label("pre_migration"), "迁移前");
        assert_eq!(kind_label("其它"), "未知");
    }
}
