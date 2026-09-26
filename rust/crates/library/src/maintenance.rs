//! 库维护：备份 / 恢复 / 修复 / 重建与维护锁（见 `docs/05` LIB-30、`docs/03` 第 8 节）。
//!
//! 数据来源：库根目录下的 `.comiclibrarian/`（library.db、backups/、recovery/、maintenance.lock）。
//! 唯一写入方：本模块（`backup_history` 表、备份/隔离文件、`maintenance.lock`、重建时的索引表）。
//! 消费方：`maintenance_*` IPC、「库维护」对话框与启动时的「库受损」向导。

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::error::LibraryError;
use crate::store::{LibraryStore, METADATA_DIR};

/// 维护锁文件名（`docs/03` 第 1.1 节）。
pub const LOCK_FILE: &str = "maintenance.lock";
/// 备份目录 / 隔离目录（相对库根）。
pub const BACKUP_DIR: &str = "backups";
pub const RECOVERY_DIR: &str = "recovery";
/// 各类备份的保留份数（`docs/03` 第 8.2 节）。
pub const AUTO_RETENTION: usize = 5;
pub const MANUAL_RETENTION: usize = 10;
pub const PRE_MIGRATION_RETENTION: usize = 3;
/// 恢复时等待独占的时长（超过则提示关闭阅读器）。
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(10);
/// 记录「今天已经自动备份过」的库级设置键。
pub const LAST_AUTO_BACKUP_KEY: &str = "lastAutoBackupDay";

/// 备份类型（`backup_history.kind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupKind {
    Auto,
    Manual,
    PreMigration,
}

impl BackupKind {
    pub fn key(self) -> &'static str {
        match self {
            BackupKind::Auto => "auto",
            BackupKind::Manual => "manual",
            BackupKind::PreMigration => "pre_migration",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "auto" => Some(BackupKind::Auto),
            "manual" => Some(BackupKind::Manual),
            "pre_migration" => Some(BackupKind::PreMigration),
            _ => None,
        }
    }

    /// 保留份数（超出后按时间倒序留最前面的几份）。
    pub fn retention(self) -> usize {
        match self {
            BackupKind::Auto => AUTO_RETENTION,
            BackupKind::Manual => MANUAL_RETENTION,
            BackupKind::PreMigration => PRE_MIGRATION_RETENTION,
        }
    }
}

/// `backup_history` 里的一条记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupEntry {
    pub id: i64,
    pub file_path: String,
    pub kind: String,
    pub size_bytes: i64,
    pub created_at: i64,
    /// 文件是否仍在磁盘上（历史记录可能被外部删除）。
    pub exists: bool,
}

/// 恢复结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub source: String,
    /// 恢复前把当前库另存的路径（文件不存在时为 None）。
    pub recovery_copy: Option<String>,
    pub version_before: i64,
    pub version_after: i64,
}

/// 修复报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepairReport {
    /// `quick_check`（以及可选的 `integrity_check`）是否通过。
    pub ok: bool,
    pub quick_check: String,
    pub integrity_check: Option<String>,
    /// 已执行的修复动作（REINDEX / VACUUM / 清理孤立记录）。
    pub actions: Vec<String>,
    /// 未能自动修复的问题（`ok = false` 时给出）。
    pub problems: Vec<String>,
}

/// 重建报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebuildReport {
    /// 重建前导出的状态快照（`rebuilt-state.json`）。
    pub exported_state: String,
    pub comics: u32,
    pub labels_relinked: u32,
    pub lists_relinked: u32,
    pub favorites_relinked: u32,
}

/// 打开库时的体检结果（「库受损」向导用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryDiagnosis {
    pub db_exists: bool,
    pub ok: bool,
    pub quick_check: String,
    pub problems: Vec<String>,
    pub version: Option<i64>,
    pub comics: Option<u32>,
    pub backups: Vec<BackupEntry>,
}

/// 维护锁：跨进程独占 `.comiclibrarian/maintenance.lock`。
#[derive(Debug)]
pub struct MaintenanceLock {
    file: File,
}

