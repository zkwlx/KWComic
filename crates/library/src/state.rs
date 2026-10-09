//! 阅读状态与评分（见 `docs/05` LIB-12、`docs/03` 第 3 节不变量 4）。
//!
//! 唯一写入方：本模块（`comic_info` 的 read / rating / current_page / has_been_opened）。
//! 消费方：`query::search_comics`（筛选与角标）与书库应用的网格卡片。
//!
//! 与阅读器的联动：阅读器把自己的进度写在 `reader-state.db`（按内容哈希索引），
//! 本模块的 `sync_from_reader_state` 在打开/更新库时把它合并进库（取更靠后的页码）。

use std::path::Path;

use comic_core::clock::Clock;

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 网格卡片需要的阅读状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReadingState {
    pub read: bool,
    pub current_page: u32,
    pub rating: f64,
}

/// 远端（服务器/手机浏览器）回写的进度与合并结果（M7-3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressMerge {
    pub current_page: u32,
    pub read: bool,
    /// 本次回写的页码是否被采纳（`false` = 桌面端进度更靠后，保留了它）。
    pub accepted: bool,
    /// `applied` / `kept_newer`（界面据此提示「另一处已读到第 N 页」）。
    pub reason: &'static str,
}

impl LibraryStore {
    /// 读取当前进度（服务器端点与冲突提示用）。
    pub fn progress_of(&self, comic_id: i64) -> Result<ReadingState, LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT ci.read, ci.current_page, ci.rating
                 FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
                 WHERE c.id = ?1",
                [comic_id],
                |row| {
                    Ok(ReadingState {
                        read: row.get::<_, i64>(0)? != 0,
                        current_page: row.get::<_, i64>(1)? as u32,
                        rating: row.get(2)?,
                    })
                },
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))
    }

    /// 合并一次远端进度回写（M7-3 的冲突策略）：**页码取较大值、已读取或**。
    ///
    /// 不做「时间戳覆盖」：手机与桌面可能都有各自的进度，谁读得更靠后就以谁为准，
    /// 这样两边都不会把对方的进度往回拖。返回值里 `accepted` 表示本次回写是否生效。
    pub fn merge_remote_progress(
        &self,
        comic_id: i64,
        page: u32,
        read: bool,
    ) -> Result<ProgressMerge, LibraryError> {
        let current = self.progress_of(comic_id)?;
        let merged_page = current.current_page.max(page).max(1);
        let merged_read = current.read || read;
        let accepted = page >= current.current_page;
        self.set_progress(comic_id, merged_page, merged_read)?;
        let state = self.progress_of(comic_id)?;
        Ok(ProgressMerge {
            current_page: state.current_page,
            read: state.read,
            accepted,
            reason: if accepted { "applied" } else { "kept_newer" },
        })
    }

    /// 设置阅读进度（页数会被钳制到 [1, 总页数]；读完最后一页自动标记已读）。
    pub fn set_progress(&self, comic_id: i64, page: u32, read: bool) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        let page_count: i64 = connection
            .query_row(
                "SELECT COALESCE(ci.num_pages, 0) FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| row.get(0),
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))?;
        let clamped = page.max(1).min(page_count.max(1) as u32) as i64;
        let finished = read || (page_count > 0 && clamped >= page_count);
        connection.execute(
            "UPDATE comic_info SET current_page = ?1, read = ?2, has_been_opened = 1, last_time_opened = ?3
             WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?4)",
            rusqlite::params![clamped, i64::from(finished), comic_core::clock::SystemClock.now_unix(), comic_id],
        )?;
        Ok(())
    }

    /// 「继续阅读」（LIB-17 的顶部横幅）：已打开但没读完的漫画，按最近打开倒序取前 `limit` 部。
    ///
    /// `limit = 0` 表示不限制（与 [`crate::query::SearchQuery::limit`] 同口径）。
    pub fn continue_reading(
        &self,
        limit: u32,
    ) -> Result<Vec<crate::query::ComicRow>, LibraryError> {
        self.search(&crate::query::SearchQuery {
            filter: crate::query::LibraryFilter::InProgress,
            sort: crate::query::SortKey::LastOpened,
            direction: crate::query::SortDirection::Desc,
            limit,
            ..crate::query::SearchQuery::default()
        })
    }

    /// 设置评分（0–5，允许半星）；0 表示未评分。
    pub fn set_rating(&self, comic_id: i64, rating: f64) -> Result<(), LibraryError> {
        if !(0.0..=5.0).contains(&rating) {
            return Err(LibraryError::Invalid(format!(
                "评分必须在 0–5 之间: {rating}"
            )));
        }
        let connection = self.connection()?;
        connection.execute(
            "UPDATE comic_info SET rating = ?1
             WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?2)",
            rusqlite::params![rating, comic_id],
        )?;
        Ok(())
    }

    /// 标记已读 / 未读（标记未读不会清空进度）。
    pub fn set_read(&self, comic_id: i64, read: bool) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE comic_info SET read = ?1 WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?2)",
            rusqlite::params![i64::from(read), comic_id],
        )?;
        Ok(())
    }

    pub fn reading_state(&self, comic_id: i64) -> Result<ReadingState, LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT ci.read, ci.current_page, ci.rating
                 FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
                 WHERE c.id = ?1",
                [comic_id],
                |row| {
                    Ok(ReadingState {
                        read: row.get::<_, i64>(0)? != 0,
                        current_page: row.get::<_, i64>(1)? as u32,
                        rating: row.get(2)?,
                    })
                },
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))
    }

    /// 把阅读器独立状态库里的进度与阅读账本合并进库（按内容哈希匹配）。
    ///
    /// 进度取更靠后的页码、已读取或；账本（打开次数 / 阅读秒数）取最大值——阅读器是
    /// 账本的唯一累加方，库这边只做单调合并，避免旧状态库把新值冲小。
    ///
    /// `only_hash`：只对账这一本（阅读器每次发进度通知时带的就是它）；`None` = 全量对账
    /// （打开库时补一次）。两个性能要点（2026-10-02）：
    /// - 单条 `UPDATE` 自带「只在真的变大时才写」的条件，重复对账不会重写整表；
    /// - 循环包在一个事务里，避免「一行一个隐式事务 + WAL 帧」的写放大。
    pub fn sync_from_reader_state(
        &self,
        reader_state_db: &Path,
        only_hash: Option<&str>,
    ) -> Result<u32, LibraryError> {
        if !reader_state_db.exists() {
            return Ok(0);
        }
        let reader = rusqlite::Connection::open(reader_state_db)
            .map_err(|err| LibraryError::Database(err.to_string()))?;
        // 账本列是 0.1.15 才加的：旧状态库还没有这两列，检测到就用 0 占位（不写对方的库）。
        let has_ledger: bool = reader
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('reader_state')
                 WHERE name IN ('open_count', 'reading_seconds')",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count == 2)
            .unwrap_or(false);
        let ledger_columns = if has_ledger {
            "open_count, reading_seconds"
        } else {
            "0, 0"
        };
        // 逐页尺寸缓存是 2026-10-09 才加的列（docs/12 R11 第②步）：旧状态库没有就跳过。
        let has_page_sizes: bool = reader
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('reader_state')
                 WHERE name = 'page_sizes'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count == 1)
            .unwrap_or(false);
        let page_sizes_column = if has_page_sizes { "page_sizes" } else { "''" };
        // 手动跨页标记（docs/06 READ-05）同样是 2026-10-09 才加的列：旧状态库没有就跳过。
        let has_wide_overrides: bool = reader
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('reader_state')
                 WHERE name = 'wide_page_overrides'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count == 1)
            .unwrap_or(false);
        let wide_overrides_column = if has_wide_overrides {
            "wide_page_overrides"
        } else {
            "''"
        };
        let mut statement = reader
            .prepare(&format!(
                "SELECT hash, current_page, read, last_time_opened, {ledger_columns},
                        {page_sizes_column}, {wide_overrides_column}
                 FROM reader_state
                 WHERE (?1 IS NULL OR hash = ?1)"
            ))
            .map_err(|err| LibraryError::Database(err.to_string()))?;
        let rows = statement
            .query_map([only_hash], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                ))
            })
            .map_err(|err| LibraryError::Database(err.to_string()))?;

        let mut updated = 0u32;
        let connection = self.connection()?;
        let transaction = connection
            .unchecked_transaction()
            .map_err(|err| LibraryError::Database(err.to_string()))?;
        for row in rows {
            let (hash, page, read, opened_at, open_count, reading_seconds, page_sizes, overrides) =
                row.map_err(|err| LibraryError::Database(err.to_string()))?;
            // 「只在真的变大时才写」：全量对账时绝大多数行都没变，条件命中就整行跳过，
            // 不再产生无意义的 WAL 写入。
            let changed = transaction.execute(
                "UPDATE comic_info
                 SET current_page = MAX(current_page, ?1),
                     read = MAX(read, ?2),
                     has_been_opened = 1,
                     last_time_opened = COALESCE(?3, last_time_opened),
                     open_count = MAX(open_count, ?5),
                     reading_seconds = MAX(reading_seconds, ?6)
                 WHERE hash = ?4
                   AND (current_page < ?1
                        OR read < ?2
                        OR has_been_opened = 0
                        OR (last_time_opened IS NULL AND ?3 IS NOT NULL)
                        OR open_count < ?5
                        OR reading_seconds < ?6)",
                rusqlite::params![page, read, opened_at, hash, open_count, reading_seconds],
            )?;
            updated += changed as u32;
            // 逐页尺寸 + 手动跨页标记（docs/12 R11 第②步 / docs/06 READ-05）：阅读器有数据
            // 就重建 page_index，供 ComicInfo <Pages> 写回；两边都空就不动已有的行。
            if (!page_sizes.trim().is_empty() || !overrides.trim().is_empty())
                && let Some(comic_info_id) = transaction
                    .query_row(
                        "SELECT id FROM comic_info WHERE hash = ?1",
                        [&hash],
                        |row| row.get::<_, i64>(0),
                    )
                    .ok()
            {
                write_page_index(&transaction, comic_info_id, &page_sizes, &overrides)?;
            }
        }
        transaction
            .commit()
            .map_err(|err| LibraryError::Database(err.to_string()))?;
        Ok(updated)
    }
}

