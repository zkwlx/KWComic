//! 磁盘交付缓存：把交付过的页面落盘，第二次打开同一本书或回看旧页时直接命中。
//!
//! 数据来源：`ReaderRenderer` 交付成功的字节 + 完整 `comic://` 缓存键。
//! 消费方：`ReaderRenderer::render`（命中即返回，不再解码/缩放/编码）与阅读器设置面板（占用/清空）。
//!
//! 设计要点（见 `docs/04` 第 7 节）：
//! - **键**：`comic://` URL 的规范字符串（含内容哈希、页、目标尺寸、滤镜、质量、缩放算法）；
//!   文件内容变了哈希就变，旧条目不会再命中，最后被 LRU 淘汰。
//! - **文件**：`<缓存目录>/reader/pages/<哈希前 2 位>/<哈希>`，先写 `.tmp` 再原子改名。
//! - **写入**：交给后台线程，渲染路径只做一次 channel send，不阻塞交付。
//! - **索引**：同目录的 SQLite（key / file / bytes / content_type / used_tick）。
//!   `used_tick` 是自增的「最近使用」计数器，不是时间戳：同一秒内连续翻页也能排出确定顺序
//!   （墙钟在快速翻页时分辨率不够，会让 LRU 变成随机淘汰）。
//! - **预算**：设置 `pageCacheMb`（0 = 关闭并清空）；超出预算只淘汰「刚好够」的最旧条目。
//! - **缓存坏了不算错误**：索引里指向已丢失文件的条目在开库时直接丢掉（缓存可再生）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use comic_desktop::protocol::RenderedBytes;
use rusqlite::{Connection, OptionalExtension};
use sha1::{Digest, Sha1};

/// 缓存占用快照（设置面板显示用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageCacheStats {
    pub bytes: u64,
    pub capacity_bytes: u64,
    pub entries: u64,
}

/// 取下一个 LRU 序号（1 起）。
const NEXT_TICK: &str = "(SELECT COALESCE(MAX(used_tick), 0) + 1 FROM page_cache)";

/// 一次写入任务：字节已经在渲染线程生成，后台线程只负责落盘 + 记账。
struct StoreJob {
    key: String,
    bytes: Arc<Vec<u8>>,
    content_type: String,
}

/// 后台任务。
enum Job {
    Store(StoreJob),
    /// 预算变化后重新裁剪。
    Trim,
}

struct Inner {
    /// 读路径（get/stats/clear）与写线程共用；单连接 + Mutex，单次操作只有几毫秒。
    index: Mutex<Connection>,
    capacity_bytes: AtomicU64,
    writer: Sender<Job>,
    files_dir: PathBuf,
}

/// 磁盘交付缓存句柄；调用方持有 `Option<Arc<PageDiskCache>>`，`None` = 该功能关闭。
pub struct PageDiskCache {
    inner: Arc<Inner>,
}

impl PageDiskCache {
    /// 打开（或创建）缓存。`capacity_bytes == 0` 返回 `None`（关闭：不读也不写）。
    ///
    /// 索引打不开（目录不可写、库损坏）时返回 `Err`，由调用方降级为「没有磁盘缓存」。
    pub fn open(
        db_path: &Path,
        files_dir: &Path,
        capacity_bytes: u64,
    ) -> Result<Option<Self>, String> {
        if capacity_bytes == 0 {
            return Ok(None);
        }
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        std::fs::create_dir_all(files_dir).map_err(|err| err.to_string())?;
        let connection = Connection::open(db_path).map_err(|err| err.to_string())?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS page_cache (
                     key          TEXT PRIMARY KEY,
                     file         TEXT NOT NULL,
                     bytes        INTEGER NOT NULL,
                     content_type TEXT NOT NULL,
                     used_tick    INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS page_cache_lru ON page_cache(used_tick);",
            )
            .map_err(|err| err.to_string())?;
        // 索引里指向已丢失文件的条目直接丢掉（缓存被系统清理过，或上次写入中断）
        let stale: Vec<String> = connection
            .prepare("SELECT key, file FROM page_cache")
            .and_then(|mut statement| {
                let rows = statement.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                Ok(rows
                    .filter_map(Result::ok)
                    .filter(|(_, file)| !Path::new(file).exists())
                    .map(|(key, _)| key)
                    .collect())
            })
            .unwrap_or_default();
        for key in &stale {
            let _ = connection.execute("DELETE FROM page_cache WHERE key = ?1", [key]);
        }

        let (writer, receiver) = channel::<Job>();
        let inner = Arc::new(Inner {
            index: Mutex::new(connection),
            capacity_bytes: AtomicU64::new(capacity_bytes),
            writer,
            files_dir: files_dir.to_path_buf(),
        });
        let writer_inner = Arc::clone(&inner);
        std::thread::Builder::new()
            .name("page-cache-writer".to_string())
            .spawn(move || writer_loop(&writer_inner, &receiver))
            .map_err(|err| err.to_string())?;
        Ok(Some(Self { inner }))
    }

