//! 封面批量导出（见 `docs/05` LIB-23）。
//!
//! 数据来源：自定义封面文件（`custom_cover`）或漫画文件的 `cover_page` 页。
//! 唯一写入方：本模块（只写目标目录，不改库内数据）。
//! 消费方：右键「保存封面为图片…」；导出完成提示数量与目录。

use std::path::{Path, PathBuf};

use comic_imaging::{
    FitMode, OutputFormat, ResizeAlgorithm, decode, encode_image, fit_size, resize_to,
};

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 导出格式（LIB-23：默认 JPG q92，可选 PNG / 原图）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoverExportFormat {
    #[default]
    Jpeg,
    Png,
    /// 自定义封面直接复制原图；默认封面仍按 JPEG 输出。
    Original,
}

impl CoverExportFormat {
    pub fn from_key(key: &str) -> Result<Self, LibraryError> {
        match key {
            "jpg" | "jpeg" => Ok(CoverExportFormat::Jpeg),
            "png" => Ok(CoverExportFormat::Png),
            "original" => Ok(CoverExportFormat::Original),
            other => Err(LibraryError::Invalid(format!(
                "未知封面导出格式: {other}（可选 jpg / png / original）"
            ))),
        }
    }

    fn extension(self) -> &'static str {
        match self {
            CoverExportFormat::Jpeg | CoverExportFormat::Original => "jpg",
            CoverExportFormat::Png => "png",
        }
    }
}

/// 导出结果（写出的文件与跳过数量）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoverExportSummary {
    pub written: u32,
    pub skipped: u32,
    pub dir: PathBuf,
}

/// 默认导出边长上限（LIB-23 的 `size`：最长边像素；`None` = 原始尺寸）。
pub const DEFAULT_MAX_SIZE: u32 = 2000;
const JPEG_QUALITY: u8 = 92;

impl LibraryStore {
    /// 批量导出封面（LIB-23）：按「系列 期号.ext」命名，重名追加序号。
    pub fn export_covers(
        &self,
        comic_ids: &[i64],
        dir: &Path,
        format: CoverExportFormat,
        max_size: Option<u32>,
    ) -> Result<CoverExportSummary, LibraryError> {
        if comic_ids.is_empty() {
            return Err(LibraryError::Invalid("没有选中任何漫画".to_string()));
        }
        std::fs::create_dir_all(dir)?;
        // 目标目录不可写 → 立即报错，不产生半成品（LIB-23 边界）
        let probe = dir.join(".comic-suite-write-test");
        std::fs::write(&probe, b"")?;
        let _ = std::fs::remove_file(&probe);

        let mut summary = CoverExportSummary {
            dir: dir.to_path_buf(),
            ..CoverExportSummary::default()
        };
        for comic_id in comic_ids {
            match self.export_one_cover(*comic_id, dir, format, max_size) {
                Ok(path) => {
                    tracing::debug!(comic_id, path = %path.display(), "已导出封面");
                    summary.written += 1;
                }
                Err(err) => {
                    tracing::warn!(comic_id, error = %err, "导出封面失败");
                    summary.skipped += 1;
                }
            }
        }
        tracing::info!(written = summary.written, skipped = summary.skipped, dir = %dir.display(), "封面导出完成");
        Ok(summary)
    }

