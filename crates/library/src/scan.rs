//! 扫描入库（见 `docs/05` LIB-02/LIB-03）。
//!
//! 数据来源：库根目录的目录树。
//! 唯一写入方：本模块（`comic.missing` 与扫描流程）；单本入库见 `ingest` 模块。
//! 消费方：`query::list_comics` → 书库应用网格。

use comic_archive::{should_skip_entry, supported_file_extensions};

use crate::error::LibraryError;
use crate::ingest::{Upsert, ingest_comic};
use crate::store::{LibraryStore, METADATA_DIR};

/// 入库阶段的工作线程上限。
///
/// 首扫的时间 90% 以上花在「解码首页 + 缩放 + 编码封面」（2000 部实测 16.7s / 18.3s，见
/// `bench-results/`），这部分是纯 CPU 活、每本书互不依赖，所以按核数并行；上限 8
/// 是为了给界面与文件系统留余量（数据库写入本来就被 `LibraryStore` 的连接锁串行化）。
const INGEST_WORKERS_MAX: usize = 8;

/// 扫描进度（LIB-02：分阶段、可取消；这里给前端做进度条）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanProgress {
    /// 已处理的文件数。
    pub scanned: u32,
    /// 本次扫描枚举到的文件总数（含未变化与失败）。
    pub total: u32,
    pub added: u32,
    pub updated: u32,
    pub skipped: u32,
    pub failed: u32,
    /// 当前正在处理的漫画（库内相对路径；枚举阶段为 None）。
    pub current: Option<String>,
}

/// 扫描回调：每处理完一个文件调用一次（回调里不要做重活）。
pub type ScanProgressCallback = Box<dyn Fn(ScanProgress) + Send + Sync>;

pub struct ScanOptions {
    /// 生成封面缩略图（首扫建议开启）。
    pub extract_covers: bool,
    /// 最多扫描多少个漫画文件（0 = 不限制，测试用）。
    pub max_files: u32,
    /// 取消标志：置位后扫描在当前文件结束后停止（已入库的记录保留，再扫即可续做）。
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// 进度回调（可选）。
    pub on_progress: Option<ScanProgressCallback>,
    /// PDF 需要的 pdfium 动态库路径（`docs/16` P0）：`None` = 没找到，扫描阶段跳过 PDF
    /// 并计入 `skipped_pdf`（找到时 PDF 与其它格式一样入库）。
    pub pdfium_library: Option<std::path::PathBuf>,
    /// 子树范围（`docs/12` R12「更新此文件夹」）：只枚举 / 判定这个相对路径前缀内的条目，
    /// 缺失标记与空目录清理也限制在前缀内，前缀外一律不动；`None` = 全库。
    pub under: Option<String>,
}

impl Default for ScanOptions {
    /// 默认选项：生成封面、不限制、不取消、无进度回调。
    fn default() -> Self {
        Self::new()
    }
}

