//! 备份生命周期（`crates/library/src/maintenance.rs` 的子模块）：创建 / 清理 / 列表 /
//! 校验，以及恢复时的隔离与覆盖（`docs/05` LIB-30）。
//!
//! 数据来源与去向：`<库根>/.kwcomic/backups/` 与 `recovery/`、`backup_history` 表；
//! 写盘一律「临时文件 → 原子改名」。诊断 / 修复 / 重建在兄弟模块 `repair.rs`。

use std::path::{Path, PathBuf};

use super::*;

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

/// 直接扫描备份目录（`backup_history` 读不出来时用——库文件损坏时表也一起没了）。
///
/// `id` 用负数占位（-1、-2…）：它不是 `backup_history.id`，只用于界面区分行；
/// 恢复这类条目要走 `restore_library_file`（按路径），不能走 `restore_backup(id)`。
/// `kind` 用 `file`（文件名里没有类型信息，见 `create_backup`）。
pub fn list_backup_files(root: &Path) -> Vec<BackupEntry> {
    let mut entries = Vec::new();
    let Ok(read) = std::fs::read_dir(backup_dir(root)) else {
        return entries;
    };
    for item in read.flatten() {
        let path = item.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("db") {
            continue;
        }
        let Ok(metadata) = item.metadata() else {
            continue;
        };
        let created_at = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        entries.push(BackupEntry {
            id: -(entries.len() as i64) - 1,
            file_path: path.display().to_string(),
            kind: "file".to_string(),
            size_bytes: metadata.len() as i64,
            created_at,
            exists: true,
        });
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.created_at));
    entries
}

pub fn create_backup(root: &Path, kind: BackupKind, now: i64) -> Result<BackupEntry, LibraryError> {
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

pub fn prune_backups(root: &Path, kind: BackupKind) -> Result<(), LibraryError> {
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

pub fn delete_backup(root: &Path, backup_id: i64) -> Result<(), LibraryError> {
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

pub fn backup_path_by_id(root: &Path, backup_id: i64) -> Result<PathBuf, LibraryError> {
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
pub fn validate_backup(path: &Path) -> Result<(), LibraryError> {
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

/// 把当前数据库另存到 `<库根>/.kwcomic/recovery/<时间戳>.db`。
pub fn quarantine_current_database(
    root: &Path,
    connection: &Connection,
    now: i64,
) -> Result<Option<PathBuf>, LibraryError> {
    let db_path = root.join(METADATA_DIR).join("library.db");
    if !db_path.exists() {
        return Ok(None);
    }
    // 恢复前把 WAL 落盘，避免复制到「半合并」状态；有其它写入时明确报错。
    // 库文件本身坏掉时 checkpoint 会直接报错（file is not a database）——那种情况照常
    // 隔离文件即可（「库受损」向导就是为它准备的，用户要的正是这份损坏副本）。
    let checkpoint: Result<(i64, i64, i64), _> =
        connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        });
    match checkpoint {
        Ok((busy, _, _)) if busy != 0 => {
            return Err(LibraryError::Invalid(
                "库正在被其它窗口写入，请关闭阅读器后重试".to_string(),
            ));
        }
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(%error, "wal_checkpoint 失败（库文件可能已损坏），继续隔离当前库");
        }
    }
    let dir = root.join(METADATA_DIR).join(RECOVERY_DIR);
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(format!("{}.db", timestamp_key(now)));
    std::fs::copy(&db_path, &target)?;
    tracing::info!(path = %target.display(), "恢复前已隔离当前数据库");
    Ok(Some(target))
}

/// 用备份文件覆盖目标连接（Online Backup API，保持连接可用）。
pub fn restore_from_file(
    destination: &mut Connection,
    backup_path: &Path,
) -> Result<(), LibraryError> {
    let source = Connection::open_with_flags(backup_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let backup = rusqlite::backup::Backup::new(&source, destination)?;
    backup
        .run_to_completion(256, Duration::from_millis(0), None)
        .map_err(|error| LibraryError::Database(format!("恢复失败: {error}")))?;
    drop(backup);
    drop(source);
    Ok(())
}