/// 把阅读器状态库里的逐页尺寸（JSON `[[w,h],…]`，`null` = 探测失败）与手动跨页标记
/// （JSON `{"12":true}`，`docs/06` READ-05）写进 `page_index`。
///
/// `is_double_page` = 手动标记优先，其次「宽 > 高」（与阅读器 `wide_pages::detect` 同一口径，
/// 两处都改时必须一起改）。尺寸读完不懂就跳过（不猜、不清旧数据）；没有尺寸但被手动标记为
/// 跨页的页也落一行（宽高留空）。
fn write_page_index(
    transaction: &rusqlite::Transaction<'_>,
    comic_info_id: i64,
    page_sizes_json: &str,
    overrides_json: &str,
) -> Result<(), LibraryError> {
    let sizes = match serde_json::from_str::<Vec<Option<(u32, u32)>>>(page_sizes_json) {
        Ok(sizes) => sizes,
        Err(_) if !page_sizes_json.trim().is_empty() => return Ok(()),
        Err(_) => Vec::new(),
    };
    let overrides = serde_json::from_str::<std::collections::HashMap<u32, bool>>(overrides_json)
        .unwrap_or_default();
    transaction.execute(
        "DELETE FROM page_index WHERE comic_info_id = ?1",
        [comic_info_id],
    )?;
    for (index, size) in sizes.iter().enumerate() {
        let page = index as u32 + 1;
        insert_page_index_row(
            transaction,
            comic_info_id,
            page,
            *size,
            overrides.get(&page).copied(),
        )?;
    }
    // 尺寸数组更短（还没探到这一页），但被手动标记为跨页：也落一行（宽高留空）。
    // 数组内的页（含 null）第一轮已经处理过，不能重复插（主键 (comic_info_id, page)）。
    for (page, is_wide) in &overrides {
        if *page == 0 || !*is_wide || (*page as usize) <= sizes.len() {
            continue;
        }
        insert_page_index_row(transaction, comic_info_id, *page, None, Some(true))?;
    }
    Ok(())
}

