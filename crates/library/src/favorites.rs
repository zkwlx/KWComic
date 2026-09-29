//! 系统默认列表：收藏（见 `docs/05` LIB-17、`docs/03` 第 2.2 节 `default_list`）。
//!
//! 唯一写入方：本模块（`default_list` / `comic_default_list` 两张表）。
//! 关联键用 `comic.id`（与 `taxonomy.rs` 一致；`docs/03` 的 `comic_info_id` 在 M5 内容级去重时收敛）。

use comic_core::clock::Clock;

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 收藏列表在 `default_list` 里的固定 id 与 kind。
pub const FAVORITES_LIST_ID: i64 = 1;
pub const FAVORITES_KIND: &str = "favorites";

/// 系统默认列表的全部 kind（LIB-17；除收藏外都是计算型过滤器，这里只种下记录以便 `list:<kind>` 查询）。
pub const DEFAULT_LIST_KINDS: [(i64, &str, &str); 5] = [
    (FAVORITES_LIST_ID, FAVORITES_KIND, "library.favorites"),
    (2, "continue_reading", "library.continueReading"),
    (3, "recent", "library.recent"),
    (4, "unread", "library.unread"),
    (5, "in_progress", "library.inProgress"),
];

impl LibraryStore {
    /// 建表 + 种下收藏列表（与 `store::migrate` 同批调用）。
    pub fn migrate_favorites(&self) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS default_list (
                 id       INTEGER PRIMARY KEY,
                 kind     TEXT NOT NULL UNIQUE,
                 name_key TEXT NOT NULL,
                 ordering INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS comic_default_list (
                 comic_id        INTEGER NOT NULL REFERENCES comic(id) ON DELETE CASCADE,
                 default_list_id INTEGER NOT NULL REFERENCES default_list(id) ON DELETE CASCADE,
                 ordering        INTEGER NOT NULL DEFAULT 0,
                 added_at        INTEGER NOT NULL,
                 PRIMARY KEY (comic_id, default_list_id)
             );",
        )?;
        for (id, kind, name_key) in DEFAULT_LIST_KINDS {
            connection.execute(
                "INSERT INTO default_list (id, kind, name_key, ordering)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(kind) DO NOTHING",
                rusqlite::params![id, kind, name_key, id - 1],
            )?;
        }
        Ok(())
    }

    /// 收藏 / 取消收藏（幂等）。
    pub fn set_comic_favorite(&self, comic_id: i64, favorite: bool) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        if favorite {
            let exists: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM comic WHERE id = ?1)",
                [comic_id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(LibraryError::NotFound(format!("漫画 {comic_id}")));
            }
            connection.execute(
                "INSERT OR IGNORE INTO comic_default_list (comic_id, default_list_id, ordering, added_at)
                 VALUES (?1, ?2, 0, ?3)",
                rusqlite::params![comic_id, FAVORITES_LIST_ID, comic_core::clock::SystemClock.now_unix()],
            )?;
        } else {
            connection.execute(
                "DELETE FROM comic_default_list WHERE comic_id = ?1 AND default_list_id = ?2",
                rusqlite::params![comic_id, FAVORITES_LIST_ID],
            )?;
        }
        Ok(())
    }

    /// 是否已收藏。
    pub fn is_favorite(&self, comic_id: i64) -> Result<bool, LibraryError> {
        let connection = self.connection()?;
        let favorite: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM comic_default_list WHERE comic_id = ?1 AND default_list_id = ?2)",
            rusqlite::params![comic_id, FAVORITES_LIST_ID],
            |row| row.get(0),
        )?;
        Ok(favorite)
    }

    /// 收藏数量（侧栏计数）。
    pub fn favorites_count(&self) -> Result<u32, LibraryError> {
        let connection = self.connection()?;
        let count: i64 = connection.query_row(
            "SELECT COUNT(*) FROM comic_default_list WHERE default_list_id = ?1",
            [FAVORITES_LIST_ID],
            |row| row.get(0),
        )?;
        Ok(count as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{LibraryFilter, SearchQuery, SortKey};

    fn seeded() -> (tempfile::TempDir, LibraryStore) {
        use std::io::Write;
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for name in ["a.cbz", "b.cbz"] {
            let file = std::fs::File::create(dir.path().join(name)).expect("创建");
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("001.png", zip::write::SimpleFileOptions::default())
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([9, 9, 9, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("图片");
            writer.finish().expect("收尾");
        }
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        (dir, store)
    }

    #[test]
    fn toggles_favorite_idempotently() {
        let (_dir, store) = seeded();
        let comic_id = store.list_comics(1).expect("列表")[0].id;
        assert!(!store.is_favorite(comic_id).expect("初始"));

        store.set_comic_favorite(comic_id, true).expect("收藏");
        store.set_comic_favorite(comic_id, true).expect("重复收藏");
        assert!(store.is_favorite(comic_id).expect("已收藏"));
        assert_eq!(store.favorites_count().expect("计数"), 1);

        store.set_comic_favorite(comic_id, false).expect("取消");
        assert!(!store.is_favorite(comic_id).expect("已取消"));
        assert_eq!(store.favorites_count().expect("计数"), 0);
    }

    #[test]
    fn seeds_all_default_list_kinds() {
        let (_dir, store) = seeded();
        let kinds: Vec<String> = {
            let connection = store.connection().expect("连接");
            let mut statement = connection
                .prepare("SELECT kind FROM default_list ORDER BY id")
                .expect("查询");
            let rows = statement.query_map([], |row| row.get(0)).expect("行");
            rows.filter_map(Result::ok).collect()
        };
        assert_eq!(
            kinds,
            vec![
                "favorites",
                "continue_reading",
                "recent",
                "unread",
                "in_progress"
            ]
        );
    }

    #[test]
    fn rejects_unknown_comic_and_scopes_favorites_view() {
        let (_dir, store) = seeded();
        let comics = store.list_comics(0).expect("列表");
        assert!(matches!(
            store.set_comic_favorite(9_999, true),
            Err(LibraryError::NotFound(_))
        ));

        store.set_comic_favorite(comics[0].id, true).expect("收藏");
        let favorites = store
            .search(&SearchQuery {
                favorites_only: true,
                sort: SortKey::FileName,
                filter: LibraryFilter::All,
                ..Default::default()
            })
            .expect("收藏视图");
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].id, comics[0].id);
        assert!(favorites[0].favorite, "行数据应带收藏标记");
    }

    #[test]
    fn favorites_view_combines_with_syntax_query() {
        let (_dir, store) = seeded();
        let comics = store.list_comics(0).expect("列表");
        store.set_comic_favorite(comics[1].id, true).expect("收藏");

        let by_syntax = store
            .search(&SearchQuery {
                keyword: "list:favorites".to_string(),
                ..Default::default()
            })
            .expect("list:favorites");
        assert_eq!(by_syntax.len(), 1);
        assert_eq!(by_syntax[0].id, comics[1].id);
    }
}