impl ScanOptions {
    /// 默认选项（生成封面、不限制、不取消）。
    pub fn new() -> Self {
        Self {
            extract_covers: true,
            max_files: 0,
            cancel: None,
            on_progress: None,
            pdfium_library: None,
            under: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub added: u32,
    /// 文件内容变化后被重新扫描的漫画数量。
    pub updated: u32,
    pub skipped: u32,
    pub failed: u32,
    /// 本次扫描中因磁盘上已不存在而**删除记录**的漫画数量（`docs/05` LIB-03）。
    pub removed: u32,
    /// 枚举阶段读失败的目录项数量（>0 时本次不做缺失判定，见 `scan_library`）。
    pub walk_errors: u32,
    /// 本次扫描跳过的 PDF 数量（`docs/04` 第 10 节：PDF 需要 pdfium 渲染，暂不入库）。
    /// 单独计数是为了在扫描完成的提示里说清楚「为什么文件没进来」。
    pub skipped_pdf: u32,
    /// 是否因为取消而提前结束（已处理部分仍然生效，重新扫描可续做）。
    pub cancelled: bool,
}

/// 入库阶段的共享计数（多个工作线程累加，进度回调与汇总都读它）。
#[derive(Default)]
struct ScanCounters {
    added: std::sync::atomic::AtomicU32,
    updated: std::sync::atomic::AtomicU32,
    skipped: std::sync::atomic::AtomicU32,
    failed: std::sync::atomic::AtomicU32,
}

impl ScanCounters {
    fn add(&self, outcome: &Result<Upsert, LibraryError>) {
        use std::sync::atomic::Ordering::Relaxed;
        match outcome {
            Ok(Upsert::Added) => {
                self.added.fetch_add(1, Relaxed);
            }
            Ok(Upsert::Updated) => {
                self.updated.fetch_add(1, Relaxed);
            }
            Ok(Upsert::Unchanged) => {
                self.skipped.fetch_add(1, Relaxed);
            }
            Err(_) => {
                self.failed.fetch_add(1, Relaxed);
            }
        }
    }

    fn snapshot(&self) -> ScanProgress {
        use std::sync::atomic::Ordering::Relaxed;
        ScanProgress {
            added: self.added.load(Relaxed),
            updated: self.updated.load(Relaxed),
            skipped: self.skipped.load(Relaxed),
            failed: self.failed.load(Relaxed),
            ..ScanProgress::default()
        }
    }

    fn to_summary(&self) -> (u32, u32, u32, u32) {
        let snapshot = self.snapshot();
        (
            snapshot.added,
            snapshot.updated,
            snapshot.skipped,
            snapshot.failed,
        )
    }
}

/// 入库阶段的工作线程数；`max_files`（测试用）要求「按入库条数精确停止」，那种情况走单线程。
fn ingest_worker_count(options: &ScanOptions) -> usize {
    if options.max_files > 0 {
        return 1;
    }
    std::thread::available_parallelism()
        .map(|value| value.get().min(INGEST_WORKERS_MAX))
        .unwrap_or(1)
}

/// 递归扫描库根目录并入库（已存在的路径跳过，不修改用户文件）。
pub fn scan_library(
    store: &LibraryStore,
    options: ScanOptions,
) -> Result<ScanSummary, LibraryError> {
    let root = store.root().to_path_buf();
    let mut summary = ScanSummary::default();

    // 库根当前必须可读：外接盘还没挂上 / 被临时移走时，枚举会是空的——那种空结果**不能**
    // 当成「漫画都消失了」，否则一次误扫就把整库标记成缺失（2026-10-03 用户反馈
    // 「偶现漫画缺失、文件其实存在」的根因之一）。
    if !root.is_dir() {
        return Err(LibraryError::Invalid(format!(
            "库目录当前不可访问：{}（外接盘可能没挂上）",
            root.display()
        )));
    }
    // 子树范围（docs/12 R12）：相对路径，去掉首尾 `/`；空串等于全库。
    let under: Option<String> = options
        .under
        .as_deref()
        .map(str::trim)
        .map(|under| under.trim_matches('/').to_string())
        .filter(|under| !under.is_empty());
    let scan_root = match &under {
        Some(prefix) => root.join(prefix),
        None => root.clone(),
    };
    if !scan_root.is_dir() {
        return Err(LibraryError::Invalid(format!(
            "要更新的目录当前不可访问：{}",
            scan_root.display()
        )));
    }

    // 第一阶段：枚举（先拿到总数，进度条才有百分比；也让取消能在开始前生效）
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    let mut seen_directories: Vec<String> = Vec::new();
    let mut unsupported_pdf = 0u32;
    // 目录项读取失败（权限、IO 抖动、盘掉线）时**不能**把没枚举到的书当缺失：walkdir 的错误
    // 以前被 `filter_map(Result::ok)` 直接吞掉，这里显式计数并在结束时放弃 missing 判定。
    let mut walk_errors = 0u32;
    let walker = walkdir::WalkDir::new(&scan_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            // 库根本身不参与过滤（库根路径可能是隐藏目录，如测试用的 tempdir）。
            if entry.depth() == 0 {
                return true;
            }
            // 跳过库元数据目录、macOS 的 ._* 资源分叉 / __MACOSX / 隐藏文件与杂项说明文件
            // （否则 `._xxx.zip` 会被当成损坏的 zip 而刷一堆 warning，见 2026-09-29 的日志排查）。
            let name = entry.file_name().to_string_lossy();
            name != METADATA_DIR && !should_skip_entry(&name)
        });
    for entry in walker {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                walk_errors += 1;
                tracing::warn!(%error, "扫描：目录项读取失败（本次不做缺失判定）");
                continue;
            }
        };
        if entry.file_type().is_dir() {
            if let Ok(relative) = entry.path().strip_prefix(&root) {
                let relative = relative.to_string_lossy().to_string();
                if !relative.is_empty() {
                    seen_directories.push(relative);
                }
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        let lower = format!(".{}", extension.to_ascii_lowercase());
        // PDF 需要 pdfium 渲染（`docs/16` P0）：**没找到动态库**时枚举阶段直接跳过并计数，
        // 避免每个 PDF 都记一条「不支持的格式」warning；找到就与其它格式一样入库。
        if lower == ".pdf" && options.pdfium_library.is_none() {
            unsupported_pdf += 1;
            continue;
        }
        if supported_file_extensions().contains(&lower.as_str()) {
            candidates.push(path.to_path_buf());
        }
    }
    if unsupported_pdf > 0 {
        tracing::info!(
            count = unsupported_pdf,
            "跳过 PDF：没有找到 pdfium 动态库（见 docs/16 P3）"
        );
    }
    summary.skipped_pdf = unsupported_pdf;

    // 第二阶段：逐本入库（可取消、可观察进度；封面提取在工作线程里并行，见 INGEST_WORKERS_MAX）
    let total = candidates.len() as u32;
    let seen_paths = std::sync::Mutex::new(Vec::<String>::with_capacity(candidates.len()));
    let counters = ScanCounters::default();
    summary.cancelled = ingest_all(store, &root, &candidates, &options, &counters, &seen_paths);
    let (added, updated, skipped, failed) = counters.to_summary();
    summary.added = added;
    summary.updated = updated;
    summary.skipped = skipped;
    summary.failed = failed;
    let seen_paths = match seen_paths.into_inner() {
        Ok(paths) => paths,
        // 锁中毒也拿回已有内容：不能让「本来看到了」的漫画被误标成 missing
        Err(poisoned) => poisoned.into_inner(),
    };

    summary.walk_errors = walk_errors;
    // 只有「枚举完整」的扫描才有资格改缺失标记：
    // - 取消：入库到一半，没看到的不能算缺失；
    // - 有目录读失败：那部分书只是没被枚举到；
    // - 枚举到 0 个文件但库里原本有记录：几乎一定是盘没挂好/路径不对（真删光了也宁可让用户
    //   手动「清理缺失记录」，比误标整库安全）。
    let enumerating_zero_files = match &under {
        // 子树扫描：目录已确认存在，空子树是合法结果（该子树本来就没有漫画）
        Some(_) => false,
        None => candidates.is_empty() && store.counts().map(|c| c.comics > 0).unwrap_or(false),
    };
    if !summary.cancelled && walk_errors == 0 && !enumerating_zero_files {
        crate::folder::sync_folders(store, &seen_directories, under.as_deref())?;
        summary.removed = prune_unseen(store, &seen_paths, under.as_deref())?;
    } else {
        tracing::info!(
            scanned = seen_paths.len(),
            total,
            walk_errors,
            cancelled = summary.cancelled,
            "本次扫描不完整，保留原缺失标记（已入库的部分照常生效）"
        );
    }
    Ok(summary)
}

/// 取消标志是否已置位。
fn is_cancelled(options: &ScanOptions) -> bool {
    options
        .cancel
        .as_ref()
        .map(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(false)
}

/// 相对路径是否落在子树前缀内（含前缀目录本身）；`under = None` = 全库。
///
/// 前缀按目录段比较：`系列/卷一` 不匹配 `系列/卷一另册`。
pub fn path_in_subtree(path: &str, under: Option<&str>) -> bool {
    let Some(under) = under else {
        return true;
    };
    path == under || path.starts_with(&format!("{under}/"))
}

/// 第二阶段：所有工作线程跑完入库；返回是否因为取消而提前结束。
///
/// 每个线程自己取下一个待处理文件（原子索引），互不重复；`current` 进度取「最近处理完的那本」，
/// 多线程下它只是一个提示，不保证顺序。
fn ingest_all(
    store: &LibraryStore,
    root: &std::path::Path,
    candidates: &[std::path::PathBuf],
    options: &ScanOptions,
    counters: &ScanCounters,
    seen_paths: &std::sync::Mutex<Vec<String>>,
) -> bool {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..ingest_worker_count(options) {
            scope.spawn(|| {
                let mut local_seen = Vec::new();
                loop {
                    if is_cancelled(options) {
                        cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                        break;
                    }
                    if options.max_files > 0
                        && counters.added.load(std::sync::atomic::Ordering::Relaxed)
                            >= options.max_files
                    {
                        break;
                    }
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(path) = candidates.get(index) else {
                        break;
                    };
                    let relative = path
                        .strip_prefix(root)
                        .map(|value| value.to_string_lossy().to_string())
                        .unwrap_or_else(|_| path.to_string_lossy().to_string());
                    local_seen.push(relative.clone());
                    let outcome = ingest_comic(
                        store,
                        root,
                        path,
                        options.extract_covers,
                        options.pdfium_library.as_deref(),
                    );
                    if let Err(err) = &outcome {
                        if matches!(
                            err,
                            LibraryError::Archive(comic_archive::ArchiveError::Encrypted)
                        ) {
                            // 加密包入库拿不到页数 / 封面：给可行动的理由（在阅读器里可以输密码）
                            tracing::warn!(
                                path = %path.display(),
                                "入库失败，已跳过：压缩包已加密，需要在阅读器里输入密码"
                            );
                        } else {
                            tracing::warn!(path = %path.display(), error = %err, "入库失败，已跳过");
                        }
                    }
                    counters.add(&outcome);
                    if let Some(on_progress) = &options.on_progress {
                        let counts = counters.snapshot();
                        on_progress(ScanProgress {
                            scanned: counts.added + counts.updated + counts.skipped + counts.failed,
                            total: candidates.len() as u32,
                            current: Some(relative),
                            ..counts
                        });
                    }
                }
                if let Ok(mut seen) = seen_paths.lock() {
                    seen.append(&mut local_seen);
                }
            });
        }
    });
    cancelled.load(std::sync::atomic::Ordering::Relaxed)
}

