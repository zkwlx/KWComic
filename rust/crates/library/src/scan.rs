//! 扫描入库（见 `docs/05` LIB-02/LIB-03）。
//!
//! 数据来源：库根目录的目录树。
//! 唯一写入方：本模块（`comic.missing` 与扫描流程）；单本入库见 `ingest` 模块。
//! 消费方：`query::list_comics` → 书库应用网格。

use comic_archive::supported_file_extensions;

use crate::error::LibraryError;
use crate::ingest::{Upsert, ingest_comic};
use crate::store::{LibraryStore, METADATA_DIR};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanOptions {
    /// 生成封面缩略图（首扫建议开启）。
    pub extract_covers: bool,
    /// 最多扫描多少个漫画文件（0 = 不限制，测试用）。
    pub max_files: u32,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            extract_covers: true,
            max_files: 0,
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
    /// 本次扫描中发现磁盘上已不存在的漫画数量（标记 missing）。
    pub missing: u32,
}

/// 递归扫描库根目录并入库（已存在的路径跳过，不修改用户文件）。
pub fn scan_library(
    store: &LibraryStore,
    options: ScanOptions,
) -> Result<ScanSummary, LibraryError> {
    let root = store.root().to_path_buf();
    let mut summary = ScanSummary::default();

    let mut seen_paths: Vec<String> = Vec::new();
    let mut seen_directories: Vec<String> = Vec::new();
    let walker = walkdir::WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != METADATA_DIR);

    for entry in walker.filter_map(Result::ok) {
        if entry.file_type().is_dir() {
            // 目录层级交给 `folder::sync_folders` 落库（含空目录，供树导航）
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
        if options.max_files > 0 && summary.added >= options.max_files {
            break;
        }
        let path = entry.path();
        let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        let lower = format!(".{}", extension.to_ascii_lowercase());
        if !supported_file_extensions().contains(&lower.as_str()) {
            continue;
        }

        if let Ok(relative) = path.strip_prefix(&root) {
            seen_paths.push(relative.to_string_lossy().to_string());
        }
        match ingest_comic(store, &root, path, options.extract_covers) {
            Ok(Upsert::Added) => summary.added += 1,
            Ok(Upsert::Updated) => summary.updated += 1,
            Ok(Upsert::Unchanged) => summary.skipped += 1,
            Err(err) => {
                summary.failed += 1;
                tracing::warn!(path = %path.display(), error = %err, "入库失败，已跳过");
            }
        }
    }
    crate::folder::sync_folders(store, &seen_directories)?;
    summary.missing = mark_missing(store, &seen_paths)?;
    Ok(summary)
}

/// 强制重扫单本漫画：忽略 `size` / `mtime` 是否变化，按磁盘现状刷新页数、元数据与封面。
///
/// 适用场景：文件内容被替换但时间戳未变（见 `docs/05` LIB-03 的更新语义）。
/// 文件已不在磁盘时标记 `missing` 并返回 `NotFound`。
pub fn rescan_comic(store: &LibraryStore, comic_id: i64) -> Result<(), LibraryError> {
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
        connection.execute("UPDATE comic SET missing = 1 WHERE id = ?1", [comic_id])?;
        return Err(LibraryError::NotFound(relative));
    }
    crate::ingest::refresh_from_disk(store, &absolute, comic_id, comic_info_id)?;
    tracing::info!(comic_id, path = %relative, "已强制重扫漫画");
    Ok(())
}

/// 把磁盘上已不存在的漫画标记为 missing（不删除记录，见 docs/05 LIB-03）。
fn mark_missing(store: &LibraryStore, seen_paths: &[String]) -> Result<u32, LibraryError> {
    let connection = store.connection()?;
    connection.execute("UPDATE comic SET missing = 1", [])?;
    let mut statement = connection.prepare("UPDATE comic SET missing = 0 WHERE path = ?1")?;
    for path in seen_paths {
        statement.execute([path])?;
    }
    let count: i64 =
        connection.query_row("SELECT COUNT(*) FROM comic WHERE missing = 1", [], |row| {
            row.get(0)
        })?;
    Ok(count as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;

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

        assert_eq!(summary.missing, 1, "应识别 1 个缺失文件");
        let comics = store.list_comics(0).expect("列表");
        assert_eq!(
            comics.iter().filter(|comic| comic.missing).count(),
            1,
            "缺失应标记在记录上"
        );
        assert_eq!(store.counts().expect("计数").comics, 2, "记录保留以便恢复");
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

        rescan_comic(&store, before.id).expect("强制重扫");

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
    fn force_rescan_marks_missing_when_file_is_gone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = write_cbz(dir.path(), "gone.cbz", 2);
        scan_library(&store, ScanOptions::default()).expect("扫描");
        let comic_id = store.list_comics(0).expect("列表")[0].id;
        std::fs::remove_file(&path).expect("删除文件");

        let error = rescan_comic(&store, comic_id).expect_err("应报缺失");
        assert!(matches!(error, LibraryError::NotFound(_)), "{error:?}");
        assert!(
            store.list_comics(0).expect("列表")[0].missing,
            "缺失应标记到记录上"
        );
    }
}
