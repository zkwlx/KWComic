//! 基准：三种交付格式的编码耗时与体积（M4-11 的 WebP 评估，见 `docs/04` 第 6 节）。
//!
//! 用法：`cargo bench -p comic-imaging --bench encoding`
//! 体积（字节）在每次运行开始时打印一次，用于写入 `bench-results/imaging-encoding.json`。

// 基准属于测试代码，允许 panic/expect
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use comic_imaging::{OutputFormat, encode_image};
use criterion::{Criterion, criterion_group, criterion_main};
use image::{Rgba, RgbaImage};
use std::hint::black_box;

/// 照片类页面：连续渐变 + 少量噪声，接近扫描页。
fn photo_page(width: u32, height: u32) -> RgbaImage {
    let mut image = RgbaImage::new(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let base = ((x * 255 / width.max(1)) as u8).wrapping_add((y / 9) as u8);
        let noise = ((x * 7 + y * 13) % 17) as u8;
        *pixel = Rgba([
            base,
            base.wrapping_add(noise),
            base.wrapping_sub(noise),
            255,
        ]);
    }
    image
}

/// 线稿类页面：少量纯色 + 大块白底，接近黑白漫画。
fn line_art_page(width: u32, height: u32) -> RgbaImage {
    let mut image = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for x in 0..width {
        for y in 0..height {
            let on_line = (x % 37 == 0) || (y % 53 == 0) || ((x + y) % 211 == 0);
            if on_line {
                image.put_pixel(x, y, Rgba([16, 16, 20, 255]));
            }
        }
    }
    image
}

fn report_size(label: &str, image: &RgbaImage, format: OutputFormat) {
    let bytes = encode_image(image, format, 88).expect("编码失败");
    println!("{label} {format:?}: {} bytes", bytes.len());
}

fn bench_encoding(c: &mut Criterion) {
    let photo = photo_page(1600, 2400);
    let line_art = line_art_page(1600, 2400);
    let baseline = std::hint::black_box(photo.clone());
    report_size("photo", &baseline, OutputFormat::Jpeg);
    report_size("photo", &baseline, OutputFormat::Png);
    report_size("photo", &baseline, OutputFormat::Webp);
    let baseline = std::hint::black_box(line_art.clone());
    report_size("line-art", &baseline, OutputFormat::Jpeg);
    report_size("line-art", &baseline, OutputFormat::Png);
    report_size("line-art", &baseline, OutputFormat::Webp);

    for (label, format) in [
        ("jpeg", OutputFormat::Jpeg),
        ("png", OutputFormat::Png),
        ("webp_lossless", OutputFormat::Webp),
    ] {
        c.bench_function(&format!("photo_1600x2400_{label}"), |b| {
            b.iter(|| encode_image(black_box(&photo), format, 88).expect("编码失败"))
        });
        c.bench_function(&format!("line_art_1600x2400_{label}"), |b| {
            b.iter(|| encode_image(black_box(&line_art), format, 88).expect("编码失败"))
        });
    }
}

criterion_group!(benches, bench_encoding);
criterion_main!(benches);