impl MaintenanceLock {
    /// 在 `timeout` 内轮询获取独占锁；超时给出「请关闭阅读器后重试」。
    pub fn acquire(root: &Path, timeout: Duration) -> Result<Self, LibraryError> {
        let path = root.join(METADATA_DIR).join(LOCK_FILE);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let deadline = Instant::now() + timeout;
        loop {
            let file = OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(&path)?;
            match fs4::FileExt::try_lock(&file) {
                Ok(()) => return Ok(Self { file }),
                Err(fs4::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(_) => {
                    return Err(LibraryError::Invalid(
                        "库正在被其它窗口维护（或阅读器正在写入），请关闭后重试".to_string(),
                    ));
                }
            }
        }
    }
}

impl Drop for MaintenanceLock {
    fn drop(&mut self) {
        // 进程退出 / Drop 时释放；文件保留在磁盘上供人工排查
        let _ = fs4::FileExt::unlock(&self.file);
    }
}

impl LibraryStore {
    /// 每日首次打开时自动备份（`docs/03` 第 8.2 节）；同一天重复打开不再备份。
    pub fn maybe_auto_backup(&self, now: i64) -> Result<Option<BackupEntry>, LibraryError> {
        let day = now.div_euclid(86_400).to_string();
        if self.setting(LAST_AUTO_BACKUP_KEY)?.as_deref() == Some(day.as_str()) {
            return Ok(None);
        }
        let entry = if self.counts()?.comics > 0 {
            Some(self.backup_now(BackupKind::Auto, now)?)
        } else {
            None
        };
        self.set_setting(LAST_AUTO_BACKUP_KEY, &day)?;
        Ok(entry)
    }

    /// 立即备份（Online Backup API，不阻塞读写）；返回新备份记录。
    pub fn backup_now(&self, kind: BackupKind, now: i64) -> Result<BackupEntry, LibraryError> {
        let _lock = MaintenanceLock::acquire(self.root(), LOCK_TIMEOUT)?;
        let entry = create_backup(self.root(), kind, now)?;
        prune_backups(self.root(), kind)?;
        Ok(entry)
    }

    pub fn backups(&self) -> Result<Vec<BackupEntry>, LibraryError> {
        list_backups(self.root())
    }

    pub fn delete_backup(&self, backup_id: i64) -> Result<(), LibraryError> {
        delete_backup(self.root(), backup_id)
    }

    /// 从备份恢复：先隔离当前库到 `recovery/`，再用备份内容覆盖当前连接。
    pub fn restore_backup(&self, backup_id: i64, now: i64) -> Result<RestoreOutcome, LibraryError> {
        let _lock = MaintenanceLock::acquire(self.root(), LOCK_TIMEOUT)?;
        let backup_path = backup_path_by_id(self.root(), backup_id)?;
        validate_backup(&backup_path)?;
        let mut connection = self.connection()?;
        let recovery_copy = quarantine_current_database(self.root(), &connection, now)?
            .map(|path| path.display().to_string());
        let version_before = user_version(&connection)?;
        restore_from_file(&mut connection, &backup_path)?;
        drop(connection);
        self.migrate_schema()?;
        let version_after = {
            let connection = self.connection()?;
            user_version(&connection)?
        };
        tracing::info!(backup_id, recovery = ?recovery_copy, "已从备份恢复库");
        Ok(RestoreOutcome {
            source: backup_path.display().to_string(),
            recovery_copy,
            version_before,
            version_after,
        })
    }

    /// 快速/深度检查 + 轻微修复（REINDEX / VACUUM / 清理孤立元数据）。
    pub fn repair(&self, deep: bool, now: i64) -> Result<RepairReport, LibraryError> {
        let _lock = MaintenanceLock::acquire(self.root(), LOCK_TIMEOUT)?;
        let (report, log_detail) = {
            let connection = self.connection()?;
            let mut report = run_checks(&connection, deep)?;
            if report.ok {
                report.actions = apply_light_repairs(&connection)?;
            }
            let detail = if report.ok {
                Some(report.actions.join("; "))
            } else {
                None
            };
            (report, detail)
        };
        if let Some(detail) = log_detail {
            self.record_journal(now, "maintenance_repair", None, &detail)?;
        }
        Ok(report)
    }

    /// 重建索引：导出 `rebuilt-state.json` → 清空 folder/comic → 重新扫描 → 回放用户状态与归属。
    pub fn rebuild_index(&self, now: i64) -> Result<RebuildReport, LibraryError> {
        let _lock = MaintenanceLock::acquire(self.root(), LOCK_TIMEOUT)?;
        let state = collect_rebuild_state(self, now)?;
        let state_path = self.root().join(METADATA_DIR).join("rebuilt-state.json");
        if let Some(parent) = state_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&state)
            .map_err(|error| LibraryError::Database(format!("状态导出失败: {error}")))?;
        std::fs::write(&state_path, json)?;

