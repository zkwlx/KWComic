//! 封面提取（见 `docs/05` LIB-07）。
//!
//! 输出：`<库根>/.comiclibrarian/cache/thumbs/<hash>.jpg`（320×480 内适配，JPEG q82）。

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

    std::fs::create_dir_all(dest_dir)?;
    // 哈希中的冒号不能出现在文件名里
    let safe_hash = hash.replace(':', "-");
    let dest = dest_dir.join(format!("{safe_hash}.jpg"));
    std::fs::write(&dest, encoded)?;
    Ok(dest)
}

/// 兼容旧调用：默认取第 1 页。
pub fn extract_cover(
    comic_path: &Path,
    dest_dir: &Path,
    hash: &str,
) -> Result<PathBuf, LibraryError> {
    extract_cover_at(comic_path, dest_dir, hash, 1)
}

/// 封面文件路径（与内容哈希一一对应）。
pub fn cover_path(dest_dir: &Path, hash: &str) -> PathBuf {
    dest_dir.join(format!("{}.jpg", hash.replace(':', "-")))
}

/// 用任意图片字节写入封面（自定义封面，见 docs/05 LIB-22）。
pub fn write_custom_cover(
    dest_dir: &Path,
    hash: &str,
    image_bytes: &[u8],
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
    std::fs::create_dir_all(dest_dir)?;
    let dest = cover_path(dest_dir, hash);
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
            Some("abc-123.jpg")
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
