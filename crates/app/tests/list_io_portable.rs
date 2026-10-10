//! 阅读列表 CBL / CSV 的应用层导入导出（`docs/17` #22）。
//!
//! 不初始化 Slint 后端：只测 `library::app::list_io` 的两个纯函数——按扩展名选格式、
//! 文件读写、跨库匹配（CBL 靠 series/number，CSV 靠内容哈希）。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::Path;

use comic_library_core::{LibraryStore, MetadataPatch, ScanOptions, scan_library};
use comic_suite_desktop::library::app::list_io::{
    export_reading_list_to, import_reading_list_from,
};

/// 造一本 3 页 CBZ（内容随 `seed` 不同 → 每本 hash 不同）。
fn write_cbz(path: &Path, seed: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for page in 1..=3 {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("写条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(20, 30, image::Rgba([seed * 40 + page, 80, 120, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

/// 建库 + 3 本不同内容的 CBZ（series/number/volume 写进库）。
fn seeded(
    dir: &Path,
    name: &str,
    series: &str,
    books: &[(&str, &str)],
) -> (tempfile::TempDir, LibraryStore, Vec<i64>) {
    let temp = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir, name).expect("建库");
    for index in 0..books.len() {
        write_cbz(&dir.join(format!("book-{index}.cbz")), index as u8);
    }
    scan_library(&store, ScanOptions::default()).expect("扫描");
    let rows = store.list_comics(100).expect("列表");
    let mut ids = Vec::new();
    for (index, (number, volume)) in books.iter().enumerate() {
        let file_name = format!("book-{index}.cbz");
        let comic_id = rows
            .iter()
            .find(|row| row.file_name == file_name)
            .expect("入库")
            .id;
        store
            .update_metadata(
                comic_id,
                &MetadataPatch {
                    series: Some(series.to_string()),
                    number: Some(number.to_string()),
                    volume: Some(volume.to_string()),
                    ..MetadataPatch::default()
                },
                None,
                1_700_000_000,
            )
            .expect("写元数据");
        ids.push(comic_id);
    }
    (temp, store, ids)
}

#[test]
fn exports_and_imports_reading_lists_by_extension() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root_a = temp.path().join("库 A");
    std::fs::create_dir_all(&root_a).expect("建目录");
    let (_temp_a, store_a, ids_a) = seeded(
        &root_a,
        "库 A",
        "星落",
        &[("1", "1"), ("2", "1"), ("3", "1")],
    );
    let list = store_a.create_reading_list("周末").expect("列表");
    store_a
        .set_comic_in_list(ids_a[1], list.id, true)
        .expect("加 2");
    store_a
        .set_comic_in_list(ids_a[0], list.id, true)
        .expect("加 1");

    // CBL：靠 series + number 匹配
    let cbl_path = temp.path().join("周末.cbl");
    let outcome = export_reading_list_to(&store_a, list.id, &cbl_path).expect("导出 CBL");
    assert!(!outcome.csv);
    assert_eq!(outcome.entries, 2);
    assert!(
        std::fs::read_to_string(&cbl_path)
            .expect("读")
            .contains("<Name>周末</Name>")
    );

    let root_b = temp.path().join("库 B");
    std::fs::create_dir_all(&root_b).expect("建目录");
    let (_temp_b, store_b, _ids_b) = seeded(
        &root_b,
        "库 B",
        "星落",
        &[("1", "1"), ("2", "1"), ("3", "1")],
    );
    let summary = import_reading_list_from(&store_b, &cbl_path, "周末").expect("导入 CBL");
    assert_eq!((summary.matched, summary.unmatched), (2, 0));
    assert_eq!(summary.list_name, "周末");

    // CSV（扩展名大小写不敏感 → 仍按 CSV 处理）：靠内容哈希匹配，
    // 目标库把元数据换成完全不同的系列，只有 hash 能对上。
    let csv_path = temp.path().join("周末.CSV");
    let outcome = export_reading_list_to(&store_a, list.id, &csv_path).expect("导出 CSV");
    assert!(outcome.csv);
    assert_eq!(outcome.entries, 2);

    let root_c = temp.path().join("库 C");
    std::fs::create_dir_all(&root_c).expect("建目录");
    let (_temp_c, store_c, _ids_c) = seeded(
        &root_c,
        "库 C",
        "另一个系列",
        &[("9", "9"), ("8", "9"), ("7", "9")],
    );
    let summary = import_reading_list_from(&store_c, &csv_path, "周末").expect("导入 CSV");
    assert_eq!((summary.matched, summary.unmatched), (2, 0));

    // 坏文件：给可读错误
    let bad = temp.path().join("bad.cbl");
    std::fs::write(&bad, "<ReadingList><Name>x</Name><Books/></ReadingList>").expect("写");
    let error = import_reading_list_from(&store_c, &bad, "bad").expect_err("应报错");
    assert!(error.to_string().contains("CBL"), "错误信息应可读：{error}");
}