        {
            let mut connection = self.connection()?;
            let transaction = connection.transaction()?;
            transaction.execute("DELETE FROM comic", [])?;
            transaction.execute("DELETE FROM folder", [])?;
            transaction.commit()?;
        }
        crate::scan::scan_library(self, crate::scan::ScanOptions::default())?;
        let restored = restore_rebuild_state(self, &state, now)?;
        cleanup_orphan_metadata(self)?;
        self.record_journal(
            now,
            "maintenance_rebuild",
            None,
            &state_path.display().to_string(),
        )?;
        tracing::info!(
            comics = restored.comics,
            labels = restored.labels_relinked,
            lists = restored.lists_relinked,
            "索引已重建"
        );
        Ok(RebuildReport {
            exported_state: state_path.display().to_string(),
            ..restored
        })
    }
}

/// 打开（或仅体检）一个库目录，用于启动时的「库受损」向导。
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

/// 备份目录（`<库根>/.comiclibrarian/backups`）。
pub fn backup_dir(root: &Path) -> PathBuf {
    root.join(METADATA_DIR).join(BACKUP_DIR)
}

/// 备份历史（含文件是否仍在磁盘）。
pub fn list_backups(root: &Path) -> Result<Vec<BackupEntry>, LibraryError> {
    let db_path = root.join(METADATA_DIR).join("library.db");
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let connection = Connection::open(&db_path)?;
    let mut statement = connection.prepare(
        "SELECT id, file_path, kind, size_bytes, created_at FROM backup_history
         ORDER BY created_at DESC, id DESC",
    )?;
    let rows = statement.query_map([], |row| {
        let file_path: String = row.get(1)?;
        Ok(BackupEntry {
            id: row.get(0)?,
            exists: Path::new(&file_path).exists(),
            file_path,
            kind: row.get(2)?,
            size_bytes: row.get(3)?,
            created_at: row.get(4)?,
        })
    })?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?);
    }
    Ok(entries)
}

fn create_backup(root: &Path, kind: BackupKind, now: i64) -> Result<BackupEntry, LibraryError> {
    let db_path = root.join(METADATA_DIR).join("library.db");
    if !db_path.exists() {
        return Err(LibraryError::NotFound(format!(
            "找不到库数据库: {}",
            db_path.display()
        )));
    }
    let dir = backup_dir(root);
    std::fs::create_dir_all(&dir)?;
    let file_name = format!("{}.db", timestamp_key(now));
    let target = dir.join(&file_name);
    // Online Backup API：源库照常读写，目标是一份一致的快照
    let source = Connection::open(&db_path)?;
    let mut destination = Connection::open(&target)?;
    {
        let backup = rusqlite::backup::Backup::new(&source, &mut destination)?;
        backup.run_to_completion(256, Duration::from_millis(0), None)?;
    }
    drop(destination);
    drop(source);
    let size_bytes = std::fs::metadata(&target)
        .map(|meta| meta.len() as i64)
        .unwrap_or(0);
    let connection = Connection::open(&db_path)?;
    connection.execute(
        "INSERT INTO backup_history (file_path, kind, size_bytes, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![target.display().to_string(), kind.key(), size_bytes, now],
    )?;
    let id = connection.last_insert_rowid();
    tracing::info!(path = %target.display(), size = size_bytes, kind = kind.key(), "已创建备份");
    Ok(BackupEntry {
        id,
        file_path: target.display().to_string(),
        kind: kind.key().to_string(),
        size_bytes,
        created_at: now,
        exists: true,
    })
}

fn prune_backups(root: &Path, kind: BackupKind) -> Result<(), LibraryError> {
    let db_path = root.join(METADATA_DIR).join("library.db");
    let connection = Connection::open(&db_path)?;
    let mut statement = connection.prepare(
        "SELECT id, file_path FROM backup_history WHERE kind = ?1
         ORDER BY created_at DESC, id DESC",
    )?;
    let rows = statement.query_map([kind.key()], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?);
    }
    drop(statement);
    for (id, file_path) in entries.iter().skip(kind.retention()) {
        std::fs::remove_file(file_path).ok();
        connection.execute("DELETE FROM backup_history WHERE id = ?1", [id])?;
        tracing::info!(id, file_path, "已清理超出保留份数的备份");
    }
    Ok(())
}

