//! 封面提取（见 `docs/05` LIB-07）。
//!
//! 输出：`<库根>/.comiclibrarian/cache/thumbs/<hash 前 2 位>/<hash>-<coverStamp>.jpg`
//! （320×480 内适配，JPEG q82；规格要求 WebP，但 `comic-imaging` 目前只支持 JPEG/PNG 输出，
//! 见 `docs/04` 第 6 节——格式差异登记在 `docs/08`）。
//!
//! `coverStamp` 是封面版本号：换封面页 / 自定义封面 / 重置封面时递增，界面用
//! `cover://thumb/<id>?v=<coverStamp>` 触发缓存失效（见 LIB-07 的失效规则）。

use std::path::{Path, PathBuf};

use comic_imaging::{
    FitMode, OutputFormat, ResizeAlgorithm, decode, encode_image, fit_size, resize_to,
};

use crate::error::LibraryError;

pub const COVER_WIDTH: u32 = 320;
pub const COVER_HEIGHT: u32 = 480;
const COVER_QUALITY: u8 = 82;

/// 从漫画文件提取封面并写入 `dest_dir`；`cover_page` 为 1 起的页码。
pub fn extract_cover_at(
    comic_path: &Path,
    dest_dir: &Path,
    hash: &str,
    cover_page: u32,
    cover_stamp: i64,
) -> Result<PathBuf, LibraryError> {
    let source = comic_archive::open_path(comic_path)?;
    if source.page_count() == 0 {
        return Err(LibraryError::Invalid("漫画没有可读页面".to_string()));
    }
    let index = cover_page.max(1).min(source.page_count() as u32) as usize - 1;
    let bytes = source.read_page(index)?;
    let mut image = decode(&bytes)?.image;

    let target = fit_size(
        (image.width(), image.height()),
        (COVER_WIDTH, COVER_HEIGHT),
        FitMode::Contain,
        false,
    );
    if (image.width(), image.height()) != target {
        image = resize_to(&image, target, ResizeAlgorithm::Lanczos3)?;
    }
    let encoded = encode_image(&image, OutputFormat::Jpeg, COVER_QUALITY)?;

    let dest = cover_path(dest_dir, hash, cover_stamp);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&dest, encoded)?;
    Ok(dest)
}

/// 兼容旧调用：默认取第 1 页、第 0 版封面。
pub fn extract_cover(
    comic_path: &Path,
    dest_dir: &Path,
    hash: &str,
) -> Result<PathBuf, LibraryError> {
    extract_cover_at(comic_path, dest_dir, hash, 1, 0)
}

/// 封面文件路径：按哈希前 2 位分桶 + 版本号命名（LIB-07）。
pub fn cover_path(dest_dir: &Path, hash: &str, cover_stamp: i64) -> PathBuf {
    // 哈希中的冒号不能出现在文件名里（`sha1:size` 形式）
    let safe_hash = hash.replace(':', "-");
    let bucket = bucket_of(&safe_hash);
    dest_dir
        .join(bucket)
        .join(format!("{safe_hash}-{cover_stamp}.jpg"))
}

/// 相对 `cover_dir` 的封面路径（写入 `comic_info.cover_file`）。
pub fn cover_relative_path(hash: &str, cover_stamp: i64) -> String {
    let safe_hash = hash.replace(':', "-");
    format!("{}/{safe_hash}-{cover_stamp}.jpg", bucket_of(&safe_hash))
}

/// 分桶目录名：哈希前 2 位（不足时用 `__`）。
fn bucket_of(safe_hash: &str) -> String {
    let bucket: String = safe_hash.chars().take(2).collect();
    if bucket.len() == 2 {
        bucket
    } else {
        "__".to_string()
    }
}

/// 删除同一哈希的旧版封面（换封面后清理，避免缓存无限增长）。
pub fn remove_other_versions(dest_dir: &Path, hash: &str, keep: &str) {
    let safe_hash = hash.replace(':', "-");
    let bucket = dest_dir.join(bucket_of(&safe_hash));
    let Ok(entries) = std::fs::read_dir(&bucket) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(&format!("{safe_hash}-")) && name != keep {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// 用任意图片字节写入封面（自定义封面，见 docs/05 LIB-22）。
pub fn write_custom_cover(
    dest_dir: &Path,
    hash: &str,
    image_bytes: &[u8],
    cover_stamp: i64,
) -> Result<PathBuf, LibraryError> {
    let mut image = decode(image_bytes)?.image;
    let target = fit_size(
        (image.width(), image.height()),
        (COVER_WIDTH, COVER_HEIGHT),
        FitMode::Contain,
        false,
    );
    if (image.width(), image.height()) != target {
        image = resize_to(&image, target, ResizeAlgorithm::Lanczos3)?;
    }
    let encoded = encode_image(&image, OutputFormat::Jpeg, COVER_QUALITY)?;
    let dest = cover_path(dest_dir, hash, cover_stamp);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&dest, encoded)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Write;

    fn write_cbz(dir: &Path, name: &str, width: u32, height: u32) -> PathBuf {
        let path = dir.join(name);
        let file = std::fs::File::create(&path).expect("创建 cbz");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("001.jpg", options).expect("条目");
        let mut rgba = RgbaImage::new(width, height);
        for (x, _y, pixel) in rgba.enumerate_pixels_mut() {
            *pixel = Rgba([(x % 256) as u8, 90, 140, 255]);
        }
        let rgb = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
        let mut buffer = Vec::new();
        rgb.write_to(&mut std::io::Cursor::new(&mut buffer), ImageFormat::Jpeg)
            .expect("编码");
        writer.write_all(&buffer).expect("写图片");
        writer.finish().expect("收尾");
        path
    }

    #[test]
    fn extracts_cover_with_bounded_size() {
        let dir = tempfile::tempdir().expect("tempdir");
        let comic = write_cbz(dir.path(), "a.cbz", 1200, 1800);
        let thumbs = dir.path().join("thumbs");

        let cover = extract_cover(&comic, &thumbs, "abc:123").expect("提取封面失败");

        assert!(cover.exists(), "封面文件应存在");
        assert_eq!(
            cover.file_name().and_then(|n| n.to_str()),
            Some("abc-123-0.jpg"),
            "文件名应带版本号"
        );
        assert_eq!(
            cover
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some("ab"),
            "应落在哈希前 2 位的分桶目录"
        );
        let decoded = decode(&std::fs::read(&cover).expect("读封面")).expect("解码封面");
        assert!(decoded.image.width() <= COVER_WIDTH, "宽度应受限");
        assert!(decoded.image.height() <= COVER_HEIGHT, "高度应受限");
    }

    #[test]
    fn missing_comic_reports_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let err = extract_cover(
            Path::new("/definitely/missing.cbz"),
            &dir.path().join("t"),
            "h",
        )
        .expect_err("应报错");
        assert!(matches!(err, LibraryError::Archive(_)), "{err:?}");
    }
}