    fn export_one_cover(
        &self,
        comic_id: i64,
        dir: &Path,
        format: CoverExportFormat,
        max_size: Option<u32>,
    ) -> Result<PathBuf, LibraryError> {
        let detail = self.metadata_detail(comic_id)?;
        let (path, _info_id, hash) = self.comic_location(comic_id)?;
        let base = cover_base_name(&detail, &path);

        // 自定义封面（LIB-22）：库里只保存 512×768 内适配的缓存文件，导出它本身
        if self.cover_is_custom(comic_id)? {
            let cached = self.custom_cover_path(comic_id)?;
            if let Some(cached) = cached {
                let extension = match format {
                    CoverExportFormat::Png => "png".to_string(),
                    CoverExportFormat::Jpeg => "jpg".to_string(),
                    CoverExportFormat::Original => cached
                        .extension()
                        .and_then(|value| value.to_str())
                        .unwrap_or("jpg")
                        .to_ascii_lowercase(),
                };
                let target = unique_path(dir, &base, &extension);
                if format == CoverExportFormat::Original {
                    std::fs::copy(&cached, &target)?;
                    return Ok(target);
                }
                let bytes = std::fs::read(&cached)?;
                let image = decode(&bytes)?.image;
                return write_cover(&image, &target, format, max_size);
            }
        }

        // 默认封面：从漫画文件里取 cover_page 页
        let cover_page: u32 = self
            .connection()?
            .query_row(
                "SELECT info.cover_page FROM comic c JOIN comic_info info ON info.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| row.get::<_, i64>(0),
            )
            .map(|page| page.max(1) as u32)
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))?;
        let source = comic_archive::open_path(&path)?;
        if source.page_count() == 0 {
            return Err(LibraryError::Invalid("漫画没有可读页面".to_string()));
        }
        let index = cover_page.min(source.page_count() as u32).saturating_sub(1) as usize;
        let bytes = source.read_page(index)?;
        let image = decode(&bytes)?.image;
        tracing::debug!(hash = %hash, page = cover_page, "导出默认封面页");
        let target = unique_path(dir, &base, format.extension());
        write_cover(&image, &target, format, max_size)
    }

    /// 当前封面缓存文件路径（`cover_file`；没有则 None）。
    fn custom_cover_path(&self, comic_id: i64) -> Result<Option<PathBuf>, LibraryError> {
        let relative: Option<String> = self
            .connection()?
            .query_row(
                "SELECT ci.cover_file FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
                 WHERE c.id = ?1 AND ci.cover_file IS NOT NULL",
                [comic_id],
                |row| row.get(0),
            )
            .ok();
        // `cover_file` 是相对封面缓存目录的路径（与 cover:// 协议一致）
        Ok(relative.map(|relative| self.cover_dir().join(relative)))
    }
}

/// 缩放并编码写出（`max_size` 为最长边上限；JPEG 会白底合成）。
fn write_cover(
    image: &image::RgbaImage,
    target: &Path,
    format: CoverExportFormat,
    max_size: Option<u32>,
) -> Result<PathBuf, LibraryError> {
    let mut image = image.clone();
    let limit = max_size.unwrap_or(DEFAULT_MAX_SIZE).max(1);
    let longest = image.width().max(image.height());
    if max_size != Some(0) && longest > limit {
        let scaled = fit_size(
            (image.width(), image.height()),
            (limit, limit),
            FitMode::Contain,
            false,
        );
        image = resize_to(&image, scaled, ResizeAlgorithm::Lanczos3)?;
    }
    let output = match format {
        CoverExportFormat::Png => OutputFormat::Png,
        _ => OutputFormat::Jpeg,
    };
    let bytes = encode_image(&image, output, JPEG_QUALITY)?;
    std::fs::write(target, bytes)?;
    Ok(target.to_path_buf())
}

/// 文件名主体：`系列 期号`，缺失时回退到文件名（去扩展名）。
fn cover_base_name(detail: &crate::metadata_edit::MetadataDetail, path: &Path) -> String {
    let series = detail.series.trim();
    let number = detail.number.trim();
    let fallback = path
        .file_stem()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "cover".to_string());
    let base = match (series.is_empty(), number.is_empty()) {
        (false, false) => format!("{series} {number}"),
        (false, true) => series.to_string(),
        _ => fallback,
    };
    sanitize_file_name(&base)
}

/// 去掉文件名里的路径分隔符等非法字符（保留中文与空格）。
fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|character| match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim().to_string();
    if trimmed.is_empty() {
        "cover".to_string()
    } else {
        trimmed
    }
}

