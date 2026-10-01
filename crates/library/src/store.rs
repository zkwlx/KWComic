//! 库的建立、打开与库信息（见 `docs/03` 第 1、2 节）。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::Connection;

use comic_core::clock::Clock;

use crate::error::LibraryError;

/// 库根目录下的元数据目录名。
pub const METADATA_DIR: &str = ".kwcomic";

/// 改名前的库内元数据目录（2026-10-01 从 `.comiclibrarian` 改成 `.kwcomic`）。
pub const LEGACY_METADATA_DIR: &str = ".comiclibrarian";

/// 把改名前的库内元数据目录一次性搬过来（新目录已存在时什么都不做）。
///
/// 库内目录里是库数据库（含封面路径、阅读状态）与封面缓存，直接改名搬家即可继续用；
/// 失败只记日志，让 `open` / `create` 按新目录走（最坏情况是重新扫描建库）。
fn migrate_metadata_dir(root: &Path) -> Result<(), LibraryError> {
    let legacy = root.join(LEGACY_METADATA_DIR);
    let current = root.join(METADATA_DIR);
    if legacy.is_dir() && !current.exists() {
        match std::fs::rename(&legacy, &current) {
            Ok(()) => tracing::info!(
                from = %legacy.display(),
                to = %current.display(),
                "已把库内元数据目录改名到新名字"
            ),
            Err(error) => tracing::warn!(
                from = %legacy.display(),
                to = %current.display(),
                %error,
                "库内元数据目录改名失败（会按新目录重新建库扫描）"
            ),
        }
    }
    Ok(())
}

/// 把文本转成可直接比较的自然序键：数字段左侧补零到 12 位，其它字符原样。
///
/// 与 `comic_archive::natural_sort` 的“数字按数值比较、其余按字符比较”一致；
/// 供 SQL 的 `ORDER BY natural_key(col)` 使用（docs/05 LIB-11 要求两处不出现分歧实现）。
fn natural_key(value: &str) -> String {
    let mut key = String::with_capacity(value.len() + 8);
    let mut digits = String::new();
    for ch in value.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        if !digits.is_empty() {
            key.push_str(&format!("{:0>12}", digits));
            digits.clear();
        }
        key.push(ch.to_ascii_lowercase());
    }
    if !digits.is_empty() {
        key.push_str(&format!("{:0>12}", digits));
    }
    key
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfo {
    pub name: String,
    pub root_path: String,
    pub comic_count: u32,
    pub folder_count: u32,
}

pub struct LibraryStore {
    root: PathBuf,
    connection: Mutex<Connection>,
}

impl std::fmt::Debug for LibraryStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryStore")
            .field("root", &self.root)
            .finish()
    }
}

impl LibraryStore {
    /// 在指定目录建立新库（已存在则直接打开，不覆盖用户数据）。
    pub fn create(root: impl AsRef<Path>, name: &str) -> Result<Self, LibraryError> {
        let root = root.as_ref().to_path_buf();
        if !root.is_dir() {
            return Err(LibraryError::Invalid(format!(
                "目录不存在: {}",
                root.display()
            )));
        }
        migrate_metadata_dir(&root)?;
        let meta = root.join(METADATA_DIR);
        std::fs::create_dir_all(meta.join("cache").join("thumbs"))?;
        let store = Self::open_connection(root.clone())?;
        store.migrate()?;
        let root_path = root.to_string_lossy().to_string();
        let now = comic_core::clock::SystemClock.now_unix();
        {
            let connection = store.connection()?;
            connection.execute(
                "INSERT INTO library_info (id, name, root_path, created_at)
                 VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, root_path = excluded.root_path",
                rusqlite::params![name, root_path, now],
            )?;
        }
        Ok(store)
    }

    /// 打开已有库；没有元数据目录时报 `NotFound`。
    pub fn open(root: impl AsRef<Path>) -> Result<Self, LibraryError> {
        let root = root.as_ref().to_path_buf();
        migrate_metadata_dir(&root)?;
        if !root.join(METADATA_DIR).join("library.db").exists() {
            return Err(LibraryError::NotFound(root.display().to_string()));
        }
        let store = Self::open_connection(root)?;
        store.migrate()?;
        Ok(store)
    }

