//! 磁盘交付缓存（`docs/04` 第 7.4 节 / `docs/12` GAP-P0-4）。
//!
//! 目的：**第二次打开同一本书、翻回看过的页不再重新解码**。内存缓存只活在进程里，冷启动就全空。
//!
//! 字段/数据的角色：
//! - 数据来源：`reader::pages` 渲染成功的 RGBA 像素 + [`RenderKey`](super::pages::RenderKey) 的规范摘要；
//! - 初始化：`reader::app` 启动时按设置 `pageCacheMb` 打开（0 = 关闭）；
//! - 唯一写入方：本模块（后台写线程），读/清空/改预算也都在这里；
//! - 消费方：渲染工作线程（命中即直接交付，跳过解码/滤镜/缩放）与阅读器设置面板（已用/上限/条数）。
//!
//! 交付形态：这里是**未编码的 RGBA**（`docs/11` §3.3 不做 JPEG 往返），
//! 旧版缓存的是编码后的交付字节；两种格式不同、互相读会花屏，所以目录完全分开
//! （`<缓存根>/reader/rgba/`，旧版是 `<缓存根>/reader/pages/`）。
//!
//! 其它要点：文件先写 `.tmp` 再原子改名；索引用 SQLite（key/file/bytes/尺寸/used_tick）；
//! `used_tick` 是自增序号而不是墙钟（同一秒连续翻页也能排出确定顺序）；超预算时只淘汰刚好够的条目；
//! 缓存坏了不算错误（索引打不开就降级为「没有磁盘缓存」，死条目在命中时顺手清掉）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension};
use sha1::{Digest as _, Sha1};

/// 磁盘写队列的长度上限（条）。
///
/// 一条 4K 页的 RGBA 是 ~50 MB：无界队列在连翻时会攒下上 GB 的待写数据
/// （`docs/12` R10 实测 RSS 2.1 GB）。写不进去时**丢掉这次缓存写入**即可——
/// 页面还在内存缓存里，下次渲染会再尝试，`AGENTS.md` 的「无界队列一律视为 bug」。
const WRITE_QUEUE_CAPACITY: usize = 4;

/// 取下一个 LRU 序号（1 起）。
const NEXT_TICK: &str = "(SELECT COALESCE(MAX(used_tick), 0) + 1 FROM page_cache)";

#[cfg(test)]
mod tests;

/// 缓存占用快照（设置面板显示用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageCacheStats {
    pub bytes: u64,
    pub capacity_bytes: u64,
    pub entries: u64,
}

/// 命中结果：交付过的 RGBA 像素与像素尺寸。
///
/// 逻辑显示尺寸由调用方按 `scale` 反推（`display = 像素尺寸 / scale`），与渲染路径一致。
pub struct CachedPixels {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// 一次写入任务：像素已经在渲染线程生成，后台线程只负责落盘 + 记账。
struct StoreJob {
    digest: String,
    pixels: Arc<Vec<u8>>,
    width: u32,
    height: u32,
}

enum Job {
    Store(StoreJob),
    /// 预算变化后重新裁剪。
    Trim,
}

struct Inner {
    index: Mutex<Connection>,
    capacity_bytes: AtomicU64,
    writer: SyncSender<Job>,
    files_dir: PathBuf,
}

/// 磁盘交付缓存句柄（`Arc` 共享给渲染工作线程）。
pub struct DiskPageCache {
    inner: Arc<Inner>,
}

impl DiskPageCache {
    /// 打开（或创建）缓存；`capacity_bytes == 0` 表示关闭（不读不写，已在盘上的条目保留）。
    ///
    /// 索引打不开（目录不可写、库损坏）时返回 `Err`，由调用方降级为「没有磁盘缓存」。
    pub fn open(db_path: &Path, files_dir: &Path, capacity_bytes: u64) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::create_dir_all(files_dir).map_err(|error| error.to_string())?;
        let connection = Connection::open(db_path).map_err(|error| error.to_string())?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS page_cache (
                     key       TEXT PRIMARY KEY,
                     file      TEXT NOT NULL,
                     bytes     INTEGER NOT NULL,
                     width     INTEGER NOT NULL,
                     height    INTEGER NOT NULL,
                     used_tick INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS page_cache_lru ON page_cache(used_tick);",
            )
            .map_err(|error| error.to_string())?;

