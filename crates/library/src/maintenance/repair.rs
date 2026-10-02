//! 库诊断 / 修复 / 重建与恢复（`crates/library/src/maintenance.rs` 的子模块）。
//!
//! 数据来源：库目录下的 `.kwcomic/library.db`（及其备份 / 隔离副本）；
//! 消费方：书库应用的「库维护」对话框与启动时的「库受损」向导。
//! 备份的创建 / 清理 / 列表留在父模块，这里只负责「检查与修复」。

use super::backup::backup_path_by_id;
use super::*;

pub fn diagnose_library(root: &Path) -> Result<LibraryDiagnosis, LibraryError> {
    let db_path = root.join(METADATA_DIR).join("library.db");
    let mut diagnosis = LibraryDiagnosis {
        db_exists: db_path.exists(),
        ok: false,
        quick_check: String::new(),
        problems: Vec::new(),
        version: None,
        comics: None,
        backups: list_backups(root).unwrap_or_default(),
    };
    if !diagnosis.db_exists {
        diagnosis.problems.push("找不到 library.db".to_string());
        return Ok(diagnosis);
    }
    let connection = match Connection::open(&db_path) {
        Ok(connection) => connection,
        Err(error) => {
            diagnosis.problems.push(format!("无法打开数据库: {error}"));
            return Ok(diagnosis);
        }
    };
    match run_checks(&connection, false) {
        Ok(report) => {
            diagnosis.ok = report.ok;
            diagnosis.quick_check = report.quick_check;
            diagnosis.problems = report.problems;
        }
        Err(error) => diagnosis.problems.push(format!("检查失败: {error}")),
    }
    diagnosis.version = user_version(&connection).ok();
    diagnosis.comics = connection
        .query_row("SELECT COUNT(*) FROM comic", [], |row| row.get::<_, i64>(0))
        .ok()
        .map(|count| count as u32);
    Ok(diagnosis)
}

/// 打开库目录并做轻微修复（向导里的「尝试修复」）。
pub fn repair_library(root: &Path, deep: bool, now: i64) -> Result<RepairReport, LibraryError> {
    let _lock = MaintenanceLock::acquire(root, LOCK_TIMEOUT)?;
    let db_path = root.join(METADATA_DIR).join("library.db");
    let connection = Connection::open(&db_path)?;
    let mut report = run_checks(&connection, deep)?;
    if report.ok {
        report.actions = apply_light_repairs(&connection)?;
        tracing::info!(root = %root.display(), "库已修复（无损）");
    } else {
        tracing::warn!(root = %root.display(), "库检查未通过，需要从备份恢复或重建");
    }
    let _ = now;
    Ok(report)
}

/// 不经过 `LibraryStore` 的恢复（损坏库里 store 可能打不开）。
pub fn restore_library(
    root: &Path,
    backup_id: i64,
    now: i64,
) -> Result<RestoreOutcome, LibraryError> {
    let _lock = MaintenanceLock::acquire(root, LOCK_TIMEOUT)?;
    let backup_path = backup_path_by_id(root, backup_id)?;
    validate_backup(&backup_path)?;
    let db_path = root.join(METADATA_DIR).join("library.db");
    let mut connection = Connection::open(&db_path)?;
    let recovery_copy =
        quarantine_current_database(root, &connection, now)?.map(|path| path.display().to_string());
    let version_before = user_version(&connection).unwrap_or(0);
    restore_from_file(&mut connection, &backup_path)?;
    let version_after = user_version(&connection)?;
    tracing::info!(root = %root.display(), backup_id, "已从备份恢复库（外部路径）");
    Ok(RestoreOutcome {
        source: backup_path.display().to_string(),
        recovery_copy,
        version_before,
        version_after,
    })
}
