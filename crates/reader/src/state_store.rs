//! 独立模式的阅读状态库（见 `docs/03` 第 6 节）。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::error::ReaderError;

/// 持久化的阅读状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedState {
    /// 图像调整（`b-10c0g20` 形式；空串 = 不调整，见 READ-19）。
    pub image_filters: String,
    /// 全部页旋转角度（0/90/180/270，见 READ-10）。
    pub rotation: u16,
    /// 逐页旋转覆盖：JSON `{"3":90}`。
    pub page_rotation: String,
    /// 手动跨页标记覆盖：JSON `{"12":true,"13":false}`（页 → 是否跨页；
    /// 没出现的页按启发式判定，`docs/06` READ-05 手动标记）。
    pub wide_page_overrides: String,
    /// 逐书固定显示设置（`docs/06` READ-29 附「只对本书生效」）：JSON `BookOverrides`，空串 = 全跟随全局。
    pub book_overrides: String,
    /// 命名书签（`docs/06` READ-17 扩展）：JSON 数组 `[{page,name,createdAt}]`，空串 = 没有。
    pub named_bookmarks: String,
    pub current_page: u32,
    pub read: bool,
    pub bookmark1: i32,
    pub bookmark2: i32,
    pub bookmark3: i32,
    pub view_mode: String,
    pub reading_direction: String,
    pub cover_single: bool,
    pub offset: u8,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            image_filters: String::new(),
            rotation: 0,
            page_rotation: "{}".to_string(),
            wide_page_overrides: "{}".to_string(),
            book_overrides: String::new(),
            named_bookmarks: String::new(),
            current_page: 1,
            read: false,
            bookmark1: -1,
            bookmark2: -1,
            bookmark3: -1,
            view_mode: "double".to_string(),
            reading_direction: "leftToRight".to_string(),
            cover_single: true,
            offset: 0,
        }
    }
}

impl PersistedState {
    pub fn bookmark(&self, slot: usize) -> Result<i32, ReaderError> {
        match slot {
            0 => Ok(self.bookmark1),
            1 => Ok(self.bookmark2),
            2 => Ok(self.bookmark3),
            other => Err(ReaderError::InvalidBookmarkSlot(other)),
        }
    }

    pub fn set_bookmark(&mut self, slot: usize, page: i32) -> Result<(), ReaderError> {
        match slot {
            0 => self.bookmark1 = page,
            1 => self.bookmark2 = page,
            2 => self.bookmark3 = page,
            other => return Err(ReaderError::InvalidBookmarkSlot(other)),
        }
        Ok(())
    }
}

/// 最近打开的条目。
#[derive(Debug, Clone, PartialEq)]
pub struct RecentEntry {
    pub hash: String,
    pub path: PathBuf,
    pub title: String,
    pub page_count: u32,
    pub current_page: u32,
    pub opened_at: i64,
}

pub struct ReaderStateStore {
    path: Option<PathBuf>,
    connection: Mutex<Connection>,
}

impl std::fmt::Debug for ReaderStateStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReaderStateStore")
            .field("path", &self.path)
            .finish()
    }
}

