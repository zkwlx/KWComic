//! 基准：扫描入库与封面缩略图吞吐（见 `docs/08` M3-3 / M3-5）。
//!
//! 用法：`cargo bench -p comic-library-core --bench scan`

// 基准属于测试代码，允许 panic/expect
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::io::Write;
use std::path::Path;

use comic_library_core::{LibraryStore, ScanOptions, cover::extract_cover_at, scan_library};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

/// 写一本 `pages` 页的 CBZ（8×12 纯色 PNG，文件很小，只测扫描/封面路径）。
fn write_cbz(path: &Path, pages: u32) {
    let file = std::fs::File::create(path).expect("创建");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("ComicInfo.xml", options).expect("条目");
    writer
        .write_all(b"<ComicInfo><Series>Bench</Series><Number>1</Number></ComicInfo>")
        .expect("元数据");
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(320, 480, image::Rgba([40, 60, 80, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
    }
    writer.finish().expect("收尾");
}

/// 扫描 2,000 个文件（M3-3 的门槛场景；不含封面提取，封面见下一个基准）。
fn bench_scan(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "扫描基准库").expect("建库");
    for index in 0..2_000 {
        write_cbz(&dir.path().join(format!("{index:05}.cbz")), 2);
    }
    let options = || ScanOptions {
        extract_covers: false,
        max_files: 0,
        cancel: None,
        on_progress: None,
        pdfium_library: None,
        under: None,
    };
    c.bench_function("scan_2000_files", |bench| {
        bench.iter(|| {
            // 每轮先清空记录，保证测的是完整入库而不是“跳过”
            let connection = store.connection().expect("连接");
            connection
                .execute("DELETE FROM comic", [])
                .expect("清空 comic");
            drop(connection);
            black_box(scan_library(&store, options()).expect("扫描"))
        })
    });
}

/// 封面吞吐（M3-5 / LIB-07：≥ 20 张/s）。
fn bench_covers(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("tempdir");
    let covers = 200;
    for index in 0..covers {
        write_cbz(&dir.path().join(format!("{index:05}.cbz")), 3);
    }
    let cache = dir.path().join("cache");
    let mut group = c.benchmark_group("covers");
    group.sample_size(10);
    group.bench_function("extract_200_covers", |bench| {
        let mut index = 0usize;
        bench.iter(|| {
            let source = dir.path().join(format!("{:05}.cbz", index % covers));
            index += 1;
            black_box(
                extract_cover_at(&source, &cache, &format!("bench-{index}"), 1, 0, None)
                    .expect("封面"),
            )
        })
    });
    group.finish();
}

criterion_group!(benches, bench_scan, bench_covers);
criterion_main!(benches);