        let (writer, receiver) = sync_channel::<Job>(WRITE_QUEUE_CAPACITY);
        let inner = Arc::new(Inner {
            index: Mutex::new(connection),
            capacity_bytes: AtomicU64::new(capacity_bytes),
            writer,
            files_dir: files_dir.to_path_buf(),
        });
        let writer_inner = Arc::clone(&inner);
        std::thread::Builder::new()
            .name("poc-page-cache-writer".to_string())
            .spawn(move || writer_loop(&writer_inner, &receiver))
            .map_err(|error| error.to_string())?;
        Ok(Self { inner })
    }

    pub fn capacity_bytes(&self) -> u64 {
        self.inner.capacity_bytes.load(Ordering::Relaxed)
    }

    /// 调整预算（MB → 字节在调用方换算）；`0` = 清空并停用（设置 `pageCacheMb` 的语义）。
    pub fn set_capacity_bytes(&self, capacity_bytes: u64) {
        tracing::debug!(capacity_bytes, "缓存预算变更");
        self.inner
            .capacity_bytes
            .store(capacity_bytes, Ordering::Relaxed);
        if capacity_bytes == 0 {
            self.clear();
            return;
        }
        if let Err(error) = self.inner.writer.try_send(Job::Trim) {
            tracing::debug!(%error, "缓存整理请求没排上队（下一次写入后会自带整理）");
        }
    }

    /// 命中：读文件、把该条目标记为「最近使用」并返回像素；文件丢了就顺手清掉索引。
    pub fn get(&self, digest: &str) -> Option<CachedPixels> {
        if self.capacity_bytes() == 0 {
            return None;
        }
        let row: Option<(String, u64, u32, u32)> = {
            let index = self.inner.index.lock().ok()?;
            let row = index
                .query_row(
                    "SELECT file, bytes, width, height FROM page_cache WHERE key = ?1",
                    [digest],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?.max(0) as u64,
                            row.get::<_, i64>(2)?.max(0) as u32,
                            row.get::<_, i64>(3)?.max(0) as u32,
                        ))
                    },
                )
                .optional()
                .ok()
                .flatten()?;
            let _ = index.execute(
                &format!("UPDATE page_cache SET used_tick = {NEXT_TICK} WHERE key = ?1"),
                [digest],
            );
            Some(row)
        };
        let (file, bytes, width, height) = row?;
        let pixels = match std::fs::read(&file) {
            Ok(pixels) => pixels,
            Err(error) => {
                tracing::debug!(%error, file, "磁盘缓存文件丢失，清掉该条目");
                self.remove_entry(digest);
                return None;
            }
        };
        if pixels.len() as u64 != bytes
            || pixels.len() as u64 != u64::from(width) * u64::from(height) * 4
        {
            tracing::debug!(
                file,
                expect = bytes,
                actual = pixels.len(),
                "磁盘缓存条目损坏，丢弃"
            );
            self.remove_entry(digest);
            return None;
        }
        Some(CachedPixels {
            pixels,
            width,
            height,
        })
    }

    /// 写入（非阻塞：渲染路径只做一次 channel send）。
    pub fn store(&self, digest: String, pixels: Arc<Vec<u8>>, width: u32, height: u32) {
        if self.capacity_bytes() == 0 || width == 0 || height == 0 {
            return;
        }
        let job = Job::Store(StoreJob {
            digest: digest.clone(),
            pixels,
            width,
            height,
        });
        match self.inner.writer.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                // 队列满 = 磁盘跟不上渲染：这次不落盘（内存缓存仍然有效）
                tracing::debug!(%digest, "磁盘缓存写队列已满，跳过这次写入");
            }
            Err(TrySendError::Disconnected(_)) => {
                tracing::debug!(%digest, "磁盘缓存写线程已退出，跳过这次写入");
            }
        }
    }

    pub fn stats(&self) -> PageCacheStats {
        let capacity_bytes = self.capacity_bytes();
        let row: Option<(i64, i64)> = self.inner.index.lock().ok().and_then(|index| {
            index
                .query_row(
                    "SELECT COALESCE(SUM(bytes), 0), COUNT(*) FROM page_cache",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .ok()
        });
        let (bytes, entries) = row.unwrap_or((0, 0));
        PageCacheStats {
            bytes: bytes.max(0) as u64,
            capacity_bytes,
            entries: entries.max(0) as u64,
        }
    }

    /// 清空索引与页文件（设置面板的「清空缓存」与「预算改成 0」）。
    pub fn clear(&self) {
        tracing::info!("磁盘交付缓存已清空");
        if let Ok(index) = self.inner.index.lock() {
            let _ = index.execute("DELETE FROM page_cache", []);
        }
        if let Err(error) = std::fs::remove_dir_all(&self.inner.files_dir)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "清空磁盘缓存目录失败");
        }
        if let Err(error) = std::fs::create_dir_all(&self.inner.files_dir) {
            tracing::warn!(%error, "重建磁盘缓存目录失败");
        }
    }

    fn remove_entry(&self, digest: &str) {
        if let Ok(index) = self.inner.index.lock() {
            let _ = index.execute("DELETE FROM page_cache WHERE key = ?1", [digest]);
        }
    }
}