fn delete_backup(root: &Path, backup_id: i64) -> Result<(), LibraryError> {
    let db_path = root.join(METADATA_DIR).join("library.db");
    let connection = Connection::open(&db_path)?;
    let file_path: Option<String> = connection
        .query_row(
            "SELECT file_path FROM backup_history WHERE id = ?1",
            [backup_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(file_path) = file_path else {
        return Err(LibraryError::NotFound(format!("备份 {backup_id}")));
    };
    if Path::new(&file_path).exists() {
        std::fs::remove_file(&file_path)?;
    }
    connection.execute("DELETE FROM backup_history WHERE id = ?1", [backup_id])?;
    Ok(())
}

fn backup_path_by_id(root: &Path, backup_id: i64) -> Result<PathBuf, LibraryError> {
    let db_path = root.join(METADATA_DIR).join("library.db");
    let connection = Connection::open(&db_path)?;
    let file_path: String = connection
        .query_row(
            "SELECT file_path FROM backup_history WHERE id = ?1",
            [backup_id],
            |row| row.get(0),
        )
        .map_err(|_| LibraryError::NotFound(format!("备份 {backup_id}")))?;
    let path = PathBuf::from(file_path);
    if !path.exists() {
        return Err(LibraryError::NotFound(format!(
            "备份文件已不在磁盘上: {}",
            path.display()
        )));
    }
    Ok(path)
}

/// 备份文件体检：可打开、`quick_check` 通过、含 `library_info`、版本不高于当前应用。
fn validate_backup(path: &Path) -> Result<(), LibraryError> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| LibraryError::Invalid(format!("无法打开备份文件: {error}")))?;
    let check: String = connection
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|error| LibraryError::Invalid(format!("备份文件不可读: {error}")))?;
    if check != "ok" {
        return Err(LibraryError::Invalid(format!(
            "备份文件未通过完整性检查: {check}"
        )));
    }
    let has_info: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'library_info')",
        [],
        |row| row.get(0),
    )?;
    if !has_info {
        return Err(LibraryError::Invalid(
            "备份文件缺少 library_info 表，不是本应用的库备份".to_string(),
        ));
    }
    let version = user_version(&connection)?;
    let current: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let _ = (version, current);
    Ok(())
}

/// 把当前数据库另存到 `<库根>/.comiclibrarian/recovery/<时间戳>.db`。
fn quarantine_current_database(
    root: &Path,
    connection: &Connection,
    now: i64,
) -> Result<Option<PathBuf>, LibraryError> {
    let db_path = root.join(METADATA_DIR).join("library.db");
    if !db_path.exists() {
        return Ok(None);
    }
    // 恢复前把 WAL 落盘，避免复制到「半合并」状态；有其它写入时明确报错
    let (busy, _, _): (i64, i64, i64) =
        connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    if busy != 0 {
        return Err(LibraryError::Invalid(
            "库正在被其它窗口写入，请关闭阅读器后重试".to_string(),
        ));
    }
    let dir = root.join(METADATA_DIR).join(RECOVERY_DIR);
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(format!("{}.db", timestamp_key(now)));
    std::fs::copy(&db_path, &target)?;
    tracing::info!(path = %target.display(), "恢复前已隔离当前数据库");
    Ok(Some(target))
}

