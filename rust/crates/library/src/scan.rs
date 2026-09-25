//! 扫描入库（见 `docs/05` LIB-02/LIB-03）。
//!
//! 数据来源：库根目录的目录树。
//! 唯一写入方：本模块（`comic` / `comic_info` / `folder` 三张表）。
//! 消费方：`query::list_comics` → 书库应用网格。

use std::path::Path;

use comic_archive::{content_hash, open_path, supported_file_extensions};

use crate::cover::extract_cover;
use crate::metadata::read_metadata;
use comic_core::clock::Clock;

use crate::error::LibraryError;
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
    pub skipped: u32,
    pub failed: u32,
}

/// 递归扫描库根目录并入库（已存在的路径跳过，不修改用户文件）。
pub fn scan_library(
    store: &LibraryStore,
    options: ScanOptions,
) -> Result<ScanSummary, LibraryError> {
    let root = store.root().to_path_buf();
    let mut summary = ScanSummary::default();

    let walker = walkdir::WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != METADATA_DIR);

    for entry in walker.filter_map(Result::ok) {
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

        match insert_comic(store, &root, path, options.extract_covers) {
            Ok(true) => summary.added += 1,
            Ok(false) => summary.skipped += 1,
            Err(err) => {
                summary.failed += 1;
                tracing::warn!(path = %path.display(), error = %err, "入库失败，已跳过");
            }
        }
    }
    Ok(summary)
}

/// 返回 `true` 表示新增，`false` 表示已存在（跳过）。
fn insert_comic(
    store: &LibraryStore,
    root: &Path,
    path: &Path,
    extract_covers: bool,
) -> Result<bool, LibraryError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| LibraryError::Invalid("文件不在库根目录内".to_string()))?
        .to_string_lossy()
        .to_string();

    {
        let connection = store.connection()?;
        let existing: i64 = connection.query_row(
            "SELECT COUNT(*) FROM comic WHERE path = ?1",
            [&relative],
            |row| row.get(0),
        )?;
        if existing > 0 {
            return Ok(false);
        }
    }

    let hash = content_hash(path)?;
    let page_count = {
        let source = open_path(path)?;
        source.page_count() as u32
    };

    let cover_file = if extract_covers {
        match extract_cover(path, &store.cover_dir(), &hash) {
            Ok(cover) => cover
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string),
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "封面提取失败");
                None
            }
        }
    } else {
        None
    };

    let metadata = read_metadata(path).unwrap_or_default();

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("未命名")
        .to_string();
    let size_bytes = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0) as i64;
    let now = comic_core::clock::SystemClock.now_unix();

    let connection = store.connection()?;
    connection.execute(
        "INSERT INTO comic_info
             (hash, num_pages, cover_page, cover_file, title, series, number, volume,
              writer, publisher, year, genre, summary, added)
         VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(hash) DO UPDATE SET
             num_pages = excluded.num_pages,
             title = excluded.title,
             series = excluded.series,
             number = excluded.number,
             volume = excluded.volume,
             writer = excluded.writer,
             publisher = excluded.publisher,
             year = excluded.year,
             genre = excluded.genre,
             summary = excluded.summary",
        rusqlite::params![
            hash,
            i64::from(page_count),
            cover_file,
            metadata.title,
            metadata.series,
            metadata.number,
            metadata.volume,
            metadata.writer,
            metadata.publisher,
            metadata.year,
            metadata.genre,
            metadata.summary,
            now
        ],
    )?;
    let comic_info_id: i64 = connection.query_row(
        "SELECT id FROM comic_info WHERE hash = ?1",
        [&hash],
        |row| row.get(0),
    )?;
    connection.execute(
        "INSERT INTO comic (parent_id, comic_info_id, file_name, path, size_bytes, added)
         VALUES (0, ?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![comic_info_id, file_name, relative, size_bytes, now],
    )?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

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
    fn broken_archive_counts_as_failed_without_aborting_scan() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        std::fs::write(dir.path().join("broken.cbz"), b"not a zip").expect("写坏文件");
        write_cbz(dir.path(), "good.cbz", 2);

        let summary = scan_library(&store, ScanOptions::default()).expect("扫描失败");
        assert_eq!(summary.added, 1, "好的文件应入库");
        assert_eq!(summary.failed, 1, "坏文件应记为失败但不中断");
    }
}