/// 目标路径：重名时追加 ` (2)`、` (3)` …（LIB-23 验收：50 部不重名覆盖）。
fn unique_path(dir: &Path, base: &str, extension: &str) -> PathBuf {
    let first = dir.join(format!("{base}.{extension}"));
    if !first.exists() {
        return first;
    }
    for index in 2..10_000 {
        let candidate = dir.join(format!("{base} ({index}).{extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{base} (overflow).{extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// 建库 + 两本 CBZ（系列/期号相同，用于验证重名追加序号）。
    fn seeded() -> (tempfile::TempDir, LibraryStore, Vec<i64>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for index in 0..2 {
            let path = dir.path().join(format!("book{index}.cbz"));
            let file = std::fs::File::create(&path).expect("创建");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("ComicInfo.xml", options).expect("条目");
            writer
                .write_all(b"<ComicInfo><Series>Starfall</Series><Number>7</Number></ComicInfo>")
                .expect("元数据");
            for page in 1..=2 {
                writer
                    .start_file(format!("{page:03}.png"), options)
                    .expect("条目");
                let mut png = Vec::new();
                image::RgbaImage::from_pixel(120, 180, image::Rgba([10, 20, 30, 255]))
                    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                    .expect("编码");
                writer.write_all(&png).expect("图片");
            }
            writer.finish().expect("收尾");
        }
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let ids = store
            .list_comics(10)
            .expect("列表")
            .into_iter()
            .map(|row| row.id)
            .collect();
        (dir, store, ids)
    }

    #[test]
    fn exports_covers_with_collision_suffix_and_original_size() {
        let (dir, store, ids) = seeded();
        let out = dir.path().join("out");
        let summary = store
            .export_covers(&ids, &out, CoverExportFormat::Jpeg, Some(0))
            .expect("导出");
        assert_eq!(summary.written, 2);
        assert_eq!(summary.skipped, 0);

        // 同名漫画：第二本追加序号，不覆盖（LIB-23 验收）
        let first = out.join("Starfall 7.jpg");
        let second = out.join("Starfall 7 (2).jpg");
        assert!(first.exists(), "第一本应导出为 系列 期号.jpg");
        assert!(second.exists(), "重名应追加序号");

        // max_size = 0 → 原图尺寸（120×180），且能被系统解码
        let decoded = image::open(&first).expect("打开导出文件");
        assert_eq!((decoded.width(), decoded.height()), (120, 180));
    }

    #[test]
    fn resizes_to_the_requested_longest_edge() {
        let (dir, store, ids) = seeded();
        let out = dir.path().join("out");
        store
            .export_covers(&ids[..1], &out, CoverExportFormat::Png, Some(60))
            .expect("导出");
        let decoded = image::open(out.join("Starfall 7.png")).expect("打开");
        assert_eq!(decoded.width().max(decoded.height()), 60);
    }

    #[test]
    fn exports_custom_cover_from_cache() {
        let (dir, store, ids) = seeded();
        let comic_id = ids[0];
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(300, 450, image::Rgba([200, 30, 40, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        store.set_custom_cover(comic_id, &png).expect("自定义封面");
        assert!(store.cover_is_custom(comic_id).expect("标记"));

        let out = dir.path().join("out");
        let summary = store
            .export_covers(&[comic_id], &out, CoverExportFormat::Original, None)
            .expect("导出");
        assert_eq!(summary.written, 1);
        let exported = out.join("Starfall 7.jpg");
        assert!(exported.exists());
        // 自定义封面在库里是 512×768 内适配的缓存图
        let decoded = image::open(&exported).expect("打开");
        assert!(decoded.width() <= 512 && decoded.height() <= 768);

        // 设回默认封面页后标记应清除
        store
            .set_cover_page(comic_id, 2, None)
            .expect("设为第 2 页");
        assert!(!store.cover_is_custom(comic_id).expect("标记"));
    }

    #[test]
    fn rejects_empty_selection_and_unwritable_directory() {
        let (dir, store, ids) = seeded();
        assert!(
            store
                .export_covers(&[], &dir.path().join("out"), CoverExportFormat::Jpeg, None)
                .is_err()
        );
        assert!(CoverExportFormat::from_key("gif").is_err());

        // 目标目录不可写：用只读文件冒充目录，应立即报错且不产生半成品
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, b"file").expect("占位文件");
        assert!(
            store
                .export_covers(&ids, &blocked, CoverExportFormat::Jpeg, None)
                .is_err()
        );
    }
}
