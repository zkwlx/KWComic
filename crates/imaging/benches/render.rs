//! 基准：解码 → 缩放 → 编码（`cargo bench -p comic-imaging`）。
//!
//! `resize_*` 是阅读器交付路径的缩小场景：4000×6000 页在 1280×860 视口（Retina 2×）下的目标
//! 尺寸约 1146×1720，2026-09-30 的实测口径见 `docs/12` 的性能记录。

// 基准属于测试代码，允许 panic/expect
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use comic_imaging::{FitMode, RenderOptions, ResizeAlgorithm, render, resize_to};
use criterion::{Criterion, criterion_group, criterion_main};
use image::{ImageFormat, Rgba, RgbaImage};

fn synthetic_page(width: u32, height: u32) -> Vec<u8> {
    let mut rgba = RgbaImage::new(width, height);
    for (x, y, pixel) in rgba.enumerate_pixels_mut() {
        let value = ((x / 7 + y / 11) % 256) as u8;
        *pixel = Rgba([value, value.wrapping_add(40), value.wrapping_add(90), 255]);
    }
    // JPEG 编码需要 RGB8
    let image = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
    let mut bytes = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .expect("编码 JPEG");
    bytes
}

fn bench_render(c: &mut Criterion) {
    let medium = synthetic_page(1600, 2400);
    let medium_options = RenderOptions {
        target: (1200, 1800),
        fit: FitMode::Contain,
        ..RenderOptions::default()
    };
    c.bench_function("render_1600x2400_to_1200x1800", |b| {
        b.iter(|| render(&medium, &medium_options).expect("渲染失败"))
    });

    // 冷翻页门槛场景：4K 扫描页 → 适配 1600×2400（docs/02 第 11 节要求 ≤ 400 ms）
    let large = synthetic_page(4000, 6000);
    let large_options = RenderOptions {
        target: (1600, 2400),
        fit: FitMode::Contain,
        ..RenderOptions::default()
    };
    c.bench_function("render_4000x6000_to_1600x2400", |b| {
        b.iter(|| render(&large, &large_options).expect("渲染失败"))
    });

    // 直通模式（无需解码/编码）应接近零成本
    let passthrough_options = RenderOptions {
        target: (8192, 8192),
        fit: FitMode::Contain,
        ..RenderOptions::default()
    };
    c.bench_function("passthrough_4000x6000", |b| {
        b.iter(|| render(&large, &passthrough_options).expect("渲染失败"))
    });

    // 阅读器交付路径的缩小（Lanczos3 = FIR 超采样两段式）：4000×6000 → 1146×1720
    let decoded = image::load_from_memory(&large).expect("解码").to_rgba8();
    c.bench_function("resize_4000x6000_to_1146x1720_lanczos3", |b| {
        b.iter(|| resize_to(&decoded, (1146, 1720), ResizeAlgorithm::Lanczos3).expect("缩放失败"))
    });
}

criterion_group!(benches, bench_render);
criterion_main!(benches);