    fn open_connection(root: PathBuf) -> Result<Self, LibraryError> {
        let meta = root.join(METADATA_DIR);
        std::fs::create_dir_all(&meta)?;
        let connection = Connection::open(meta.join("library.db"))?;
        // SQL 侧自然序：与 `comic_archive::natural_sort` 共用同一比较实现（docs/05 LIB-11）
        connection.create_scalar_function(
            "natural_key",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
            |context| {
                let value = context.get::<String>(0)?;
                Ok(natural_key(&value))
            },
        )?;
        Ok(Self {
            root,
            connection: Mutex::new(connection),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn cover_dir(&self) -> PathBuf {
        self.root.join(METADATA_DIR).join("cache").join("thumbs")
    }

    pub fn connection(&self) -> Result<std::sync::MutexGuard<'_, Connection>, LibraryError> {
        self.connection
            .lock()
            .map_err(|_| LibraryError::Database("库锁失效".to_string()))
    }

    /// 建表（`docs/03` 第 2 节的运行时子集：库信息 / 目录 / 漫画 / 元数据）。
    fn migrate(&self) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS library_info (
                 id         INTEGER PRIMARY KEY CHECK (id = 1),
                 name       TEXT NOT NULL,
                 root_path  TEXT NOT NULL,
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS folder (
                 id        INTEGER PRIMARY KEY,
                 parent_id INTEGER NOT NULL DEFAULT 0,
                 name      TEXT NOT NULL,
                 path      TEXT NOT NULL UNIQUE
             );
             CREATE TABLE IF NOT EXISTS comic_info (
                 id         INTEGER PRIMARY KEY,
                 hash       TEXT NOT NULL UNIQUE,
                 num_pages  INTEGER,
                 cover_page INTEGER NOT NULL DEFAULT 1,
                 cover_file TEXT,
                 title      TEXT NOT NULL DEFAULT '',
                 series     TEXT NOT NULL DEFAULT '',
                 number     TEXT NOT NULL DEFAULT '',
                 volume     TEXT NOT NULL DEFAULT '',
                 writer     TEXT NOT NULL DEFAULT '',
                 publisher  TEXT NOT NULL DEFAULT '',
                 year       INTEGER,
                 genre      TEXT NOT NULL DEFAULT '',
                 summary    TEXT NOT NULL DEFAULT '',
                 -- 用户状态（扫描/元数据更新都不得覆盖）
                 read             INTEGER NOT NULL DEFAULT 0,
                 rating           REAL    NOT NULL DEFAULT 0,
                 current_page     INTEGER NOT NULL DEFAULT 1,
                 has_been_opened  INTEGER NOT NULL DEFAULT 0,
                 last_time_opened INTEGER,
                 added      INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS comic (
                 id             INTEGER PRIMARY KEY,
                 parent_id      INTEGER NOT NULL DEFAULT 0,
                 comic_info_id  INTEGER NOT NULL REFERENCES comic_info(id),
                 file_name      TEXT NOT NULL,
                 path           TEXT NOT NULL UNIQUE,
                 size_bytes     INTEGER NOT NULL DEFAULT 0,
                 mtime          INTEGER NOT NULL DEFAULT 0,
                 missing        INTEGER NOT NULL DEFAULT 0,
                 added          INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS comic_info_idx ON comic(comic_info_id);",
        )?;
        drop(connection);
        self.migrate_taxonomy()?;
        self.migrate_favorites()?;
        self.migrate_fts()?;
        self.migrate_versioned()?;
        Ok(())
    }

    /// 版本化迁移：按 `PRAGMA user_version` 递增应用 `migrations/*.sql`（只增不改）。
    ///
    /// 0001 是 `migrate` 里的建表基线（对已有库是 no-op），0002 起在这里按序补齐。
    fn migrate_versioned(&self) -> Result<(), LibraryError> {
        const MIGRATIONS: [(i64, &str); 13] = [
            (2, include_str!("../migrations/0002_metadata_fields.sql")),
            (3, include_str!("../migrations/0003_cover_stamp.sql")),
            (4, include_str!("../migrations/0004_comic_type.sql")),
            (5, include_str!("../migrations/0005_library_settings.sql")),
            (
                6,
                include_str!("../migrations/0006_fts_metadata_columns.sql"),
            ),
            (7, include_str!("../migrations/0007_metadata_edit.sql")),
            (8, include_str!("../migrations/0008_organize_journal.sql")),
            (9, include_str!("../migrations/0009_cover_source.sql")),
            (10, include_str!("../migrations/0010_organize_run.sql")),
            (11, include_str!("../migrations/0011_assign_numbers.sql")),
            (12, include_str!("../migrations/0012_backup_history.sql")),
            (13, include_str!("../migrations/0013_drop_comic_type.sql")),
            (14, include_str!("../migrations/0014_reading_totals.sql")),
        ];
        let connection = self.connection()?;
        let current: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        for (version, sql) in MIGRATIONS {
            if current >= version {
                continue;
            }
            connection.execute_batch(sql)?;
            connection.execute_batch(&format!("PRAGMA user_version = {version}"))?;
            tracing::info!(version, "已应用库结构迁移");
        }
        Ok(())
    }

    /// 重新跑一遍迁移（从旧备份恢复后调用，把库结构补齐到当前版本）。
    pub fn migrate_schema(&self) -> Result<(), LibraryError> {
        self.migrate()
    }

    /// 更新封面页（1 起；越界会被钳制到有效范围）。
    pub fn set_cover_page_record(
        &self,
        comic_id: i64,
        cover_page: u32,
    ) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        let page_count: i64 = connection
            .query_row(
                "SELECT COALESCE(ci.num_pages, 0) FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| row.get(0),
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))?;
        let clamped = cover_page.max(1).min(page_count.max(1) as u32) as i64;
        connection.execute(
            "UPDATE comic_info SET cover_page = ?1
             WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?2)",
            rusqlite::params![clamped, comic_id],
        )?;
        Ok(())
    }

