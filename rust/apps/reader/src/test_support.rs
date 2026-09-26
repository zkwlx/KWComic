//! 应用层测试用的 CBZ 生成器。

use std::io::Write;
use std::path::Path;

use image::{Rgba, RgbaImage};

pub fn write_cbz(
    dir: &Path,
    name: &str,
    pages: u32,
    width: u32,
    height: u32,
) -> std::path::PathBuf {
    let path = dir.join(name);
    let file = std::fs::File::create(&path).expect("创建 cbz");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.jpg"), options)
            .expect("开始条目");
        let mut rgba = RgbaImage::new(width, height);
        let tint = (page * 30 % 220) as u8;
        for (x, y, pixel) in rgba.enumerate_pixels_mut() {
            *pixel = Rgba([tint, (x % 256) as u8, (y % 256) as u8, 255]);
        }
        let image = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
        let mut buffer = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut buffer),
                image::ImageFormat::Jpeg,
            )
            .expect("编码");
        writer.write_all(&buffer).expect("写图片");
    }
    writer.finish().expect("收尾");
    path
}

/// 生成含一页损坏数据的 CBZ（READ-30 验收样本：损坏页可跳过并继续）。
pub fn write_corrupt_cbz(
    dir: &Path,
    name: &str,
    pages: u32,
    corrupt_page: u32,
    width: u32,
    height: u32,
) -> std::path::PathBuf {
    let path = dir.join(name);
    let file = std::fs::File::create(&path).expect("创建 cbz");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.jpg"), options)
            .expect("开始条目");
        if page == corrupt_page {
            // 声明是 JPEG 但不是可解码的数据：解码阶段才会失败
            writer
                .write_all(b"\xff\xd8\xff\xe0 not a real jpeg")
                .expect("写坏页");
            continue;
        }
        let mut rgba = image::RgbaImage::new(width, height);
        let tint = (page * 30 % 220) as u8;
        for (x, y, pixel) in rgba.enumerate_pixels_mut() {
            *pixel = image::Rgba([tint, (x % 256) as u8, (y % 256) as u8, 255]);
        }
        let image = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
        let mut buffer = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut buffer),
                image::ImageFormat::Jpeg,
            )
            .expect("编码");
        writer.write_all(&buffer).expect("写图片");
    }
    writer.finish().expect("收尾");
    path
}