/// 写一行 `page_index`：没有有效尺寸且没被手动标记为跨页的页不落行。
fn insert_page_index_row(
    transaction: &rusqlite::Transaction<'_>,
    comic_info_id: i64,
    page: u32,
    size: Option<(u32, u32)>,
    forced: Option<bool>,
) -> Result<(), LibraryError> {
    let size = size.filter(|(width, height)| *width > 0 && *height > 0);
    if size.is_none() && forced != Some(true) {
        return Ok(());
    }
    let is_double_page =
        forced.unwrap_or_else(|| size.is_some_and(|(width, height)| width > height));
    transaction.execute(
        "INSERT INTO page_index (comic_info_id, page, width, height, is_double_page)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![
            comic_info_id,
            i64::from(page),
            size.map(|(width, _)| i64::from(width)),
            size.map(|(_, height)| i64::from(height)),
            i64::from(is_double_page),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn seeded() -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        (dir, store)
    }

    fn write_cbz(dir: &Path, name: &str, pages: u32) -> PathBuf {
        use std::io::Write;
        let path = dir.join(name);
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        for page in 1..=pages {
            writer
                .start_file(
                    format!("{page:03}.png"),
                    zip::write::SimpleFileOptions::default(),
                )
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([40, 60, 80, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("写图片");
        }
        writer.finish().expect("收尾");
        path
    }

    #[test]
    fn progress_is_clamped_and_marks_read_at_last_page() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "book.cbz", 4);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic = store.list_comics(1).expect("列表")[0].id;

        store.set_progress(comic, 99, false).expect("设置进度");
        let state = store.reading_state(comic).expect("状态");
        assert_eq!(state.current_page, 4, "应钳制到最后一页");
        assert!(state.read, "读完最后一页自动标记已读");
    }

    #[test]
    fn remote_progress_merges_by_taking_the_larger_page() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "book.cbz", 20);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic = store.list_comics(1).expect("列表")[0].id;

        // 桌面端已读到第 12 页，手机回写第 5 页：保留 12，标记未采纳
        store.set_progress(comic, 12, false).expect("桌面进度");
        let merge = store.merge_remote_progress(comic, 5, false).expect("合并");
        assert_eq!(merge.current_page, 12);
        assert!(!merge.accepted);
        assert_eq!(merge.reason, "kept_newer");

        // 手机读到第 15 页：采纳并写库
        let merge = store.merge_remote_progress(comic, 15, false).expect("合并");
        assert_eq!(merge.current_page, 15);
        assert!(merge.accepted);
        assert_eq!(merge.reason, "applied");
        assert_eq!(store.progress_of(comic).expect("进度").current_page, 15);

        // 已读标记取或：任一端读完都算读完
        let merge = store.merge_remote_progress(comic, 3, true).expect("合并");
        assert!(merge.read);
    }

    #[test]
    fn rating_is_validated_and_stored() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "book.cbz", 2);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic = store.list_comics(1).expect("列表")[0].id;

        store.set_rating(comic, 4.5).expect("评分");
        assert_eq!(store.reading_state(comic).expect("状态").rating, 4.5);
        assert!(matches!(
            store.set_rating(comic, 9.0),
            Err(LibraryError::Invalid(_))
        ));
    }

    #[test]
    fn concurrent_writes_are_serialized_by_the_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = std::sync::Arc::new(LibraryStore::create(dir.path(), "测试库").expect("建库"));
        write_cbz(dir.path(), "book.cbz", 3);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic_id = store.list_comics(1).expect("列表")[0].id;

        let mut handles = Vec::new();
        for worker in 0..8 {
            let store = std::sync::Arc::clone(&store);
            handles.push(std::thread::spawn(move || {
                for index in 0..25 {
                    let rating = ((worker * 25 + index) % 10) as f64 / 2.0;
                    store.set_rating(comic_id, rating).expect("并发评分");
                    store.set_progress(comic_id, 1, false).expect("并发进度");
                }
            }));
        }
        for handle in handles {
            handle.join().expect("线程");
        }
        // 库锁没有死锁/丢写：最后一次写入可见且类型正确
        let state = store.reading_state(comic_id).expect("状态");
        assert!((0.0..=5.0).contains(&state.rating));
        assert_eq!(state.current_page, 1);
    }

    #[test]
    fn marks_read_and_unread_without_losing_progress() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "book.cbz", 6);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic = store.list_comics(1).expect("列表")[0].id;

        store.set_progress(comic, 3, false).expect("进度");
        store.set_read(comic, true).expect("标记已读");
        assert!(store.reading_state(comic).expect("状态").read);
        store.set_read(comic, false).expect("取消已读");
        let state = store.reading_state(comic).expect("状态");
        assert!(!state.read);
        assert_eq!(state.current_page, 3, "未读不应清空进度");
    }

    /// LIB-17 顶部横幅的数据源：只列「在读」，可限制条数。
    #[test]
    fn continue_reading_lists_only_unfinished_comics() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "a.cbz", 6);
        write_cbz(dir.path(), "b.cbz", 8);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comics = store.list_comics(10).expect("列表");
        let id_of = |name: &str| {
            comics
                .iter()
                .find(|row| row.file_name == name)
                .expect("存在")
                .id
        };
        store.set_progress(id_of("a.cbz"), 2, false).expect("进度");
        store.set_progress(id_of("b.cbz"), 3, false).expect("进度");
        store.set_read(id_of("b.cbz"), true).expect("读完");

        let rows = store.continue_reading(10).expect("继续阅读");
        assert_eq!(rows.len(), 1, "已读的不再出现在继续阅读里");
        assert_eq!(rows[0].id, id_of("a.cbz"));
        assert_eq!(rows[0].current_page, 2);

        assert_eq!(store.continue_reading(0).expect("不限条数").len(), 1);
    }

    #[test]
    fn syncs_progress_from_reader_state_database() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "book.cbz", 10);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic = store.list_comics(1).expect("列表")[0].id;
        let hash: String = {
            let connection = store.connection().expect("连接");
            connection
                .query_row(
                    "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                    [comic],
                    |row| row.get(0),
                )
                .expect("哈希")
        };

        // 构造阅读器状态库
        let reader_db = dir.path().join("reader-state.db");
        let reader = rusqlite::Connection::open(&reader_db).expect("打开阅读器库");
        reader
            .execute_batch(
                "CREATE TABLE reader_state (hash TEXT PRIMARY KEY, current_page INTEGER, read INTEGER, last_time_opened INTEGER);",
            )
            .expect("建表");
        reader
            .execute(
                "INSERT INTO reader_state (hash, current_page, read, last_time_opened) VALUES (?1, 7, 0, 1234)",
                [&hash],
            )
            .expect("写入");

        let updated = store
            .sync_from_reader_state(&reader_db, None)
            .expect("同步");
        assert_eq!(updated, 1, "应更新一条");
        let state = store.reading_state(comic).expect("状态");
        assert_eq!(state.current_page, 7, "应取阅读器里的进度");

        // 旧状态库没有账本列：同步照常进行，账本保持默认 0
        let ledger: (i64, i64) = {
            let connection = store.connection().expect("连接");
            connection
                .query_row(
                    "SELECT ci.open_count, ci.reading_seconds FROM comic c
                     JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                    [comic],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .expect("账本")
        };
        assert_eq!(ledger, (0, 0), "没有账本列时按 0 处理");

        // 补上账本列再同步：打开次数与阅读秒数按 hash 对账
        reader
            .execute_batch(
                "ALTER TABLE reader_state ADD COLUMN open_count INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE reader_state ADD COLUMN reading_seconds INTEGER NOT NULL DEFAULT 0;",
            )
            .expect("补列");
        reader
            .execute(
                "UPDATE reader_state SET open_count = 4, reading_seconds = 900 WHERE hash = ?1",
                [&hash],
            )
            .expect("写账本");
        store
            .sync_from_reader_state(&reader_db, None)
            .expect("再同步");
        let ledger: (i64, i64) = {
            let connection = store.connection().expect("连接");
            connection
                .query_row(
                    "SELECT ci.open_count, ci.reading_seconds FROM comic c
                     JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                    [comic],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .expect("账本")
        };
        assert_eq!(ledger, (4, 900));

        // 账本取最大值：旧状态库（数值更小）不能把库里的值冲小
        reader
            .execute(
                "UPDATE reader_state SET open_count = 1, reading_seconds = 60 WHERE hash = ?1",
                [&hash],
            )
            .expect("回退账本");
        store
            .sync_from_reader_state(&reader_db, None)
            .expect("三同步");
        let ledger: (i64, i64) = {
            let connection = store.connection().expect("连接");
            connection
                .query_row(
                    "SELECT ci.open_count, ci.reading_seconds FROM comic c
                     JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                    [comic],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .expect("账本")
        };
        assert_eq!(ledger, (4, 900), "单调合并");
    }

    /// 逐页尺寸对账（`docs/12` R11 第②步）：阅读器探测过的尺寸搬进 `page_index`，
    /// 宽 > 高标成跨页；`null` 页跳过；空缓存不清旧数据；重复对账幂等。
    #[test]
    fn syncs_page_sizes_into_page_index() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "book.cbz", 3);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic = store.list_comics(1).expect("列表")[0].id;
        let hash: String = {
            let connection = store.connection().expect("连接");
            connection
                .query_row(
                    "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                    [comic],
                    |row| row.get(0),
                )
                .expect("哈希")
        };

        let reader_db = dir.path().join("reader-state.db");
        let reader = rusqlite::Connection::open(&reader_db).expect("打开阅读器库");
        reader
            .execute_batch(
                "CREATE TABLE reader_state (hash TEXT PRIMARY KEY, current_page INTEGER, read INTEGER,
                    last_time_opened INTEGER, open_count INTEGER NOT NULL DEFAULT 0,
                    reading_seconds INTEGER NOT NULL DEFAULT 0, page_sizes TEXT NOT NULL DEFAULT '');",
            )
            .expect("建表");
        reader
            .execute(
                "INSERT INTO reader_state (hash, current_page, read, last_time_opened, page_sizes)
                 VALUES (?1, 1, 0, 1234, '[[1600,2400],[3200,2400],null]')",
                [&hash],
            )
            .expect("写入");

        store
            .sync_from_reader_state(&reader_db, None)
            .expect("同步");
        let pages = store.page_index(comic).expect("逐页索引");
        assert_eq!(pages.len(), 2, "null 页跳过");
        assert_eq!(
            (pages[0].page, pages[0].width, pages[0].height),
            (1, Some(1600), Some(2400))
        );
        assert!(!pages[0].is_double_page, "竖版单页");
        assert_eq!(
            (pages[1].page, pages[1].width, pages[1].height),
            (2, Some(3200), Some(2400))
        );
        assert!(pages[1].is_double_page, "宽 > 高 = 横向跨页");

        // 重复对账幂等（先删旧行再按缓存重建）
        store
            .sync_from_reader_state(&reader_db, None)
            .expect("再同步");
        assert_eq!(store.page_index(comic).expect("逐页索引").len(), 2);

        // 阅读器还没探过（空缓存）时不动已有行
        reader
            .execute(
                "UPDATE reader_state SET page_sizes = '' WHERE hash = ?1",
                [&hash],
            )
            .expect("清缓存");
        store
            .sync_from_reader_state(&reader_db, None)
            .expect("三同步");
        assert_eq!(
            store.page_index(comic).expect("逐页索引").len(),
            2,
            "空缓存不清旧数据"
        );
    }

    /// 手动跨页标记对账（`docs/06` READ-05）：覆盖优先于「宽 > 高」；尺寸缺失也能标。
    #[test]
    fn syncs_manual_wide_page_overrides_into_page_index() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "book.cbz", 3);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic = store.list_comics(1).expect("列表")[0].id;
        let hash: String = {
            let connection = store.connection().expect("连接");
            connection
                .query_row(
                    "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                    [comic],
                    |row| row.get(0),
                )
                .expect("哈希")
        };

        let reader_db = dir.path().join("reader-state.db");
        let reader = rusqlite::Connection::open(&reader_db).expect("打开阅读器库");
        reader
            .execute_batch(
                "CREATE TABLE reader_state (hash TEXT PRIMARY KEY, current_page INTEGER, read INTEGER,
                    last_time_opened INTEGER, open_count INTEGER NOT NULL DEFAULT 0,
                    reading_seconds INTEGER NOT NULL DEFAULT 0, page_sizes TEXT NOT NULL DEFAULT '',
                    wide_page_overrides TEXT NOT NULL DEFAULT '');",
            )
            .expect("建表");
        reader
            .execute(
                "INSERT INTO reader_state (hash, current_page, read, last_time_opened, page_sizes,
                    wide_page_overrides)
                 VALUES (?1, 1, 0, 1234, '[[1600,2400],[3200,2400],null]',
                    '{\"1\":true,\"2\":false,\"3\":true}')",
                [&hash],
            )
            .expect("写入");

        store
            .sync_from_reader_state(&reader_db, None)
            .expect("同步");
        let pages = store.page_index(comic).expect("逐页索引");
        assert_eq!(pages.len(), 3, "第 3 页没有尺寸但被手动标记，也要落行");
        assert!(
            pages[0].is_double_page,
            "竖版页手动标成跨页：覆盖优先于启发式"
        );
        assert!(!pages[1].is_double_page, "横向页手动取消：覆盖优先于启发式");
        assert!(pages[2].is_double_page && pages[2].width.is_none());
    }

    /// 定向对账只碰这一本；没有变化的行不重写（2026-10-02 的写放大修复）。
    #[test]
    fn targeted_sync_touches_one_row_and_skips_unchanged_ones() {
        let (dir, store) = seeded();
        write_cbz(dir.path(), "a.cbz", 10);
        // 页数不同 → 文件内容不同 → 哈希不同（同内容的两个文件会撞哈希）
        write_cbz(dir.path(), "b.cbz", 8);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comics = store.list_comics(10).expect("列表");
        let id_of = |name: &str| {
            comics
                .iter()
                .find(|row| row.file_name == name)
                .expect("存在")
                .id
        };
        let hash_of = |comic_id: i64| -> String {
            let connection = store.connection().expect("连接");
            connection
                .query_row(
                    "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                    [comic_id],
                    |row| row.get(0),
                )
                .expect("哈希")
        };
        let (comic_a, comic_b) = (id_of("a.cbz"), id_of("b.cbz"));
        let (hash_a, hash_b) = (hash_of(comic_a), hash_of(comic_b));

        let reader_db = dir.path().join("reader-state.db");
        let reader = rusqlite::Connection::open(&reader_db).expect("打开阅读器库");
        reader
            .execute_batch(
                "CREATE TABLE reader_state (hash TEXT PRIMARY KEY, current_page INTEGER, read INTEGER,
                                            last_time_opened INTEGER, open_count INTEGER, reading_seconds INTEGER);",
            )
            .expect("建表");
        for (hash, page) in [(&hash_a, 7), (&hash_b, 9)] {
            reader
                .execute(
                    "INSERT INTO reader_state (hash, current_page, read, last_time_opened, open_count, reading_seconds)
                     VALUES (?1, ?2, 0, 1234, 1, 60)",
                    rusqlite::params![hash, page],
                )
                .expect("写入");
        }

        // 定向：只更新 a，b 一点没动
        let updated = store
            .sync_from_reader_state(&reader_db, Some(&hash_a))
            .expect("定向同步");
        assert_eq!(updated, 1, "只应更新 a");
        assert_eq!(
            store.reading_state(comic_a).expect("a").current_page,
            7,
            "a 取阅读器进度"
        );
        assert_eq!(
            store.reading_state(comic_b).expect("b").current_page,
            1,
            "b 不该被碰"
        );

        // 再同步一次：值没变，一行都不该写
        let updated = store
            .sync_from_reader_state(&reader_db, Some(&hash_a))
            .expect("重复同步");
        assert_eq!(updated, 0, "没有变化的行不重写（写放大）");

        // 全量：只剩 b 需要更新
        let updated = store
            .sync_from_reader_state(&reader_db, None)
            .expect("全量对账");
        assert_eq!(updated, 1, "全量对账只写变化的那一行");
        assert_eq!(store.reading_state(comic_b).expect("b").current_page, 9);
    }
}