impl ReaderStateStore {
    /// 打开（或创建）状态库文件。
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ReaderError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(&path)?;
        let store = Self {
            path: Some(path),
            connection: Mutex::new(connection),
        };
        store.migrate()?;
        Ok(store)
    }

    /// 内存库（测试与临时会话）。
    pub fn in_memory() -> Result<Self, ReaderError> {
        let connection = Connection::open_in_memory()?;
        let store = Self {
            path: None,
            connection: Mutex::new(connection),
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn connection(&self) -> Result<std::sync::MutexGuard<'_, Connection>, ReaderError> {
        self.connection
            .lock()
            .map_err(|_| ReaderError::State("状态库锁失效".to_string()))
    }

    fn migrate(&self) -> Result<(), ReaderError> {
        let connection = self.connection()?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS reader_state (
                 hash              TEXT PRIMARY KEY,
                 path              TEXT NOT NULL,
                 title             TEXT NOT NULL,
                 page_count        INTEGER NOT NULL DEFAULT 0,
                 current_page      INTEGER NOT NULL DEFAULT 1,
                 read              INTEGER NOT NULL DEFAULT 0,
                 bookmark1         INTEGER NOT NULL DEFAULT -1,
                 bookmark2         INTEGER NOT NULL DEFAULT -1,
                 bookmark3         INTEGER NOT NULL DEFAULT -1,
                 view_mode         TEXT NOT NULL DEFAULT 'double',
                 reading_direction TEXT NOT NULL DEFAULT 'leftToRight',
                 cover_single      INTEGER NOT NULL DEFAULT 1,
                 offset            INTEGER NOT NULL DEFAULT 0,
                 image_filters     TEXT NOT NULL DEFAULT '',
                 rotation          INTEGER NOT NULL DEFAULT 0,
                 page_rotation     TEXT NOT NULL DEFAULT '{}',
                 -- 阅读账本（2026-10-01）：累计打开次数与阅读秒数，书库按 hash 对账
                 open_count        INTEGER NOT NULL DEFAULT 0,
                 reading_seconds   INTEGER NOT NULL DEFAULT 0,
                 -- 逐页尺寸缓存（docs/12 R11 第②步）：JSON `[[w,h],…]`，空串 = 还没探测
                 page_sizes        TEXT NOT NULL DEFAULT '',
                 -- 手动跨页标记（docs/06 READ-05）：JSON 对象（页码 → 是否跨页），空串 = 全按启发式
                 wide_page_overrides TEXT NOT NULL DEFAULT '',
                 -- 逐书固定显示设置（docs/06 READ-29 附）：JSON 对象，空串 = 全跟随全局
                 book_overrides    TEXT NOT NULL DEFAULT '',
                 -- 命名书签（docs/06 READ-17 扩展）：JSON 数组，空串 = 没有
                 named_bookmarks   TEXT NOT NULL DEFAULT '',
                 last_time_opened  INTEGER
             );
             CREATE TABLE IF NOT EXISTS recent_file (
                 hash       TEXT PRIMARY KEY,
                 path       TEXT NOT NULL,
                 title      TEXT NOT NULL,
                 page_count INTEGER NOT NULL DEFAULT 0,
                 opened_at  INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS recent_file_opened_idx ON recent_file (opened_at DESC);",
        )?;
        // 旧库补列（SQLite 不支持 IF NOT EXISTS；重复添加会报错，忽略即可）
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN image_filters TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN rotation INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN page_rotation TEXT NOT NULL DEFAULT '{}'",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN open_count INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN reading_seconds INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN page_sizes TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN wide_page_overrides TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN book_overrides TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = connection.execute(
            "ALTER TABLE reader_state ADD COLUMN named_bookmarks TEXT NOT NULL DEFAULT ''",
            [],
        );
        Ok(())
    }

    /// 读取缓存的逐页尺寸（`None` = 还没探测过；JSON 坏了也按没有处理）。
    pub fn cached_page_sizes(
        &self,
        hash: &str,
    ) -> Result<Option<crate::session::PageSizes>, ReaderError> {
        let connection = self.connection()?;
        let stored: Option<String> = connection
            .query_row(
                "SELECT page_sizes FROM reader_state WHERE hash = ?1",
                [hash],
                |row| row.get(0),
            )
            .ok();
        let Some(stored) = stored.filter(|value| !value.trim().is_empty()) else {
            return Ok(None);
        };
        Ok(serde_json::from_str::<crate::session::PageSizes>(&stored).ok())
    }

    /// 写入逐页尺寸缓存（首开探测后调用；`docs/12` R11 第②步）。
    pub fn save_page_sizes(
        &self,
        hash: &str,
        sizes: &[Option<(u32, u32)>],
    ) -> Result<(), ReaderError> {
        let json = serde_json::to_string(sizes)
            .map_err(|error| ReaderError::State(format!("逐页尺寸序列化失败：{error}")))?;
        let connection = self.connection()?;
        connection.execute(
            "UPDATE reader_state SET page_sizes = ?2 WHERE hash = ?1",
            rusqlite::params![hash, json],
        )?;
        Ok(())
    }

    /// 读取某内容哈希的状态。
    pub fn load(&self, hash: &str) -> Result<Option<PersistedState>, ReaderError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT image_filters, rotation, page_rotation, current_page, read, bookmark1,
                    bookmark2, bookmark3, view_mode, reading_direction, cover_single, offset,
                    wide_page_overrides, book_overrides, named_bookmarks
             FROM reader_state WHERE hash = ?1",
        )?;
        let mut rows = statement.query([hash])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        Ok(Some(PersistedState {
            image_filters: row.get(0)?,
            rotation: row.get::<_, i64>(1)? as u16,
            page_rotation: row.get(2)?,
            current_page: row.get::<_, i64>(3)? as u32,
            read: row.get::<_, i64>(4)? != 0,
            bookmark1: row.get(5)?,
            bookmark2: row.get(6)?,
            bookmark3: row.get(7)?,
            view_mode: row.get(8)?,
            reading_direction: row.get(9)?,
            cover_single: row.get::<_, i64>(10)? != 0,
            offset: row.get::<_, i64>(11)? as u8,
            wide_page_overrides: row.get(12)?,
            book_overrides: row.get(13)?,
            named_bookmarks: row.get(14)?,
        }))
    }

    /// 读某哈希的 3 槽书签（`-1` = 空；没有行 = `None`）。便携进度导出用（`docs/17` #18）。
    pub fn bookmarks_of(&self, hash: &str) -> Result<Option<[i32; 3]>, ReaderError> {
        let connection = self.connection()?;
        Ok(connection
            .query_row(
                "SELECT bookmark1, bookmark2, bookmark3 FROM reader_state WHERE hash = ?1",
                [hash],
                |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]),
            )
            .ok())
    }

    /// 导入书签（便携进度导入，`docs/17` #18）：没有行就按给的信息建一行（进度字段留默认），
    /// 有行只填空槽位（本机已有书签不覆盖）。返回是否新建了行。
    pub fn import_bookmarks(
        &self,
        hash: &str,
        path: &Path,
        title: &str,
        page_count: u32,
        bookmarks: [i32; 3],
    ) -> Result<bool, ReaderError> {
        let connection = self.connection()?;
        let existed: i64 = connection.query_row(
            "SELECT COUNT(*) FROM reader_state WHERE hash = ?1",
            [hash],
            |row| row.get(0),
        )?;
        connection.execute(
            "INSERT INTO reader_state
                (hash, path, title, page_count, bookmark1, bookmark2, bookmark3)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(hash) DO UPDATE SET
                 path = excluded.path,
                 title = excluded.title,
                 page_count = excluded.page_count,
                 bookmark1 = CASE WHEN reader_state.bookmark1 = -1
                                  THEN excluded.bookmark1 ELSE reader_state.bookmark1 END,
                 bookmark2 = CASE WHEN reader_state.bookmark2 = -1
                                  THEN excluded.bookmark2 ELSE reader_state.bookmark2 END,
                 bookmark3 = CASE WHEN reader_state.bookmark3 = -1
                                  THEN excluded.bookmark3 ELSE reader_state.bookmark3 END",
            rusqlite::params![
                hash,
                path.to_string_lossy(),
                title,
                page_count as i64,
                bookmarks[0],
                bookmarks[1],
                bookmarks[2],
            ],
        )?;
        Ok(existed == 0)
    }

    /// 写入状态并刷新最近打开时间。
    pub fn save(
        &self,
        hash: &str,
        path: &Path,
        title: &str,
        page_count: u32,
        state: &PersistedState,
        opened_at: i64,
    ) -> Result<(), ReaderError> {
        let connection = self.connection()?;
        connection.execute(
            "INSERT INTO reader_state
                (hash, path, title, page_count, image_filters, rotation, page_rotation,
                 current_page, read, bookmark1, bookmark2, bookmark3, view_mode,
                 reading_direction, cover_single, offset, wide_page_overrides, book_overrides,
                 named_bookmarks, last_time_opened)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, ?18, ?19, ?20)
             ON CONFLICT(hash) DO UPDATE SET
                 path = excluded.path,
                 title = excluded.title,
                 page_count = excluded.page_count,
                 image_filters = excluded.image_filters,
                 rotation = excluded.rotation,
                 page_rotation = excluded.page_rotation,
                 current_page = excluded.current_page,
                 read = excluded.read,
                 bookmark1 = excluded.bookmark1,
                 bookmark2 = excluded.bookmark2,
                 bookmark3 = excluded.bookmark3,
                 view_mode = excluded.view_mode,
                 reading_direction = excluded.reading_direction,
                 cover_single = excluded.cover_single,
                 offset = excluded.offset,
                 wide_page_overrides = excluded.wide_page_overrides,
                 book_overrides = excluded.book_overrides,
                 named_bookmarks = excluded.named_bookmarks,
                 last_time_opened = excluded.last_time_opened",
            rusqlite::params![
                hash,
                path.to_string_lossy(),
                title,
                page_count as i64,
                state.image_filters,
                state.rotation as i64,
                state.page_rotation,
                state.current_page as i64,
                i64::from(state.read),
                state.bookmark1,
                state.bookmark2,
                state.bookmark3,
                state.view_mode,
                state.reading_direction,
                i64::from(state.cover_single),
                state.offset as i64,
                state.wide_page_overrides,
                state.book_overrides,
                state.named_bookmarks,
                opened_at,
            ],
        )?;
        connection.execute(
            "INSERT INTO recent_file (hash, path, title, page_count, opened_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(hash) DO UPDATE SET
                 path = excluded.path,
                 title = excluded.title,
                 page_count = excluded.page_count,
                 opened_at = excluded.opened_at",
            rusqlite::params![
                hash,
                path.to_string_lossy(),
                title,
                page_count as i64,
                opened_at
            ],
        )?;
        Ok(())
    }

    /// 最近打开列表（按时间倒序）。
    pub fn recent(&self, limit: usize) -> Result<Vec<RecentEntry>, ReaderError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT r.hash, r.path, r.title, r.page_count, r.opened_at,
                    COALESCE(s.current_page, 1)
             FROM recent_file r
             LEFT JOIN reader_state s ON s.hash = r.hash
             ORDER BY r.opened_at DESC
             LIMIT ?1",
        )?;
        let rows = statement.query_map([limit as i64], |row| {
            Ok(RecentEntry {
                hash: row.get(0)?,
                path: PathBuf::from(row.get::<_, String>(1)?),
                title: row.get(2)?,
                page_count: row.get::<_, i64>(3)? as u32,
                opened_at: row.get(4)?,
                current_page: row.get::<_, i64>(5)? as u32,
            })
        })?;
        let mut entries = Vec::new();
        for entry in rows {
            entries.push(entry?);
        }
        Ok(entries)
    }

    /// 记一次打开（次数 +1）。行由 [`ReaderStateStore::save`] 在同一会话启动时建好，
    /// `save` 的列清单不含账本字段，所以这里与随后的状态保存互不覆盖。
    pub fn note_opened(&self, hash: &str) -> Result<(), ReaderError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE reader_state SET open_count = open_count + 1 WHERE hash = ?1",
            [hash],
        )?;
        Ok(())
    }

    /// 累加阅读时长（秒，只接受正值；负值直接忽略）。
    pub fn add_reading_seconds(&self, hash: &str, seconds: i64) -> Result<(), ReaderError> {
        if seconds <= 0 {
            return Ok(());
        }
        let connection = self.connection()?;
        connection.execute(
            "UPDATE reader_state SET reading_seconds = reading_seconds + ?2 WHERE hash = ?1",
            rusqlite::params![hash, seconds],
        )?;
        Ok(())
    }

    /// 账本（累计秒数, 打开次数）；没有这条记录时返回 `None`。
    pub fn reading_totals(&self, hash: &str) -> Result<Option<(i64, i64)>, ReaderError> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare("SELECT reading_seconds, open_count FROM reader_state WHERE hash = ?1")?;
        let mut rows = statement.query([hash])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        Ok(Some((row.get(0)?, row.get(1)?)))
    }

    pub fn clear_recent(&self) -> Result<(), ReaderError> {
        let connection = self.connection()?;
        connection.execute("DELETE FROM recent_file", [])?;
        Ok(())
    }

    /// 把一条最近记录重新定位到新路径（`docs/12` GAP-P2-7：文件被移动/重命名后）。
    ///
    /// 只改展示记录（`path` / `title`）；进度、书签、账本按**内容哈希**继续复用——
    /// 移动/重命名不改内容哈希，所以重定位后仍从原页码续读。
    pub fn relocate_recent(&self, old_path: &str, new_path: &str) -> Result<bool, ReaderError> {
        let connection = self.connection()?;
        let title = Path::new(new_path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("未命名")
            .to_string();
        let updated = connection.execute(
            "UPDATE recent_file SET path = ?1, title = ?2 WHERE path = ?3",
            rusqlite::params![new_path, title, old_path],
        )?;
        Ok(updated > 0)
    }

    /// 从最近列表移除一条（`docs/06` READ-02 的「从列表移除」；返回是否真的删了）。
    ///
    /// 只删 `recent_file` 的展示记录：阅读状态（进度/书签/账本）留在 `reader_state` 里，
    /// 下次打开同一本书仍从原页码续读。
    pub fn remove_recent(&self, hash: &str) -> Result<bool, ReaderError> {
        let connection = self.connection()?;
        let removed = connection.execute("DELETE FROM recent_file WHERE hash = ?1", [hash])?;
        Ok(removed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> PersistedState {
        PersistedState {
            current_page: 7,
            read: true,
            ..PersistedState::default()
        }
    }

    #[test]
    fn save_then_load_round_trip() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        assert_eq!(store.load("hash-1").expect("读取"), None);

        store
            .save(
                "hash-1",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                42,
                &state(),
                1_700_000_000,
            )
            .expect("保存");

        assert_eq!(
            store.load("hash-1").expect("读取").expect("应存在"),
            state()
        );
    }

    /// 逐页尺寸缓存（`docs/12` R11 第②步）：首开探测后写入，下次打开直接读回。
    #[test]
    fn page_sizes_cache_round_trips_and_survives_state_saves() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        store
            .save(
                "hash-1",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                3,
                &state(),
                1_700_000_000,
            )
            .expect("保存");
        assert_eq!(store.cached_page_sizes("hash-1").expect("读取"), None);

        let sizes = vec![Some((1600, 2400)), Some((3200, 2400)), None];
        store.save_page_sizes("hash-1", &sizes).expect("写缓存");
        assert_eq!(
            store.cached_page_sizes("hash-1").expect("读取"),
            Some(sizes.clone())
        );

        // 后续的状态保存不能把尺寸缓存冲掉（UPSERT 的列表里没有这一列）
        store
            .save(
                "hash-1",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                3,
                &PersistedState::default(),
                1_700_000_100,
            )
            .expect("再保存");
        assert_eq!(
            store.cached_page_sizes("hash-1").expect("读取"),
            Some(sizes),
            "尺寸缓存要留着"
        );
        assert_eq!(store.cached_page_sizes("没有的-hash").expect("读取"), None);
    }

    /// 手动跨页标记（`docs/06` READ-05）：随状态保存 / 读回。
    #[test]
    fn wide_page_overrides_round_trip() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        let persisted = PersistedState {
            wide_page_overrides: "{\"2\":true,\"5\":false}".to_string(),
            ..PersistedState::default()
        };
        store
            .save(
                "hash-1",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                6,
                &persisted,
                1_700_000_000,
            )
            .expect("保存");
        let loaded = store.load("hash-1").expect("读取").expect("存在");
        assert_eq!(loaded.wide_page_overrides, "{\"2\":true,\"5\":false}");
    }

    /// 逐书固定显示设置（`docs/06` READ-29 附）：随状态保存 / 读回。
    #[test]
    fn book_overrides_round_trip() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        let persisted = PersistedState {
            book_overrides: r#"{"pinned":true,"cropBorders":true,"splitWidePages":false}"#
                .to_string(),
            ..PersistedState::default()
        };
        store
            .save(
                "hash-1",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                6,
                &persisted,
                1_700_000_000,
            )
            .expect("保存");
        let loaded = store.load("hash-1").expect("读取").expect("存在");
        assert_eq!(
            loaded.book_overrides,
            r#"{"pinned":true,"cropBorders":true,"splitWidePages":false}"#
        );
        // 没设过的书读回来是空串（默认全跟随全局）
        store
            .save(
                "hash-2",
                Path::new("/comics/b.cbz"),
                "b.cbz",
                6,
                &PersistedState::default(),
                1_700_000_000,
            )
            .expect("保存");
        assert_eq!(
            store
                .load("hash-2")
                .expect("读取")
                .expect("存在")
                .book_overrides,
            ""
        );
    }

    /// 命名书签（`docs/06` READ-17 扩展）：随状态保存 / 读回。
    #[test]
    fn named_bookmarks_round_trip() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        let persisted = PersistedState {
            named_bookmarks: r#"[{"page":3,"name":"关键页","createdAt":1}]"#.to_string(),
            ..PersistedState::default()
        };
        store
            .save(
                "hash-1",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                6,
                &persisted,
                1_700_000_000,
            )
            .expect("保存");
        let loaded = store.load("hash-1").expect("读取").expect("存在");
        assert_eq!(
            loaded.named_bookmarks,
            r#"[{"page":3,"name":"关键页","createdAt":1}]"#
        );
    }

    /// 便携进度导出 / 导入用的书签读写（`docs/17` #18）：
    /// 没有行会建行（进度留默认），已有槽位不被覆盖。
    #[test]
    fn bookmark_export_import_merges_empty_slots_only() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        assert_eq!(store.bookmarks_of("hash-1").expect("读取"), None);

        let created = store
            .import_bookmarks(
                "hash-1",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                12,
                [3, -1, -1],
            )
            .expect("导入");
        assert!(created, "没有行应新建");
        assert_eq!(
            store.bookmarks_of("hash-1").expect("读取"),
            Some([3, -1, -1])
        );
        // 建的行是「最近一次已知路径」，不带头部状态：进度默认第 1 页
        let loaded = store.load("hash-1").expect("读取").expect("存在");
        assert_eq!(loaded.current_page, 1);

        // 再导入：只填第 2 / 3 槽，第 1 槽保留本机的 3
        let created = store
            .import_bookmarks(
                "hash-1",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                12,
                [7, 9, -1],
            )
            .expect("再导入");
        assert!(!created, "已有行不新建");
        assert_eq!(
            store.bookmarks_of("hash-1").expect("读取"),
            Some([3, 9, -1])
        );
    }

    #[test]
    fn bookmarks_round_trip_and_validate_slot() {
        let mut state = PersistedState::default();
        state.set_bookmark(0, 5).expect("设置书签");
        state.set_bookmark(2, 99).expect("设置书签");
        assert_eq!(state.bookmark(0).expect("读取"), 5);
        assert_eq!(state.bookmark(1).expect("读取"), -1, "未设置的槽位为 -1");
        assert_eq!(state.bookmark(2).expect("读取"), 99);
        assert!(matches!(
            state.bookmark(3),
            Err(ReaderError::InvalidBookmarkSlot(3))
        ));

        let store = ReaderStateStore::in_memory().expect("内存库");
        store
            .save("h", Path::new("/x.cbz"), "x.cbz", 10, &state, 1)
            .expect("保存");
        assert_eq!(store.load("h").expect("读取").expect("存在").bookmark2, -1);
    }

    #[test]
    fn recent_entries_are_ordered_by_time_desc() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        for (index, hash) in ["a", "b", "c"].iter().enumerate() {
            store
                .save(
                    hash,
                    Path::new(&format!("/comics/{hash}.cbz")),
                    hash,
                    10,
                    &PersistedState::default(),
                    1_700_000_000 + index as i64,
                )
                .expect("保存");
        }
        let recent = store.recent(10).expect("最近列表");
        let hashes: Vec<&str> = recent.iter().map(|entry| entry.hash.as_str()).collect();
        assert_eq!(hashes, vec!["c", "b", "a"]);
        assert_eq!(store.recent(2).expect("限制数量").len(), 2);
    }

    #[test]
    fn saving_same_hash_updates_recent_instead_of_duplicating() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        store
            .save(
                "a",
                Path::new("/comics/a.cbz"),
                "a.cbz",
                10,
                &PersistedState::default(),
                1,
            )
            .expect("保存");
        store
            .save("a", Path::new("/comics/a.cbz"), "a.cbz", 10, &state(), 2)
            .expect("再次保存");
        let recent = store.recent(10).expect("最近列表");
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].current_page, 7);
    }

    #[test]
    fn clear_recent_empties_the_list_but_keeps_state() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        store
            .save("a", Path::new("/comics/a.cbz"), "a.cbz", 10, &state(), 1)
            .expect("保存");
        store.clear_recent().expect("清空");
        assert!(store.recent(10).expect("最近列表").is_empty());
        assert_eq!(
            store.load("a").expect("读取").expect("存在").current_page,
            7
        );
    }

    /// 重新定位：只改 path/title，进度按哈希继续复用（docs/12 GAP-P2-7）。
    #[test]
    fn relocate_recent_keeps_reader_state() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        store
            .save("a", Path::new("/comics/a.cbz"), "a.cbz", 10, &state(), 1)
            .expect("保存");
        assert!(
            store
                .relocate_recent("/comics/a.cbz", "/moved/重命名后的书.cbz")
                .expect("重定位")
        );
        assert!(
            !store
                .relocate_recent("/nope.cbz", "/moved/x.cbz")
                .expect("找不到")
        );
        let recent = store.recent(10).expect("最近");
        assert_eq!(
            recent[0].path,
            std::path::PathBuf::from("/moved/重命名后的书.cbz")
        );
        assert_eq!(recent[0].title, "重命名后的书.cbz");
        assert_eq!(recent[0].current_page, 7, "进度仍按内容哈希复用");
        assert_eq!(
            store.load("a").expect("读状态").expect("仍在").current_page,
            7
        );
    }

    /// 单条移除只影响最近列表，进度/账本保留（docs/06 READ-02）。
    #[test]
    fn remove_recent_keeps_reader_state() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        store
            .save("a", Path::new("/comics/a.cbz"), "a.cbz", 10, &state(), 1)
            .expect("保存");
        store
            .save("b", Path::new("/comics/b.cbz"), "b.cbz", 8, &state(), 2)
            .expect("保存");
        assert_eq!(store.recent(10).expect("最近").len(), 2);

        assert!(store.remove_recent("a").expect("移除"));
        assert!(!store.remove_recent("a").expect("再移除"));
        let recent = store.recent(10).expect("最近");
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].hash, "b");
        // 进度还在：重新保存一次仍能读到（remove_recent 没碰 reader_state）
        assert_eq!(
            store
                .load("a")
                .expect("读状态")
                .expect("应仍在")
                .current_page,
            7
        );
    }

    #[test]
    fn reading_ledger_accumulates_and_survives_state_saves() {
        let store = ReaderStateStore::in_memory().expect("内存库");
        assert_eq!(store.reading_totals("a").expect("读账本"), None);
        store.note_opened("a").expect("无记录时静默跳过");
        assert_eq!(store.reading_totals("a").expect("读账本"), None);

        store
            .save("a", Path::new("/comics/a.cbz"), "a.cbz", 10, &state(), 1)
            .expect("保存");
        store.note_opened("a").expect("记打开");
        store.note_opened("a").expect("再记一次");
        store.add_reading_seconds("a", 30).expect("记时长");
        store.add_reading_seconds("a", -5).expect("负值忽略");
        // 再存一次状态：账本字段不在 `save` 的列清单里，不能被冲掉
        store
            .save("a", Path::new("/comics/a.cbz"), "a.cbz", 10, &state(), 2)
            .expect("再保存");
        assert_eq!(store.reading_totals("a").expect("读账本"), Some((30, 2)));
        store.clear_recent().expect("清空最近");
        assert_eq!(
            store.reading_totals("a").expect("读账本"),
            Some((30, 2)),
            "清空最近列表不动账本"
        );
    }
}
