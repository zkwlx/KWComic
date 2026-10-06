//! 基准：解码 → 缩放 → 编码（`cargo bench -p comic-imaging --bench render`）。
//!
//! `resize_*` 是阅读器交付路径的缩小场景：4000×6000 页在 1280×860 视口（Retina 2×）下的目标
//! 尺寸约 1146×1720，2026-09-30 的实测口径见 `docs/12` 的性能记录。
//!
//! 2026-10-05（`docs/15` R2）：`imaging::pipeline` 已删除（唯一真实管线在
//! `crates/app/src/reader/pages/`）。这里改成直接组合 `decode / fit_size / resize_to /
//! encode_image` 测同一批场景，基准名保持不变，便于和 `bench-results/` 里的历史数字对比。

// 基准属于测试代码，允许 panic/expect
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use comic_imaging::{
    FitMode, OutputFormat, PixelRegion, RegionRequest, ResizeAlgorithm, Rotation, apply_rotation,
    decode, deliver_region, encode_image, fit_size, probe_dimensions, resize_to,
};
use criterion::{Criterion, criterion_group, criterion_main};
use image::{ImageFormat, Rgba, RgbaImage};
use std::hint::black_box;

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

/// 交付一页：解码（含 EXIF 定向）→ contain 缩放 → JPEG 编码，与真实管线同一组零件。
fn deliver_page(source: &[u8], target: (u32, u32), quality: u8) -> Vec<u8> {
    let decoded = decode(source).expect("解码失败");
    let mut image = decoded.image;
    if decoded.rotation != Rotation::None {
        image = apply_rotation(&image, decoded.rotation);
    }
    let fit = fit_size(
        (image.width(), image.height()),
        target,
        FitMode::Contain,
        true,
    );
    if (image.width(), image.height()) != fit {
        image = resize_to(&image, fit, ResizeAlgorithm::Lanczos3).expect("缩放失败");
    }
    encode_image(&image, OutputFormat::Jpeg, quality).expect("编码失败")
}

fn bench_render(c: &mut Criterion) {
    let medium = synthetic_page(1600, 2400);
    c.bench_function("render_1600x2400_to_1200x1800", |b| {
        b.iter(|| black_box(deliver_page(&medium, (1200, 1800), 88)))
    });

    // 冷翻页门槛场景：4K 扫描页 → 适配 1600×2400（docs/02 第 11 节要求 ≤ 400 ms）
    let large = synthetic_page(4000, 6000);
    c.bench_function("render_4000x6000_to_1600x2400", |b| {
        b.iter(|| black_box(deliver_page(&large, (1600, 2400), 88)))
    });

    // 只读图片头的成本（连续滚动的页尺寸探测走它，见 `probe_dimensions`）
    c.bench_function("probe_dimensions_4000x6000", |b| {
        b.iter(|| black_box(probe_dimensions(&large)))
    });

    // 阅读器交付路径的缩小（Lanczos3 = FIR 超采样两段式）：4000×6000 → 1146×1720
    let decoded = image::load_from_memory(&large).expect("解码").to_rgba8();
    c.bench_function("resize_4000x6000_to_1146x1720_lanczos3", |b| {
        b.iter(|| resize_to(&decoded, (1146, 1720), ResizeAlgorithm::Lanczos3).expect("缩放失败"))
    });

    // ── 放大镜切片（`docs/17` #5 第一步）──
    // 口径：4K 页（4000×6000）在屏上 800×1200 逻辑像素、设备像素比 2、镜片 220×160、放大 2×。
    // 旧路径 = 整页缩到「显示 × 倍数 × dpr」= 3200×4800（先撞 4096 单边预算 → 2731×4096）；
    // 新路径 = 先裁「镜片 ÷ 倍数」对应的一块（550×400 源像素）再缩到「镜片 × dpr」= 440×320。
    c.bench_function("resize_4000x6000_to_2731x4096_lanczos3", |b| {
        b.iter(|| resize_to(&decoded, (2731, 4096), ResizeAlgorithm::Lanczos3).expect("缩放失败"))
    });
    let magnifier_region = RegionRequest {
        region: PixelRegion {
            x: 1500,
            y: 2600,
            width: 550,
            height: 400,
        },
        target: (440, 320),
        algorithm: ResizeAlgorithm::Lanczos3,
    };
    c.bench_function(
        "deliver_region_4000x6000_crop550x400_to_440x320_lanczos3",
        |b| b.iter(|| deliver_region(&decoded, magnifier_region).expect("切片失败")),
    );
}

criterion_group!(benches, bench_render);
criterion_main!(benches);