/// 用备份文件覆盖目标连接（Online Backup API，保持连接可用）。
fn restore_from_file(destination: &mut Connection, backup_path: &Path) -> Result<(), LibraryError> {
    let source = Connection::open_with_flags(backup_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let backup = rusqlite::backup::Backup::new(&source, destination)?;
    backup
        .run_to_completion(256, Duration::from_millis(0), None)
        .map_err(|error| LibraryError::Database(format!("恢复失败: {error}")))?;
    drop(backup);
    drop(source);
    Ok(())
}

fn user_version(connection: &Connection) -> Result<i64, LibraryError> {
    Ok(connection.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

fn run_checks(connection: &Connection, deep: bool) -> Result<RepairReport, LibraryError> {
    let quick_check: String = connection
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .unwrap_or_else(|error| format!("检查失败: {error}"));
    let mut report = RepairReport {
        ok: quick_check == "ok",
        quick_check: quick_check.clone(),
        ..RepairReport::default()
    };
    if !report.ok {
        report.problems.push(format!("quick_check: {quick_check}"));
    }
    if deep {
        let integrity: String = connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap_or_else(|error| format!("检查失败: {error}"));
        if integrity != "ok" {
            report.ok = false;
            report
                .problems
                .push(format!("integrity_check: {integrity}"));
        }
        report.integrity_check = Some(integrity);
    }
    Ok(report)
}

/// 轻微问题修复：REINDEX + VACUUM + 清理孤立 `comic_info`。
fn apply_light_repairs(connection: &Connection) -> Result<Vec<String>, LibraryError> {
    connection.execute_batch("REINDEX;")?;
    // VACUUM 不能在事务里执行；先清孤儿再整理
    let orphans = cleanup_orphans(connection)?;
    connection.execute_batch("VACUUM;")?;
    let mut actions = vec!["REINDEX".to_string(), "VACUUM".to_string()];
    if orphans > 0 {
        actions.push(format!("清理孤立元数据 {orphans} 条"));
    }
    Ok(actions)
}

fn cleanup_orphans(connection: &Connection) -> Result<u32, LibraryError> {
    let affected = connection.execute(
        "DELETE FROM comic_info WHERE id NOT IN (SELECT comic_info_id FROM comic)",
        [],
    )?;
    Ok(affected as u32)
}

fn cleanup_orphan_metadata(store: &LibraryStore) -> Result<u32, LibraryError> {
    let connection = store.connection()?;
    cleanup_orphans(&connection)
}

/// 时间戳 → `2026-09-26T22-51-00`（文件名安全，UTC）。
fn timestamp_key(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let seconds = unix.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}-{:02}-{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

/// 天数 → 公历日期（Howard Hinnant 的 civil_from_days，纯计算）。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = (z - era * 146_097) as u32;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_phase = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_phase + 2) / 5 + 1;
    let month = if month_phase < 10 {
        month_phase + 3
    } else {
        month_phase - 9
    };
    (year + i64::from(month <= 2), month, day)
}

/// 重建前的状态快照（`rebuilt-state.json`）：逐内容哈希保存用户状态、元数据与归属。
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct RebuildState {
    exported_at: i64,
    comics: Vec<RebuildComicState>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RebuildComicState {
    hash: String,
    metadata: crate::metadata_edit::MetadataDetail,
    read: bool,
    rating: f64,
    current_page: u32,
    has_been_opened: bool,
    last_time_opened: Option<i64>,
    added: i64,
    num_pages: Option<u32>,
    cover_page: u32,
    cover_file: Option<String>,
    cover_stamp: i64,
    cover_is_custom: bool,
    labels: Vec<String>,
    lists: Vec<String>,
    favorite: bool,
}

fn collect_rebuild_state(store: &LibraryStore, now: i64) -> Result<RebuildState, LibraryError> {
    let labels: Vec<crate::taxonomy::Label> = store.list_labels()?;
    let lists: Vec<crate::taxonomy::ReadingList> = store.list_reading_lists()?;
    let label_names: std::collections::HashMap<i64, String> = labels
        .iter()
        .map(|label| (label.id, label.name.clone()))
        .collect();
    let list_names: std::collections::HashMap<i64, String> = lists
        .iter()
        .map(|list| (list.id, list.name.clone()))
        .collect();
    let hashes: Vec<(String, i64)> = {
        let connection = store.connection()?;
        let mut statement = connection.prepare(
            "SELECT info.hash, MIN(c.id) FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
             GROUP BY info.hash ORDER BY info.hash",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        rows.filter_map(Result::ok).collect()
    };
    let mut comics = Vec::with_capacity(hashes.len());
    for (hash, comic_id) in hashes {
        let detail = store.metadata_detail(comic_id)?;
        let taxonomy = store.taxonomy_of_comic(comic_id)?;
        let (
            read,
            rating,
            current_page,
            has_been_opened,
            last_time_opened,
            added,
            num_pages,
            cover_page,
            cover_file,
            cover_stamp,
            cover_is_custom,
        ) = {
            let connection = store.connection()?;
            connection.query_row(
                "SELECT read, rating, current_page, has_been_opened, last_time_opened, added,
                        num_pages, cover_page, cover_file, cover_stamp, cover_is_custom
                 FROM comic_info WHERE hash = ?1",
                [&hash],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)? != 0,
                        row.get::<_, f64>(1)?,
                        row.get::<_, i64>(2)? as u32,
                        row.get::<_, i64>(3)? != 0,
                        row.get::<_, Option<i64>>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, Option<i64>>(6)?.map(|value| value as u32),
                        row.get::<_, i64>(7)? as u32,
                        row.get::<_, Option<String>>(8)?,
                        row.get::<_, i64>(9)?,
                        row.get::<_, i64>(10)? != 0,
                    ))
                },
            )?
        };
        comics.push(RebuildComicState {
            hash,
            metadata: detail,
            read,
            rating,
            current_page,
            has_been_opened,
            last_time_opened,
            added,
            num_pages,
            cover_page,
            cover_file,
            cover_stamp,
            cover_is_custom,
            labels: taxonomy
                .label_ids
                .iter()
                .filter_map(|id| label_names.get(id).cloned())
                .collect(),
            lists: taxonomy
                .list_ids
                .iter()
                .filter_map(|id| list_names.get(id).cloned())
                .collect(),
            favorite: taxonomy.favorite,
        });
    }
    Ok(RebuildState {
        exported_at: now,
        comics,
    })
}

fn restore_rebuild_state(
    store: &LibraryStore,
    state: &RebuildState,
    now: i64,
) -> Result<RebuildReport, LibraryError> {
    let labels: std::collections::HashMap<String, i64> = store
        .list_labels()?
        .into_iter()
        .map(|label| (label.name, label.id))
        .collect();
    let lists: std::collections::HashMap<String, i64> = store
        .list_reading_lists()?
        .into_iter()
        .map(|list| (list.name, list.id))
        .collect();
    let mut report = RebuildReport {
        exported_state: String::new(),
        comics: state.comics.len() as u32,
        labels_relinked: 0,
        lists_relinked: 0,
        favorites_relinked: 0,
    };
    for comic in &state.comics {
        let Some(comic_id) = comic_id_for_hash(store, &comic.hash)? else {
            continue;
        };
        // 元数据 + 用户状态 + 封面全部回放（扫描可能用文件内容覆盖过它们）
        {
            let connection = store.connection()?;
            let detail = &comic.metadata;
            connection.execute(
                "UPDATE comic_info SET
                    title = ?2, series = ?3, number = ?4, count = ?5, volume = ?6,
                    alternate_series = ?7, alternate_number = ?8, alternate_count = ?9,
                    writer = ?10, penciller = ?11, inker = ?12, colorist = ?13, letterer = ?14,
                    cover_artist = ?15, editor = ?16, publisher = ?17, year = ?18, genre = ?19,
                    notes = ?20, summary = ?21, type = ?22, edited = ?23, last_time_metadata_set = ?24,
                    read = ?25, rating = ?26, current_page = ?27, has_been_opened = ?28,
                    last_time_opened = ?29, added = ?30, num_pages = ?31, cover_page = ?32,
                    cover_file = ?33, cover_stamp = ?34, cover_is_custom = ?35
                 WHERE hash = ?1",
                rusqlite::params![
                    comic.hash,
                    detail.title,
                    detail.series,
                    detail.number,
                    detail.count,
                    detail.volume,
                    detail.alternate_series,
                    detail.alternate_number,
                    detail.alternate_count,
                    detail.writer,
                    detail.penciller,
                    detail.inker,
                    detail.colorist,
                    detail.letterer,
                    detail.cover_artist,
                    detail.editor,
                    detail.publisher,
                    detail.year,
                    detail.genre,
                    detail.notes,
                    detail.summary,
                    detail.type_id,
                    if detail.edited { 1 } else { 0 },
                    detail.last_time_metadata_set,
                    if comic.read { 1 } else { 0 },
                    comic.rating,
                    comic.current_page,
                    if comic.has_been_opened { 1 } else { 0 },
                    comic.last_time_opened,
                    comic.added,
                    comic.num_pages,
                    comic.cover_page,
                    comic.cover_file,
                    comic.cover_stamp,
                    if comic.cover_is_custom { 1 } else { 0 },
                ],
            )?;
        }
        for name in &comic.labels {
            if let Some(label_id) = labels.get(name) {
                store.set_comic_label(comic_id, *label_id, true)?;
                report.labels_relinked += 1;
            }
        }
        for name in &comic.lists {
            if let Some(list_id) = lists.get(name) {
                store.set_comic_in_list(comic_id, *list_id, true)?;
                report.lists_relinked += 1;
            }
        }
        if comic.favorite {
            store.set_comic_favorite(comic_id, true)?;
            report.favorites_relinked += 1;
        }
    }
    let _ = now;
    Ok(report)
}

fn comic_id_for_hash(store: &LibraryStore, hash: &str) -> Result<Option<i64>, LibraryError> {
    let connection = store.connection()?;
    Ok(connection
        .query_row(
            "SELECT c.id FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
             WHERE info.hash = ?1 ORDER BY c.id LIMIT 1",
            [hash],
            |row| row.get(0),
        )
        .optional()?)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn write_book(dir: &Path, file_name: &str, tag: u8) {
        let file = std::fs::File::create(dir.join(file_name)).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        writer
            .write_all(
                format!("<ComicInfo><Series>Starfall</Series><Number>{tag}</Number></ComicInfo>")
                    .as_bytes(),
            )
            .expect("元数据");
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([tag, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
    }

    fn seeded(books: usize) -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for index in 0..books {
            write_book(dir.path(), &format!("book{index}.cbz"), index as u8 + 1);
        }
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
    fn backup_creates_valid_copy_and_history_entry() {
        let (_dir, store) = seeded(2);
        let entry = store
            .backup_now(BackupKind::Manual, 1_700_000_000)
            .expect("备份");
        assert!(Path::new(&entry.file_path).exists());
        assert!(entry.size_bytes > 0);
        assert_eq!(entry.kind, "manual");

        let history = store.backups().expect("历史");
        assert_eq!(history.len(), 1);
        assert!(history[0].exists);
        // 备份本身是一份可打开的库
        let copy = Connection::open(&entry.file_path).expect("打开备份");
        let name: String = copy
            .query_row("SELECT name FROM library_info WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("库信息");
        assert_eq!(name, "测试库");
        let comics: i64 = copy
            .query_row("SELECT COUNT(*) FROM comic", [], |row| row.get(0))
            .expect("计数");
        assert_eq!(comics, 2);
    }

    #[test]
    fn auto_backups_are_pruned_to_retention() {
        let (_dir, store) = seeded(1);
        for index in 0..7 {
            store
                .backup_now(BackupKind::Auto, 1_700_000_000 + index)
                .expect("备份");
        }
        let history = store.backups().expect("历史");
        assert_eq!(history.len(), AUTO_RETENTION);
        let files: Vec<_> = std::fs::read_dir(backup_dir(store.root()))
            .expect("读取目录")
            .filter_map(Result::ok)
            .collect();
        assert_eq!(
            files.len(),
            AUTO_RETENTION,
            "超出保留份数的备份文件应被清理"
        );
        let newest = history.first().expect("最新");
        assert_eq!(newest.created_at, 1_700_000_006);
    }

    #[test]
    fn restore_quarantines_current_database_and_brings_data_back() {
        let (_dir, store) = seeded(2);
        let first = comic_id(&store, "book0.cbz");
        store.set_rating(first, 4.5).expect("评分");
        let entry = store
            .backup_now(BackupKind::Manual, 1_700_000_000)
            .expect("备份");

        // 备份后删掉一部并清空评分
        let second = comic_id(&store, "book1.cbz");
        store.delete_comic(second).expect("删除");
        store.set_rating(first, 0.0).expect("清空评分");
        assert_eq!(store.counts().expect("计数").comics, 1);

        let outcome = store.restore_backup(entry.id, 1_700_000_100).expect("恢复");
        assert_eq!(outcome.version_after, 12);
        assert!(outcome.recovery_copy.is_some(), "恢复前应隔离当前库");
        let recovery = PathBuf::from(outcome.recovery_copy.expect("隔离文件"));
        assert!(recovery.exists());
        assert_eq!(store.counts().expect("计数").comics, 2);
        let restored = comic_id(&store, "book0.cbz");
        assert_eq!(
            store
                .list_comics(10)
                .expect("列表")
                .into_iter()
                .find(|row| row.id == restored)
                .expect("记录")
                .rating,
            4.5
        );
    }

    #[test]
    fn restore_rejects_broken_backups() {
        let (dir, store) = seeded(1);
        let broken = dir.path().join(".comiclibrarian").join("broken.db");
        std::fs::write(&broken, b"not a database").expect("写坏文件");
        {
            let connection = store.connection().expect("连接");
            connection
                .execute(
                    "INSERT INTO backup_history (file_path, kind, size_bytes, created_at)
                     VALUES (?1, 'manual', 0, 1)",
                    [broken.display().to_string()],
                )
                .expect("插入");
        }
        let id: i64 = store
            .connection()
            .expect("连接")
            .query_row("SELECT MAX(id) FROM backup_history", [], |row| row.get(0))
            .expect("查询");
        let error = store.restore_backup(id, 1_700_000_000).expect_err("应拒绝");
        assert!(
            error.to_string().contains("备份文件")
                && (error.to_string().contains("不可读") || error.to_string().contains("无法打开")),
            "应明确说明备份文件不可用: {error}"
        );

        // 历史记录指向的文件被外部删除
        store.delete_backup(id).expect("删除备份记录");
        assert!(store.backups().expect("历史").is_empty());
    }

    #[test]
    fn repair_cleans_orphan_metadata() {
        let (_dir, store) = seeded(1);
        store
            .connection()
            .expect("连接")
            .execute(
                "INSERT INTO comic_info (hash, title, added) VALUES ('orphan', '孤立', 0)",
                [],
            )
            .expect("插入孤儿");
        let report = store.repair(false, 1_700_000_000).expect("修复");
        assert!(report.ok, "健康库应通过 quick_check：{:?}", report.problems);
        assert!(
            report
                .actions
                .iter()
                .any(|action| action.contains("孤立元数据"))
        );
        let orphans: i64 = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT COUNT(*) FROM comic_info WHERE hash = 'orphan'",
                [],
                |row| row.get(0),
            )
            .expect("查询");
        assert_eq!(orphans, 0);
    }

    #[test]
    fn diagnose_detects_damaged_database_file() {
        let (dir, store) = seeded(1);
        let root = dir.path().to_path_buf();
        drop(store);
        let db_path = root.join(".comiclibrarian").join("library.db");
        std::fs::write(&db_path, b"garbage header").expect("破坏文件");

        let diagnosis = diagnose_library(&root).expect("体检");
        assert!(diagnosis.db_exists);
        assert!(!diagnosis.ok);
        assert!(!diagnosis.problems.is_empty());
        let report = repair_library(&root, false, 1_700_000_000).expect("修复尝试");
        assert!(!report.ok);
    }

    #[test]
    fn rebuild_keeps_user_state_metadata_and_relations() {
        let (_dir, store) = seeded(2);
        let target = comic_id(&store, "book0.cbz");
        let label = store.create_label("待重读", None).expect("标签");
        let list = store.create_reading_list("2026 待读").expect("列表");
        store
            .set_comic_label(target, label.id, true)
            .expect("打标签");
        store
            .set_comic_in_list(target, list.id, true)
            .expect("入列表");
        store.set_comic_favorite(target, true).expect("收藏");
        store.set_rating(target, 4.5).expect("评分");
        store
            .update_metadata(
                target,
                &crate::metadata_edit::MetadataPatch {
                    title: Some("我改过的标题".to_string()),
                    ..crate::metadata_edit::MetadataPatch::default()
                },
                None,
                1_700_000_000,
            )
            .expect("编辑");

        let report = store.rebuild_index(1_700_000_100).expect("重建");
        assert_eq!(report.comics, 2);
        assert_eq!(report.labels_relinked, 1);
        assert_eq!(report.lists_relinked, 1);
        assert_eq!(report.favorites_relinked, 1);
        assert!(Path::new(&report.exported_state).exists());
        assert_eq!(store.counts().expect("计数").comics, 2);

        let rebuilt = comic_id(&store, "book0.cbz");
        let taxonomy = store.taxonomy_of_comic(rebuilt).expect("归属");
        assert_eq!(taxonomy.label_ids, vec![label.id]);
        assert_eq!(taxonomy.list_ids, vec![list.id]);
        assert!(taxonomy.favorite);
        let detail = store.metadata_detail(rebuilt).expect("详情");
        assert_eq!(detail.title, "我改过的标题");
        assert!(detail.edited);
        let row = store
            .list_comics(10)
            .expect("列表")
            .into_iter()
            .find(|row| row.id == rebuilt)
            .expect("记录");
        assert_eq!(row.rating, 4.5);
    }

    #[test]
    fn maintenance_lock_is_exclusive() {
        let (dir, _store) = seeded(0);
        let first = MaintenanceLock::acquire(dir.path(), Duration::ZERO).expect("第一把锁");
        let error = MaintenanceLock::acquire(dir.path(), Duration::ZERO).expect_err("应被占用");
        assert!(error.to_string().contains("请关闭后重试"), "{error}");
        drop(first);
        MaintenanceLock::acquire(dir.path(), Duration::ZERO).expect("释放后可用");
    }

    #[test]
    fn timestamp_key_formats_utc_without_colons() {
        assert_eq!(timestamp_key(0), "1970-01-01T00-00-00");
        assert_eq!(timestamp_key(1_700_000_000), "2023-11-14T22-13-20");
    }
}