/// 强制重扫单本漫画：忽略 `size` / `mtime` 是否变化，按磁盘现状刷新页数、元数据与封面。
///
/// 适用场景：文件内容被替换但时间戳未变（见 `docs/05` LIB-03 的更新语义）。
/// 文件已不在磁盘时**删除记录**并返回 `NotFound`（用户删除 / 重命名后不再留在库里）。
pub fn rescan_comic(
    store: &LibraryStore,
    comic_id: i64,
    pdfium_library: Option<&std::path::Path>,
) -> Result<(), LibraryError> {
    let (relative, comic_info_id) = {
        let connection = store.connection()?;
        connection
            .query_row(
                "SELECT path, comic_info_id FROM comic WHERE id = ?1",
                [comic_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))?
    };
    let absolute = store.root().join(&relative);
    if !absolute.exists() {
        let connection = store.connection()?;
        connection.execute("DELETE FROM comic WHERE id = ?1", [comic_id])?;
        return Err(LibraryError::NotFound(relative));
    }
    crate::ingest::refresh_from_disk(store, &absolute, comic_id, comic_info_id, pdfium_library)?;
    tracing::info!(comic_id, path = %relative, "已强制重扫漫画");
    Ok(())
}

/// 删除磁盘上已不存在的记录（漫画 + 目录），并清掉孤儿 `comic_info` 与它们的封面缓存。
///
/// 2026-10-03（用户要求）：缺失的漫画 / 目录通常是用户自己删除或重命名，不再以「缺失」形态
/// 留在库里展示 —— 扫描时直接删记录（文件早在扫描前就没了，这里不碰磁盘上的任何文件）。
/// 只在**枚举成功**后调用（库目录不可访问时直接报错返回，不会走到这里，见 `docs/05` LIB-03）。
fn prune_unseen(
    store: &LibraryStore,
    seen_paths: &[String],
    under: Option<&str>,
) -> Result<u32, LibraryError> {
    let connection = store.connection()?;
    let transaction = connection
        .unchecked_transaction()
        .map_err(|err| LibraryError::Database(err.to_string()))?;

    // 1) 目录：磁盘上已不存在的行删掉
    let mut gone_folders: Vec<i64> = Vec::new();
    {
        let mut statement = transaction.prepare("SELECT id, path FROM folder")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, path) = row?;
            // 子树扫描：前缀外的目录行不属于这次判定范围（`docs/12` R12）
            if !path_in_subtree(&path, under) {
                continue;
            }
            if !store.root().join(&path).is_dir() {
                gone_folders.push(id);
            }
        }
    }
    for id in &gone_folders {
        transaction.execute("DELETE FROM folder WHERE id = ?1", [id])?;
    }

    // 2) 漫画：不在本次枚举结果里的行删掉
    let seen: std::collections::HashSet<&str> = seen_paths.iter().map(String::as_str).collect();
    let mut gone_comics: Vec<i64> = Vec::new();
    {
        let mut statement = transaction.prepare("SELECT id, path FROM comic")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, path) = row?;
            if !path_in_subtree(&path, under) {
                continue;
            }
            if !seen.contains(path.as_str()) {
                gone_comics.push(id);
            }
        }
    }
    for id in &gone_comics {
        transaction.execute("DELETE FROM comic WHERE id = ?1", [id])?;
    }

    // 3) 孤儿 comic_info（没有任何漫画引用）连同封面缓存一起清掉
    let mut orphan_hashes: Vec<String> = Vec::new();
    {
        let mut statement = transaction.prepare(
            "SELECT hash FROM comic_info WHERE id NOT IN (SELECT comic_info_id FROM comic)",
        )?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            orphan_hashes.push(row?);
        }
    }
    transaction.execute(
        "DELETE FROM comic_info WHERE id NOT IN (SELECT comic_info_id FROM comic)",
        [],
    )?;
    // page_index 没有开外键级联（store 连接不启用 PRAGMA foreign_keys），孤儿行在这里清
    transaction.execute(
        "DELETE FROM page_index WHERE comic_info_id NOT IN (SELECT id FROM comic_info)",
        [],
    )?;
    transaction
        .commit()
        .map_err(|err| LibraryError::Database(err.to_string()))?;

    // 封面文件是缓存：删失败只记日志，不影响扫描结果
    for hash in &orphan_hashes {
        crate::cover::remove_all_versions(&store.cover_dir(), hash);
    }
    Ok(gone_comics.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    /// pdfium 动态库：优先 `CS_PDFIUM_LIB`，其次仓库开发用的 `crates/app/vendor/pdfium/lib/`。
    /// 找不到就跳过 PDF 用例（CI / 新机器没放预编译库时不应失败）。
    fn fixture_pdfium_library() -> Option<std::path::PathBuf> {
        if let Ok(path) = std::env::var("CS_PDFIUM_LIB") {
            let path = std::path::PathBuf::from(path);
            if path.is_file() {
                return Some(path);
            }
        }
        let name = if cfg!(target_os = "macos") {
            "libpdfium.dylib"
        } else if cfg!(target_os = "windows") {
            "pdfium.dll"
        } else {
            "libpdfium.so"
        };
        let candidate = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../app/vendor/pdfium/lib")
            .join(name);
        candidate.is_file().then_some(candidate)
    }

    /// PDF（`docs/16` P0 T4）：配了 pdfium 时，PDF 与其它格式一样入库（页数 + 封面）。
    #[test]
    fn ingests_pdf_when_pdfium_available() {
        let Some(library) = fixture_pdfium_library() else {
            eprintln!("没有 pdfium 动态库，跳过 PDF 入库用例");
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "PDF 测试库").expect("建库");
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic.pdf");
        std::fs::copy(&sample, dir.path().join("sample-comic.pdf")).expect("拷 PDF fixture");

        let options = ScanOptions {
            pdfium_library: Some(library),
            ..ScanOptions::new()
        };
        let summary = scan_library(&store, options).expect("扫描");
        assert_eq!(summary.added, 1, "PDF 应入库");
        assert_eq!(summary.skipped_pdf, 0, "有 pdfium 时不该跳过 PDF");

        let comics = store.list_comics(10).expect("列表");
        let comic = comics
            .iter()
            .find(|comic| comic.path.ends_with(".pdf"))
            .expect("列表里应有 PDF");
        assert_eq!(comic.page_count, 3, "页数应来自 pdfium");
        assert_eq!(comic.file_name, "sample-comic.pdf");
        let cover = comic.cover_file.clone().expect("PDF 应生成封面");
        assert!(
            store.cover_dir().join(&cover).is_file(),
            "封面文件应落盘：{cover}"
        );

        // 元数据（`docs/03` 第 4 节）：PDF Info 字典进库（title / writer / summary / genre / year）
        let connection = store.connection().expect("连接");
        let (title, writer, summary, genre, year): (String, String, String, String, Option<i64>) =
            connection
                .query_row(
                    "SELECT info.title, info.writer, info.summary, info.genre, info.year
                   FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
                  WHERE c.file_name = 'sample-comic.pdf'",
                    [],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    },
                )
                .expect("查 PDF 元数据");
        assert_eq!(title, "星落纪年 第7话");
        assert_eq!(writer, "KWComic Demo");
        assert_eq!(summary, "PDF 样例：3 页色条");
        assert_eq!(genre, "demo, sample, pdf");
        assert_eq!(year, Some(2023));
    }

    fn write_cbz(dir: &Path, name: &str, pages: u32) -> std::path::PathBuf {
        let path = dir.join(name);
        let file = std::fs::File::create(&path).expect("创建 cbz");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for page in 1..=pages {
            writer
                .start_file(format!("{page:03}.png"), options)
                .expect("条目");
            let mut buffer = Vec::new();
            let image = image::RgbaImage::from_pixel(8, 12, image::Rgba([200, 60, 60, 255]));
            image::DynamicImage::ImageRgba8(image)
                .write_to(
                    &mut std::io::Cursor::new(&mut buffer),
                    image::ImageFormat::Png,
                )
                .expect("编码");
            writer.write_all(&buffer).expect("写图片");
        }
        writer.finish().expect("收尾");
        path
    }

    #[test]
    fn scans_comics_and_extracts_metadata() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "第一本.cbz", 3);
        write_cbz(dir.path(), "第二本.cbz", 5);
        std::fs::write(dir.path().join("readme.txt"), b"not a comic").expect("写文本");

        let summary = scan_library(&store, ScanOptions::default()).expect("扫描失败");

        assert_eq!(summary.added, 2, "应入库两本，忽略 txt");
        assert_eq!(store.counts().expect("计数").comics, 2);
    }

    /// 文件名启发式（docs/05 LIB-03 第 3 步）：没有 ComicInfo 时用 `[组] 系列 第N话` 预填 series/number。
    #[test]
    fn scans_fill_series_and_number_from_filename() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "[汉化组] 夜航西飞 第12话.cbz", 2);
        write_cbz(dir.path(), "没有编号的名字.cbz", 1);

        scan_library(&store, ScanOptions::default()).expect("扫描失败");
        let comics = store.list_comics(0).expect("列表");
        let parsed = comics
            .iter()
            .find(|row| row.file_name.contains("夜航西飞"))
            .expect("应入库");
        assert_eq!(parsed.series, "夜航西飞", "系列来自文件名");
        assert_eq!(parsed.number, "12", "期号来自「第12话」");

        let plain = comics
            .iter()
            .find(|row| row.file_name.contains("没有编号"))
            .expect("应入库");
        assert_eq!(plain.series, "", "没有编号 token 时不该猜系列名");
        assert_eq!(plain.number, "");
    }

    #[test]
    fn skips_appledouble_hidden_macosx_and_pdf_entries() {
        use std::sync::{Arc, Mutex};

        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "正片.cbz", 2);
        // macOS 的 AppleDouble/隐藏文件（用户日志里成批出现的 “Could not find EOCD” 就是它们）
        std::fs::write(dir.path().join("._正片.cbz"), b"not-a-zip").expect("写 AppleDouble");
        std::fs::create_dir_all(dir.path().join("__MACOSX")).expect("建 __MACOSX");
        std::fs::write(dir.path().join("__MACOSX").join("._x.zip"), b"junk").expect("写 junk");
        std::fs::create_dir_all(dir.path().join(".hidden")).expect("建隐藏目录");
        write_cbz(&dir.path().join(".hidden"), "隐藏.cbz", 1);
        // PDF 需要 pdfium，当前版本不入库：跳过且不计失败
        std::fs::write(dir.path().join("说明.pdf"), b"%PDF-1.4\n").expect("写 pdf");

        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let recorder = Arc::clone(&seen);
        let options = ScanOptions {
            on_progress: Some(Box::new(move |progress| {
                if let Some(current) = progress.current {
                    recorder.lock().expect("锁").push(current);
                }
            })),
            ..ScanOptions::default()
        };
        let summary = scan_library(&store, options).expect("扫描失败");

        assert_eq!(summary.added, 1, "只应入库正片");
        assert_eq!(summary.failed, 0, "跳过项不应计失败");
        assert_eq!(
            summary.skipped_pdf, 1,
            "PDF 数量要报给界面（别让用户以为文件丢了）"
        );
        assert_eq!(store.counts().expect("计数").comics, 1);
        let seen = seen.lock().expect("锁");
        assert_eq!(seen.len(), 1);
        assert!(
            seen[0].ends_with("正片.cbz"),
            "进度应带上当前文件：{seen:?}"
        );
    }

    /// 库目录当前不可访问（外接盘没挂上 / 被临时移走）时：扫描要报错，且**不得**删掉任何记录
    /// ——这是 2026-10-03 用户反馈「偶现漫画缺失、文件其实存在」的根因场景。
    #[test]
    fn unreadable_library_root_does_not_prune_records() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "书.cbz", 2);
        scan_library(&store, ScanOptions::default()).expect("首扫");
        let comics = store.list_comics(10).expect("列表");
        assert_eq!(comics.len(), 1);

        // 模拟「盘没挂上」：把库目录临时移走，再扫一次
        let moved = dir.path().with_extension("moved");
        std::fs::rename(dir.path(), &moved).expect("移走库目录");
        let result = scan_library(&store, ScanOptions::default());
        assert!(result.is_err(), "库目录不可访问时应报错，而不是当成功");
        let comics = store.list_comics(10).expect("列表");
        assert!(
            !comics.is_empty(),
            "一次失败的扫描不能把记录删掉（用户看到的就是「偶现缺失」）"
        );
        std::fs::rename(&moved, dir.path()).expect("移回库目录");
    }

    #[test]
    fn rescan_skips_existing_comics() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "a.cbz", 2);

        assert_eq!(
            scan_library(&store, ScanOptions::default())
                .expect("首扫")
                .added,
            1
        );
        let second = scan_library(&store, ScanOptions::default()).expect("重扫");
        assert_eq!(second.added, 0);
        assert_eq!(second.skipped, 1);
        assert_eq!(store.counts().expect("计数").comics, 1);
    }

    #[test]
    fn list_comics_reports_pages_and_cover() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "book.cbz", 4);
        scan_library(&store, ScanOptions::default()).expect("扫描");

        let comics = store.list_comics(0).expect("列表");
        assert_eq!(comics.len(), 1);
        assert_eq!(comics[0].page_count, 4);
        assert_eq!(comics[0].file_name, "book.cbz");
        let cover = comics[0].cover_file.clone().expect("应有封面");
        assert!(store.cover_dir().join(cover).exists(), "封面文件应落盘");
    }

    #[test]
    fn rescan_refreshes_changed_files_and_keeps_user_state() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = write_cbz(dir.path(), "book.cbz", 2);
        scan_library(&store, ScanOptions::default()).expect("首扫");
        let comic = store.list_comics(0).expect("列表")[0].clone();
        assert_eq!(comic.page_count, 2);

        // 用户状态：读到第 2 页 + 4.5 星
        store.set_progress(comic.id, 2, false).expect("进度");
        store.set_rating(comic.id, 4.5).expect("评分");

        // 文件内容变化（页数 2 → 5），并让 mtime 明确变化
        std::fs::remove_file(&path).expect("删除旧文件");
        write_cbz(dir.path(), "book.cbz", 5);
        let file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("打开文件");
        drop(file);

        let summary = scan_library(&store, ScanOptions::default()).expect("重扫");
        assert_eq!(summary.updated, 1, "应识别为内容变化");
        assert_eq!(summary.added, 0, "不应重复新增");

        let refreshed = store.list_comics(0).expect("列表")[0].clone();
        assert_eq!(refreshed.page_count, 5, "页数应刷新");
        assert_eq!(refreshed.rating, 4.5, "评分应保留");
        assert_eq!(refreshed.current_page, 2, "阅读进度应保留");
    }

    #[test]
    fn rescan_marks_deleted_files_as_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = write_cbz(dir.path(), "gone.cbz", 2);
        write_cbz(dir.path(), "kept.cbz", 2);
        scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(store.counts().expect("计数").comics, 2);

        std::fs::remove_file(&path).expect("删除文件");
        let summary = scan_library(&store, ScanOptions::default()).expect("重扫");

        assert_eq!(summary.removed, 1, "应删除 1 条缺失记录");
        let comics = store.list_comics(0).expect("列表");
        assert_eq!(comics.len(), 1, "只保留还在磁盘上的那一本");
        assert_eq!(store.counts().expect("计数").comics, 1);
        assert!(comics[0].path.ends_with("kept.cbz"));
    }

    /// 子树扫描（`docs/12` R12「更新此文件夹」）：只判定前缀内的条目，
    /// 前缀外的记录（同级的另一棵树）一根汗毛都不动。
    #[test]
    fn subtree_scan_never_touches_siblings() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        std::fs::create_dir_all(dir.path().join("甲/卷一")).expect("甲");
        std::fs::create_dir_all(dir.path().join("乙")).expect("乙");
        write_cbz(&dir.path().join("甲/卷一"), "a.cbz", 2);
        let sibling = write_cbz(&dir.path().join("乙"), "b.cbz", 2);
        scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(store.counts().expect("计数").comics, 2);

        // 乙/ 里删掉文件，但这次只更新「甲」（under = 甲）：乙的记录必须保留
        std::fs::remove_file(&sibling).expect("删除乙里的文件");
        let summary = scan_library(
            &store,
            ScanOptions {
                under: Some("甲".to_string()),
                ..ScanOptions::default()
            },
        )
        .expect("子树扫描");
        assert_eq!(summary.removed, 0, "前缀外（乙）的缺失不归这次扫描管");
        assert_eq!(store.counts().expect("计数").comics, 2, "两条记录都在");

        // 甲/ 里删掉文件：这次要正常标缺失（prune 在前缀内生效）
        std::fs::remove_file(dir.path().join("甲/卷一/a.cbz")).expect("删除甲里的文件");
        let summary = scan_library(
            &store,
            ScanOptions {
                under: Some("甲/卷一".to_string()),
                ..ScanOptions::default()
            },
        )
        .expect("子树扫描");
        assert_eq!(summary.removed, 1, "前缀内的缺失应被清理");
        let comics = store.list_comics(0).expect("列表");
        assert_eq!(comics.len(), 1);
        assert!(comics[0].path.ends_with("b.cbz"), "剩下的是乙里的那本");
    }

    /// 子树前缀按目录段比较：`系列/卷一` 不能匹配 `系列/卷一另册`。
    #[test]
    fn subtree_prefix_matches_whole_path_segments_only() {
        assert!(path_in_subtree("系列/卷一", Some("系列/卷一")));
        assert!(path_in_subtree("系列/卷一/子目录", Some("系列/卷一")));
        assert!(!path_in_subtree("系列/卷一另册", Some("系列/卷一")));
        assert!(!path_in_subtree("系列", Some("系列/卷一")));
        assert!(path_in_subtree("任意", None), "None = 全库");
    }

    #[test]
    fn broken_archive_counts_as_failed_without_aborting_scan() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        std::fs::write(dir.path().join("broken.cbz"), b"not a zip").expect("写坏文件");
        write_cbz(dir.path(), "good.cbz", 2);

        let summary = scan_library(&store, ScanOptions::default()).expect("扫描失败");
        assert_eq!(summary.added, 1, "好的文件应入库");
        assert_eq!(summary.failed, 1, "坏文件应记为失败但不中断");
    }

    #[test]
    fn force_rescan_refreshes_when_size_and_mtime_match() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = write_cbz(dir.path(), "book.cbz", 2);
        scan_library(&store, ScanOptions::default()).expect("首扫");
        let before = store.list_comics(0).expect("列表")[0].clone();
        let hash_before: String = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                [before.id],
                |row| row.get(0),
            )
            .expect("旧哈希");

        // 内容变化（2 页 → 5 页），并把库里的 size/mtime 改成新文件的值，
        // 模拟“内容被替换但时间戳与上次记账一致”的情况。
        std::fs::remove_file(&path).expect("删除旧文件");
        write_cbz(dir.path(), "book.cbz", 5);
        let metadata = std::fs::metadata(&path).expect("新文件");
        let mtime = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        store
            .connection()
            .expect("连接")
            .execute(
                "UPDATE comic SET size_bytes = ?1, mtime = ?2 WHERE id = ?3",
                rusqlite::params![metadata.len() as i64, mtime, before.id],
            )
            .expect("改写记账值");

        let skipped = scan_library(&store, ScanOptions::default()).expect("重扫");
        assert_eq!(skipped.updated, 0, "size/mtime 未变时普通扫描应跳过");
        assert_eq!(store.list_comics(0).expect("列表")[0].page_count, 2);

        rescan_comic(&store, before.id, None).expect("强制重扫");

        let refreshed = store.list_comics(0).expect("列表")[0].clone();
        assert_eq!(refreshed.page_count, 5, "强制重扫应刷新页数");
        let hash_after: String = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                [before.id],
                |row| row.get(0),
            )
            .expect("新哈希");
        assert_ne!(
            hash_after, hash_before,
            "内容变化后哈希应更新（供阅读器进度匹配）"
        );
    }

    #[test]
    fn reports_progress_and_stops_when_cancelled() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};

        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for index in 0..5 {
            write_cbz(dir.path(), &format!("{index}.cbz"), 1);
        }

        // 进度：总数与实际处理数
        let seen: Arc<Mutex<Vec<(u32, u32)>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let summary = scan_library(
            &store,
            ScanOptions {
                pdfium_library: None,
                extract_covers: false,
                max_files: 0,
                cancel: None,
                on_progress: Some(Box::new(move |progress| {
                    sink.lock()
                        .expect("锁")
                        .push((progress.scanned, progress.total));
                })),
                under: None,
            },
        )
        .expect("扫描");
        assert_eq!(summary.added, 5);
        let progress = seen.lock().expect("锁").clone();
        assert_eq!(progress.first().copied(), Some((1, 5)), "首个进度应带总数");
        assert_eq!(progress.last().copied(), Some((5, 5)), "最后一个进度应完成");

        // 取消：先置位，扫描应立即结束且不标 missing
        let dir2 = tempfile::tempdir().expect("tempdir");
        let store2 = LibraryStore::create(dir2.path(), "测试库2").expect("建库");
        write_cbz(dir2.path(), "a.cbz", 1);
        let cancel = Arc::new(AtomicBool::new(true));
        let summary = scan_library(
            &store2,
            ScanOptions {
                pdfium_library: None,
                extract_covers: false,
                max_files: 0,
                cancel: Some(Arc::clone(&cancel)),
                on_progress: None,
                under: None,
            },
        )
        .expect("取消扫描");
        assert!(summary.cancelled, "应标记为已取消");
        assert_eq!(summary.added, 0, "取消后不应继续入库");
        assert_eq!(summary.removed, 0, "取消时不清理记录");
        assert!(cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn force_rescan_deletes_record_when_file_is_gone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = write_cbz(dir.path(), "gone.cbz", 2);
        scan_library(&store, ScanOptions::default()).expect("扫描");
        let comic_id = store.list_comics(0).expect("列表")[0].id;
        std::fs::remove_file(&path).expect("删除文件");

        let error = rescan_comic(&store, comic_id, None).expect_err("应报缺失");
        assert!(matches!(error, LibraryError::NotFound(_)), "{error:?}");
        assert!(
            store.list_comics(0).expect("列表").is_empty(),
            "文件没了就该把记录删掉（不再以「缺失」留在库里）"
        );
    }
}
