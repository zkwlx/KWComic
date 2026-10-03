//! 测试用 fixture：用 zip + image 生成 CBZ，避免二进制样本入库。

use std::io::Write;
use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};

/// pdfium 动态库：优先 `CS_PDFIUM_LIB`，其次仓库开发用的 `crates/app/vendor/pdfium/lib/`。
///
/// 找不到就返回 `None` —— 用到它的用例应打印一行「跳过」而不是失败（CI / 新机器没有预编译库）。
pub fn pdfium_library() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("CS_PDFIUM_LIB") {
        let path = PathBuf::from(path);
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

/// 生成含 `pages` 页、每页 `width`×`height` 的 CBZ。
pub fn write_cbz(dir: &Path, name: &str, pages: u32, width: u32, height: u32) -> PathBuf {
    let path = dir.join(name);
    let file = std::fs::File::create(&path).expect("创建 cbz");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.jpg"), options)
            .expect("开始条目");
        let image = page_image(page, width, height);
        // ZipWriter 不支持 Seek，先编码到内存再写入条目
        let mut buffer = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut buffer),
                image::ImageFormat::Jpeg,
            )
            .expect("编码图片");
        writer.write_all(&buffer).expect("写图片");
    }
    writer.finish().expect("收尾");
    path
}

fn page_image(page: u32, width: u32, height: u32) -> image::RgbImage {
    let mut rgba = RgbaImage::new(width, height);
    let tint = (page * 20 % 200) as u8;
    for (x, y, pixel) in rgba.enumerate_pixels_mut() {
        *pixel = Rgba([tint, (x % 256) as u8, (y % 256) as u8, 255]);
    }
    image::DynamicImage::ImageRgba8(rgba).to_rgb8()
}

/// 把任意字节写成文件（用于非漫画文件测试）。
#[allow(dead_code)]
pub fn write_raw(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    let mut file = std::fs::File::create(&path).expect("创建文件");
    file.write_all(bytes).expect("写入");
    path
}