    /// 命中：读文件并把该条目标记为「最近使用」；文件丢了就顺手清掉索引。
    pub fn get(&self, key: &str) -> Option<RenderedBytes> {
        let index = self.inner.index.lock().ok()?;
        let row: Option<(String, String)> = index
            .query_row(
                "SELECT file, content_type FROM page_cache WHERE key = ?1",
                [key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let (file, content_type) = row?;
        match std::fs::read(&file) {
            Ok(bytes) => {
                let _ = index.execute(
                    &format!("UPDATE page_cache SET used_tick = {NEXT_TICK} WHERE key = ?1"),
                    [key],
                );
                Some(RenderedBytes {
                    bytes,
                    content_type,
                })
            }
            Err(_) => {
                let _ = index.execute("DELETE FROM page_cache WHERE key = ?1", [key]);
                None
            }
        }
    }

    /// 写入（后台线程落盘；线程退出时静默放弃——缓存是尽力而为）。
    pub fn put(&self, key: &str, rendered: &RenderedBytes) {
        let _ = self.inner.writer.send(Job::Store(StoreJob {
            key: key.to_string(),
            bytes: Arc::new(rendered.bytes.clone()),
            content_type: rendered.content_type.clone(),
        }));
    }

    /// 当前占用与预算。
    pub fn stats(&self) -> PageCacheStats {
        let capacity_bytes = self.inner.capacity_bytes.load(Ordering::SeqCst);
        let Some(index) = self.inner.index.lock().ok() else {
            return PageCacheStats {
                bytes: 0,
                capacity_bytes,
                entries: 0,
            };
        };
        let row: Option<(i64, i64)> = index
            .query_row(
                "SELECT COALESCE(SUM(bytes), 0), COUNT(*) FROM page_cache",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok();
        let (bytes, entries) = row.unwrap_or((0, 0));
        PageCacheStats {
            bytes: bytes.max(0) as u64,
            capacity_bytes,
            entries: entries.max(0) as u64,
        }
    }

    /// 调整预算；调小后按 LRU 裁剪，0 = 关闭并清空。
    pub fn set_capacity(&self, capacity_bytes: u64) {
        self.inner
            .capacity_bytes
            .store(capacity_bytes, Ordering::SeqCst);
        if capacity_bytes == 0 {
            let _ = self.clear();
            return;
        }
        let _ = self.inner.writer.send(Job::Trim);
    }

    /// 清空缓存（同步执行），返回释放的字节数。
    pub fn clear(&self) -> u64 {
        let Some(index) = self.inner.index.lock().ok() else {
            return 0;
        };
        let files: Vec<(String, i64)> = index
            .prepare("SELECT file, bytes FROM page_cache")
            .and_then(|mut statement| {
                let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
                rows.collect()
            })
            .unwrap_or_default();
        let freed: u64 = files.iter().map(|(_, bytes)| (*bytes).max(0) as u64).sum();
        for (file, _) in &files {
            let _ = std::fs::remove_file(file);
        }
        let _ = index.execute("DELETE FROM page_cache", []);
        drop(index);
        // 目录整体清掉再建：顺带回收写入中断留下的临时文件
        let _ = std::fs::remove_dir_all(&self.inner.files_dir);
        let _ = std::fs::create_dir_all(&self.inner.files_dir);
        freed
    }
}

/// 后台写入线程：落盘、记账、按需裁剪。
fn writer_loop(inner: &Arc<Inner>, receiver: &Receiver<Job>) {
    while let Ok(job) = receiver.recv() {
        if let Job::Store(store) = job {
            store_entry(inner, &inner.files_dir, store);
        }
        evict_to_capacity(inner);
    }
}

fn store_entry(inner: &Inner, files_dir: &Path, store: StoreJob) {
    let file = cache_file(files_dir, &store.key);
    let Some(parent) = file.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let temp = file.with_extension("tmp");
    if std::fs::write(&temp, store.bytes.as_slice()).is_err() {
        return;
    }
    if std::fs::rename(&temp, &file).is_err() {
        let _ = std::fs::remove_file(&temp);
        return;
    }
    let Ok(index) = inner.index.lock() else {
        return;
    };
    if index
        .execute(
            &format!(
                "INSERT INTO page_cache (key, file, bytes, content_type, used_tick)
                 VALUES (?1, ?2, ?3, ?4, {NEXT_TICK})
                 ON CONFLICT(key) DO UPDATE SET
                     file = excluded.file, bytes = excluded.bytes,
                     content_type = excluded.content_type, used_tick = excluded.used_tick"
            ),
            rusqlite::params![
                store.key,
                file.to_string_lossy(),
                store.bytes.len() as i64,
                store.content_type
            ],
        )
        .is_err()
    {
        let _ = std::fs::remove_file(&file);
    }
}

/// 超出预算时按「最久未用」淘汰：只删到刚好不超预算为止（按 64 条一批取，删够就停）。
fn evict_to_capacity(inner: &Inner) {
    let capacity = inner.capacity_bytes.load(Ordering::SeqCst) as i64;
    let Ok(index) = inner.index.lock() else {
        return;
    };
    loop {
        let total: i64 = index
            .query_row(
                "SELECT COALESCE(SUM(bytes), 0) FROM page_cache",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if total <= capacity {
            return;
        }
        let mut over = total - capacity;
        let batch: Vec<(String, String, i64)> = index
            .prepare("SELECT key, file, bytes FROM page_cache ORDER BY used_tick ASC LIMIT 64")
            .and_then(|mut statement| {
                let rows =
                    statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
                rows.collect()
            })
            .unwrap_or_default();
        if batch.is_empty() {
            return;
        }
        for (key, file, bytes) in &batch {
            if over <= 0 {
                return;
            }
            let _ = std::fs::remove_file(file);
            let _ = index.execute("DELETE FROM page_cache WHERE key = ?1", [key]);
            over -= (*bytes).max(0);
        }
    }
}

/// 页文件路径：`<哈希前 2 位>/<sha1(缓存键)>`。
fn cache_file(files_dir: &Path, key: &str) -> PathBuf {
    let digest = Sha1::digest(key.as_bytes());
    let hash: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    files_dir.join(&hash[..2]).join(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(bytes: &[u8]) -> RenderedBytes {
        RenderedBytes {
            bytes: bytes.to_vec(),
            content_type: "image/jpeg".to_string(),
        }
    }

    fn open(dir: &Path, capacity: u64) -> PageDiskCache {
        PageDiskCache::open(&dir.join("page-cache.db"), &dir.join("pages"), capacity)
            .expect("打开缓存")
            .expect("容量 > 0 应启用")
    }

    /// 只读判断某个键是否在索引里（不更新 LRU 顺序）。
    fn contains(cache: &PageDiskCache, key: &str) -> bool {
        let Ok(index) = cache.inner.index.lock() else {
            return false;
        };
        index
            .query_row("SELECT 1 FROM page_cache WHERE key = ?1", [key], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// 等待后台写入线程达成条件（写入是异步的）。
    fn wait_for(cache: &PageDiskCache, predicate: impl Fn() -> bool) {
        for _ in 0..400 {
            if predicate() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("等待页缓存状态超时：{:?}", cache.stats());
    }

    /// 写入在后台线程：轮询到索引里出现期望条目数为止。
    fn wait_entries(cache: &PageDiskCache, expected: u64) {
        for _ in 0..400 {
            if cache.stats().entries == expected {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("等待写入超时：{:?}", cache.stats());
    }

    #[test]
    fn stores_and_reads_back_delivered_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = open(dir.path(), 8 * 1024 * 1024);
        cache.put("comic://page/f:abc/1?w=100&h=200", &rendered(b"hello-page"));
        wait_entries(&cache, 1);
        let hit = cache
            .get("comic://page/f:abc/1?w=100&h=200")
            .expect("应命中");
        assert_eq!(hit.bytes, b"hello-page");
        assert_eq!(hit.content_type, "image/jpeg");
        assert!(
            cache.get("comic://page/f:abc/2?w=100&h=200").is_none(),
            "不同键不应命中"
        );
        let stats = cache.stats();
        assert_eq!(stats.entries, 1);
        assert_eq!(stats.bytes, 10);
        assert_eq!(stats.capacity_bytes, 8 * 1024 * 1024);
    }

    #[test]
    fn evicts_only_what_is_needed_by_lru_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        // 每页 4 KB，预算 12 KB → 最多留 3 页
        let page = vec![7_u8; 4096];
        let cache = open(dir.path(), 12 * 1024);
        for index in 0..3 {
            cache.put(&format!("comic://page/f:abc/{index}"), &rendered(&page));
            wait_entries(&cache, index + 1);
        }
        // 把 0 号标记成「最近使用」，再写第 4 页 → 被淘汰的应是 1 号
        let _ = cache.get("comic://page/f:abc/0");
        cache.put("comic://page/f:abc/3", &rendered(&page));
        wait_for(&cache, || {
            contains(&cache, "comic://page/f:abc/3") && !contains(&cache, "comic://page/f:abc/1")
        });
        let stats = cache.stats();
        assert_eq!(stats.entries, 3, "只淘汰刚好够的条目：{stats:?}");
        assert_eq!(stats.bytes, 12 * 1024);
        assert!(
            contains(&cache, "comic://page/f:abc/0"),
            "0 号刚被访问过，不应被淘汰"
        );
        assert!(
            !contains(&cache, "comic://page/f:abc/1"),
            "1 号最久未用，应被淘汰"
        );
        assert!(contains(&cache, "comic://page/f:abc/3"), "新写入的应保留");
    }

    #[test]
    fn smaller_capacity_trims_existing_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let page = vec![3_u8; 4096];
        let cache = open(dir.path(), 16 * 1024);
        for index in 0..4 {
            cache.put(&format!("comic://page/f:abc/{index}"), &rendered(&page));
            wait_entries(&cache, index + 1);
        }
        cache.set_capacity(8 * 1024);
        for _ in 0..400 {
            if cache.stats().bytes <= 8 * 1024 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let stats = cache.stats();
        assert!(stats.bytes <= 8 * 1024, "应裁剪到新预算内：{stats:?}");
        assert_eq!(stats.capacity_bytes, 8 * 1024);
    }

    #[test]
    fn capacity_zero_disables_cache_and_clear_frees_space() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(
            PageDiskCache::open(&dir.path().join("a.db"), &dir.path().join("pages"), 0)
                .expect("应成功")
                .is_none(),
            "容量 0 表示关闭"
        );
        let cache = open(dir.path(), 8 * 1024 * 1024);
        cache.put("comic://page/f:abc/1", &rendered(b"0123456789"));
        wait_entries(&cache, 1);
        let freed = cache.clear();
        assert_eq!(freed, 10);
        assert_eq!(cache.stats().entries, 0);
        assert_eq!(cache.stats().bytes, 0);
        assert!(cache.get("comic://page/f:abc/1").is_none());
    }

    #[test]
    fn missing_file_is_dropped_from_index() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = open(dir.path(), 8 * 1024 * 1024);
        cache.put("comic://page/f:abc/1", &rendered(b"gone"));
        wait_entries(&cache, 1);
        // 模拟系统清理缓存目录
        std::fs::remove_dir_all(dir.path().join("pages")).expect("删页目录");
        std::fs::create_dir_all(dir.path().join("pages")).expect("重建页目录");
        assert!(
            cache.get("comic://page/f:abc/1").is_none(),
            "文件没了应算未命中"
        );
        assert_eq!(cache.stats().entries, 0, "索引里的死条目应被清掉");
    }

    #[test]
    fn reopening_keeps_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let cache = open(dir.path(), 8 * 1024 * 1024);
            cache.put("comic://page/f:abc/1", &rendered(b"keep"));
            wait_entries(&cache, 1);
        }
        let cache = open(dir.path(), 8 * 1024 * 1024);
        assert_eq!(cache.stats().entries, 1, "重新打开应保留缓存");
        assert_eq!(
            cache.get("comic://page/f:abc/1").expect("应命中").bytes,
            b"keep"
        );
    }
}