    /// 写入封面状态（文件相对路径 / 版本号 / 失败次数）。
    pub fn set_cover_state(
        &self,
        comic_id: i64,
        cover_file: Option<&str>,
        cover_stamp: i64,
        cover_attempts: i64,
    ) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE comic_info SET cover_file = ?1, cover_stamp = ?2, cover_attempts = ?3
             WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?4)",
            rusqlite::params![cover_file, cover_stamp, cover_attempts, comic_id],
        )?;
        Ok(())
    }

    /// 标记封面来源（LIB-23 导出用）：true = 自定义封面，false = 按 `cover_page` 生成。
    pub fn set_cover_custom(&self, comic_id: i64, custom: bool) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE comic_info SET cover_is_custom = ?1
             WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?2)",
            rusqlite::params![i64::from(custom), comic_id],
        )?;
        Ok(())
    }

    /// 当前封面是否为自定义封面。
    pub fn cover_is_custom(&self, comic_id: i64) -> Result<bool, LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT ci.cover_is_custom FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| Ok(row.get::<_, i64>(0)? != 0),
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))
    }

    /// 读取库级设置（不存在返回 `None`）。
    pub fn setting(&self, key: &str) -> Result<Option<String>, LibraryError> {
        let connection = self.connection()?;
        let value = connection
            .query_row(
                "SELECT value FROM library_settings WHERE key = ?1",
                [key],
                |row| row.get::<_, String>(0),
            )
            .ok();
        Ok(value)
    }

    /// 写入库级设置（UPSERT）。
    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute(
            "INSERT INTO library_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![key, value],
        )?;
        Ok(())
    }

    /// 封面状态：文件相对路径 / 版本号 / 失败次数。
    pub fn cover_state(&self, comic_id: i64) -> Result<(Option<String>, i64, i64), LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT ci.cover_file, ci.cover_stamp, ci.cover_attempts
                 FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))
    }

    /// 记录一次封面生成失败（供扫描的失败重试上限使用）。
    pub fn bump_cover_attempts(&self, comic_id: i64) -> Result<i64, LibraryError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE comic_info SET cover_attempts = cover_attempts + 1
             WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?1)",
            [comic_id],
        )?;
        let attempts: i64 = connection.query_row(
            "SELECT ci.cover_attempts FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
            [comic_id],
            |row| row.get(0),
        )?;
        Ok(attempts)
    }

    /// 取漫画文件相对路径与内容哈希（封面相关操作用）。
    pub fn comic_file_and_hash(
        &self,
        comic_id: i64,
    ) -> Result<(String, String, u32), LibraryError> {
        let (relative, hash, cover_page, _stamp) = self.comic_cover_state(comic_id)?;
        Ok((relative, hash, cover_page))
    }

    /// 取封面相关状态：相对路径 / 哈希 / 封面页 / 版本号。
    pub fn comic_cover_state(
        &self,
        comic_id: i64,
    ) -> Result<(String, String, u32, i64), LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT c.path, ci.hash, ci.cover_page, ci.cover_stamp
                 FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get::<_, i64>(2)? as u32,
                        row.get(3)?,
                    ))
                },
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))
    }

    /// 库信息与计数。
    pub fn info(&self) -> Result<LibraryInfo, LibraryError> {
        let connection = self.connection()?;
        let name: String = connection
            .query_row("SELECT name FROM library_info WHERE id = 1", [], |row| {
                row.get(0)
            })
            .map_err(|_| LibraryError::NotFound(self.root.display().to_string()))?;
        let comic_count: i64 =
            connection.query_row("SELECT COUNT(*) FROM comic", [], |row| row.get(0))?;
        let folder_count: i64 =
            connection.query_row("SELECT COUNT(*) FROM folder", [], |row| row.get(0))?;
        Ok(LibraryInfo {
            name,
            root_path: self.root.to_string_lossy().to_string(),
            comic_count: comic_count as u32,
            folder_count: folder_count as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_then_open_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "我的漫画").expect("建库失败");
        assert_eq!(store.info().expect("库信息").name, "我的漫画");
        assert!(dir.path().join(METADATA_DIR).join("library.db").exists());

        let reopened = LibraryStore::open(dir.path()).expect("打开失败");
        assert_eq!(reopened.info().expect("库信息").name, "我的漫画");
    }

    /// 2026-10-01 改名：老库（`.comiclibrarian/`）打开时自动搬到 `.kwcomic/`，数据不丢。
    #[test]
    fn legacy_metadata_dir_is_migrated_on_open() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let store = LibraryStore::create(dir.path(), "老库").expect("建库失败");
            store
                .set_setting("sortKey", "title")
                .expect("写一条设置（稍后验证没丢）");
        }
        // 模拟改名前的库：把元数据目录改回旧名字
        std::fs::rename(
            dir.path().join(METADATA_DIR),
            dir.path().join(LEGACY_METADATA_DIR),
        )
        .expect("改回旧目录");

        let reopened = LibraryStore::open(dir.path()).expect("老库应能打开（自动迁移）");
        assert_eq!(reopened.info().expect("库信息").name, "老库");
        assert_eq!(
            reopened.setting("sortKey").expect("读设置").as_deref(),
            Some("title"),
            "迁移后库内数据（用户状态/设置）应原样保留"
        );
        assert!(dir.path().join(METADATA_DIR).join("library.db").is_file());
        assert!(!dir.path().join(LEGACY_METADATA_DIR).exists());
    }

    #[test]
    fn open_missing_library_reports_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let err = LibraryStore::open(dir.path()).expect_err("应报错");
        assert!(matches!(err, LibraryError::NotFound(_)), "{err:?}");
    }

    #[test]
    fn create_rejects_missing_directory() {
        let err = LibraryStore::create("/definitely/not/here", "x").expect_err("应报错");
        assert!(matches!(err, LibraryError::Invalid(_)), "{err:?}");
    }

    #[test]
    fn versioned_migrations_are_applied_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let version: i64 = store
            .connection()
            .expect("连接")
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("版本");
        assert_eq!(version, 14, "0002~0014 迁移应已应用");

        let columns: Vec<String> = {
            let connection = store.connection().expect("连接");
            let mut statement = connection
                .prepare("PRAGMA table_info(comic_info)")
                .expect("表信息");
            let rows = statement
                .query_map([], |row| row.get::<_, String>(1))
                .expect("列");
            rows.filter_map(Result::ok).collect()
        };
        for column in [
            "count",
            "penciller",
            "cover_artist",
            "editor",
            "notes",
            "cover_stamp",
            "cover_attempts",
            "edited",
            "last_time_metadata_set",
            "cover_is_custom",
            // 0014：阅读账本
            "open_count",
            "reading_seconds",
        ] {
            assert!(columns.iter().any(|name| name == column), "缺少列 {column}");
        }
        // 0013：漫画类型列已删除（LIB-12/13 的类型特征整体移除，2026-09-27）
        assert!(
            !columns.iter().any(|name| name == "type"),
            "comic_info.type 应在 0013 里被删除"
        );

        // 0008：整理/写回审计表
        let journal_tables: i64 = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'organize_journal'",
                [],
                |row| row.get(0),
            )
            .expect("查询");
        assert_eq!(journal_tables, 1, "organize_journal 应存在");
        // 0011：审计行与编号批次的显式关联列
        let journal_columns: Vec<String> = {
            let connection = store.connection().expect("连接");
            let mut statement = connection
                .prepare("PRAGMA table_info(organize_journal)")
                .expect("表信息");
            let rows = statement
                .query_map([], |row| row.get::<_, String>(1))
                .expect("列");
            rows.filter_map(Result::ok).collect()
        };
        assert!(
            journal_columns.iter().any(|name| name == "run_id"),
            "organize_journal 应补上 run_id"
        );
        // 0012：备份历史表
        let backup_tables: i64 = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'backup_history'",
                [],
                |row| row.get(0),
            )
            .expect("查询");
        assert_eq!(backup_tables, 1, "backup_history 应存在");

        // 重新打开不应重复应用（ALTER 会报重复列）
        let reopened = LibraryStore::open(dir.path()).expect("重开");
        let version: i64 = reopened
            .connection()
            .expect("连接")
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("版本");
        assert_eq!(version, 14);
    }

    #[test]
    fn library_settings_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        assert_eq!(store.setting("sortKey").expect("读"), None);
        store.set_setting("sortKey", "rating").expect("写");
        store.set_setting("sortDirection", "desc").expect("写");
        assert_eq!(
            store.setting("sortKey").expect("读").as_deref(),
            Some("rating")
        );
        let reopened = LibraryStore::open(dir.path()).expect("重开");
        assert_eq!(
            reopened.setting("sortDirection").expect("读").as_deref(),
            Some("desc"),
            "偏好应持久化到库里"
        );
    }

    #[test]
    fn cover_dir_is_inside_metadata_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "x").expect("建库");
        assert!(store.cover_dir().starts_with(dir.path().join(METADATA_DIR)));
    }
}
