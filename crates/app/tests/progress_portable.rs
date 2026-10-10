//! 阅读进度便携导出 / 导入的应用层编排（`docs/17` #18）。
//!
//! 不初始化 Slint 后端：只测 `library::app::portable` 的两个纯函数——书库 JSON 与
//! 阅读器状态库书签的读写打通，以及跨库（同内容 = 同哈希）搬迁的结果。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::Path;

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_reader_core::ReaderStateStore;
use comic_suite_desktop::library::app::portable::{export_progress_to, import_progress_from};

/// 造一本 4 页 CBZ（内容固定 → 拷贝到别的库也是同一个内容哈希）。
fn write_cbz(path: &Path) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for page in 1..=4 {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("写条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(20, 30, image::Rgba([page * 30, 80, 120, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

fn hash_of(store: &LibraryStore, comic_id: i64) -> String {
    let connection = store.connection().expect("连接");
    connection
        .query_row(
            "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
            [comic_id],
            |row| row.get(0),
        )
        .expect("哈希")
}

#[test]
fn exports_and_imports_progress_with_bookmarks_across_libraries() {
    // ── 源库：进度 3/4、评分 4.5、标签 + 列表、书签 2/4 ──
    let temp = tempfile::tempdir().expect("tempdir");
    let root_a = temp.path().join("库 A");
    std::fs::create_dir_all(&root_a).expect("建目录");
    write_cbz(&root_a.join("book.cbz"));
    let store_a = LibraryStore::create(&root_a, "库 A").expect("建库");
    scan_library(&store_a, ScanOptions::default()).expect("扫描");
    let comic_a = store_a.list_comics(1).expect("列表")[0].id;
    let hash = hash_of(&store_a, comic_a);
    store_a.set_progress(comic_a, 3, false).expect("进度");
    store_a.set_rating(comic_a, 4.5).expect("评分");
    let label = store_a.create_label("科幻", None).expect("标签");
    store_a
        .set_comic_label(comic_a, label.id, true)
        .expect("打标签");
    let list = store_a.create_reading_list("周末").expect("列表");
    store_a
        .set_comic_in_list(comic_a, list.id, true)
        .expect("加列表");
    let reader_db_a = temp.path().join("data-a/reader-state.db");
    {
        let reader = ReaderStateStore::open(&reader_db_a).expect("阅读器状态库");
        reader
            .import_bookmarks(&hash, &root_a.join("book.cbz"), "book.cbz", 4, [2, -1, 4])
            .expect("写书签");
    }

    let out = temp.path().join("progress.json");
    let outcome = export_progress_to(&store_a, &reader_db_a, &out, 1_700_000_000).expect("导出");
    assert_eq!(outcome.entries, 1);
    assert_eq!(outcome.with_bookmarks, 1, "这本书有书签");
    let json = std::fs::read_to_string(&out).expect("读导出文件");
    assert!(
        json.contains("\"bookmarks\""),
        "导出文件应含书签字段：{json}"
    );

    // ── 目标库：同内容副本（哈希相同）→ 导入 ──
    let root_b = temp.path().join("库 B");
    std::fs::create_dir_all(&root_b).expect("建目录");
    std::fs::copy(root_a.join("book.cbz"), root_b.join("book.cbz")).expect("复制");
    let store_b = LibraryStore::create(&root_b, "库 B").expect("建库");
    scan_library(&store_b, ScanOptions::default()).expect("扫描");
    let comic_b = store_b.list_comics(1).expect("列表")[0].id;
    assert_eq!(hash_of(&store_b, comic_b), hash);
    let reader_db_b = temp.path().join("data-b/reader-state.db");

    let outcome = import_progress_from(&store_b, &reader_db_b, &out).expect("导入");
    assert_eq!(outcome.summary.matched, 1);
    assert_eq!(outcome.summary.unknown, 0);
    assert_eq!(outcome.bookmarks, 1, "书签应写进目标机的阅读器状态库");

    let state = store_b.reading_state(comic_b).expect("状态");
    assert_eq!(state.current_page, 3);
    assert_eq!(state.rating, 4.5);
    let taxonomy = store_b.taxonomy_of_comic(comic_b).expect("归属");
    let labels = store_b.list_labels().expect("标签");
    assert_eq!(labels.len(), 1, "同名标签复用");
    assert!(taxonomy.label_ids.contains(&labels[0].id));
    let lists = store_b.list_reading_lists().expect("列表");
    assert_eq!(lists.len(), 1, "同名列表复用");
    assert!(taxonomy.list_ids.contains(&lists[0].id));

    let reader_b = ReaderStateStore::open(&reader_db_b).expect("阅读器状态库");
    assert_eq!(
        reader_b.bookmarks_of(&hash).expect("读书签"),
        Some([2, -1, 4]),
        "书签应随导入落地"
    );

    // ── 导入坏文件：给可读错误，不动库 ──
    let bad = temp.path().join("bad.json");
    std::fs::write(&bad, "{ not json").expect("写坏文件");
    let error = import_progress_from(&store_b, &reader_db_b, &bad).expect_err("坏文件应报错");
    let message = error.to_string();
    assert!(
        message.contains("进度") || message.contains("JSON"),
        "错误信息应可读：{message}"
    );
}