/// 规范串 → sha1 十六进制（缓存文件名与索引主键）。
pub fn digest(canonical: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(canonical.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn writer_loop(inner: &Arc<Inner>, receiver: &Receiver<Job>) {
    while let Ok(job) = receiver.recv() {
        match job {
            Job::Store(job) => {
                if let Err(error) = write_entry(inner, job) {
                    tracing::warn!(%error, "写磁盘缓存失败");
                }
            }
            Job::Trim => trim_to_capacity(inner),
        }
    }
}

fn write_entry(inner: &Arc<Inner>, job: StoreJob) -> Result<(), String> {
    let Some(prefix) = job.digest.get(..2) else {
        return Err(crate::tr!("缓存键异常：{}", job.digest,));
    };
    let dir = inner.files_dir.join(prefix);
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let file = dir.join(&job.digest);
    let tmp = dir.join(format!("{}.tmp", job.digest));
    // 先写临时文件再改名：中途失败/断电不会留下半截缓存
    std::fs::write(&tmp, job.pixels.as_slice()).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, &file).map_err(|error| error.to_string())?;

    let index = inner
        .index
        .lock()
        .map_err(|_| "缓存索引锁失效".to_string())?;
    index
        .execute(
            "INSERT INTO page_cache (key, file, bytes, width, height, used_tick)
             VALUES (?1, ?2, ?3, ?4, ?5, (SELECT COALESCE(MAX(used_tick), 0) + 1 FROM page_cache))
             ON CONFLICT(key) DO UPDATE SET
                 file = excluded.file,
                 bytes = excluded.bytes,
                 width = excluded.width,
                 height = excluded.height",
            rusqlite::params![
                job.digest,
                file.to_string_lossy(),
                job.pixels.len() as i64,
                i64::from(job.width),
                i64::from(job.height),
            ],
        )
        .map_err(|error| error.to_string())?;
    drop(index);
    tracing::debug!(digest = %job.digest, bytes = job.pixels.len(), "缓存条目写入完成");
    trim_to_capacity(inner);
    Ok(())
}

/// 只淘汰「刚好够」的最旧条目（按 `used_tick` 升序）。
fn trim_to_capacity(inner: &Arc<Inner>) {
    let capacity = inner.capacity_bytes.load(Ordering::Relaxed);
    if capacity == 0 {
        return;
    }
    loop {
        let victim: Option<(String, String, u64)> = {
            let Ok(index) = inner.index.lock() else {
                return;
            };
            let used: i64 = index
                .query_row(
                    "SELECT COALESCE(SUM(bytes), 0) FROM page_cache",
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            if used.max(0) as u64 <= capacity {
                return;
            }
            index
                .query_row(
                    "SELECT key, file FROM page_cache ORDER BY used_tick ASC LIMIT 1",
                    [],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            used.max(0) as u64,
                        ))
                    },
                )
                .optional()
                .ok()
                .flatten()
        };
        let Some((key, file, used)) = victim else {
            return;
        };
        if let Ok(index) = inner.index.lock() {
            let _ = index.execute("DELETE FROM page_cache WHERE key = ?1", [&key]);
        }
        tracing::debug!(key = %key, capacity, used, "淘汰缓存条目");
        if let Err(error) = std::fs::remove_file(&file)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!(%error, file, "删除被淘汰的缓存文件失败");
        }
    }
}
