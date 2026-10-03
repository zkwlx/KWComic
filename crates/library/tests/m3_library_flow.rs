//! M3 书库主流程集成测试（真实临时目录 + 真实 SQLite，见 `docs/09` 第 1 节的集成测试层）。
//!
//! 覆盖：扫描建库 → 目录树与计数 → 按目录/标签/列表查询 → 列表拖拽顺序 → 强制重扫 → 清理缺失。

#![allow(clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::Path;

use comic_library_core::{
    LibraryFilter, LibraryStore, ScanOptions, SearchQuery, SortKey, rescan_comic, scan_library,
};

fn write_cbz(dir: &Path, relative: &str, pages: u32, series: &str, number: &str) {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("建目录");
    }
    let file = std::fs::File::create(&path).expect("创建 cbz");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("ComicInfo.xml", options).expect("条目");
    writer
        .write_all(
            format!(
                "<ComicInfo><Series>{series}</Series><Number>{number}</Number>\
                 <Penciller>Lee</Penciller><Count>12</Count><Notes>扫描版</Notes></ComicInfo>"
            )
            .as_bytes(),
        )
        .expect("写元数据");
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("条目");
        let mut buffer = Vec::new();
        let image = image::RgbaImage::from_pixel(8, 12, image::Rgba([80, 40, 20, 255]));
        image::DynamicImage::ImageRgba8(image)
            .write_to(
                &mut std::io::Cursor::new(&mut buffer),
                image::ImageFormat::Png,
            )
            .expect("编码");
        writer.write_all(&buffer).expect("写图片");
    }
    writer.finish().expect("收尾");
}

#[test]
fn scans_browses_orders_and_rescans_a_library() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "集成测试库").expect("建库");
    write_cbz(dir.path(), "根.cbz", 1, "根目录", "0");
    write_cbz(dir.path(), "连载/第一卷/01.cbz", 2, "连载", "1");
    write_cbz(dir.path(), "连载/第一卷/02.cbz", 3, "连载", "2");
    write_cbz(dir.path(), "连载/第二卷.cbz", 4, "连载", "3");

    let summary = scan_library(&store, ScanOptions::default()).expect("扫描");
    assert_eq!(summary.added, 4);
    assert_eq!(summary.failed, 0);

    // 目录树：层级 + 计数（含子目录）
    let folders = store.list_folders().expect("目录树");
    let paths: Vec<&str> = folders.iter().map(|node| node.path.as_str()).collect();
    assert_eq!(paths, vec!["连载", "连载/第一卷"]);
    let series = folders
        .iter()
        .find(|node| node.path == "连载")
        .expect("连载");
    assert_eq!(series.total_comic_count, 3);
    assert_eq!(series.folder_count, 1);

    // 按目录限定：含子目录，不含根目录漫画
    let scoped = store
        .search(&SearchQuery {
            folder_id: Some(series.id),
            ..Default::default()
        })
        .expect("按目录查询");
    assert_eq!(scoped.len(), 3);
    assert!(scoped.iter().all(|comic| comic.file_name != "根.cbz"));

    // 标签范围与默认列表计数
    let label = store.create_label("重读", None).expect("建标签");
    store
        .set_comic_label(scoped[0].id, label.id, true)
        .expect("打标签");
    let by_label = store
        .search(&SearchQuery {
            label_id: Some(label.id),
            ..Default::default()
        })
        .expect("按标签");
    assert_eq!(by_label.len(), 1);
    assert_eq!(store.view_counts().expect("计数").all, 4);

    // 阅读列表：加入 → 拖拽顺序 → 重开库后顺序保持
    let list = store.create_reading_list("2026 待读").expect("建列表");
    let ids: Vec<i64> = scoped.iter().map(|comic| comic.id).collect();
    for comic_id in &ids {
        store
            .set_comic_in_list(*comic_id, list.id, true)
            .expect("加入列表");
    }
    let mut reversed = ids.clone();
    reversed.reverse();
    store
        .reorder_reading_list(list.id, &reversed)
        .expect("重排");
    let reopened = LibraryStore::open(dir.path()).expect("重开库");
    let ordered: Vec<i64> = reopened
        .search(&SearchQuery {
            list_id: Some(list.id),
            ..Default::default()
        })
        .expect("列表顺序")
        .into_iter()
        .map(|comic| comic.id)
        .collect();
    assert_eq!(ordered, reversed, "拖拽顺序应持久化");

    // 强制重扫：库里记账值已等于新文件 → 普通扫描跳过，强制重扫刷新
    let target = scoped
        .iter()
        .find(|comic| comic.file_name == "01.cbz")
        .expect("01.cbz")
        .clone();
    std::fs::remove_file(dir.path().join(&target.path)).expect("删旧文件");
    write_cbz(dir.path(), "连载/第一卷/01.cbz", 5, "连载", "1");
    let metadata = std::fs::metadata(dir.path().join(&target.path)).expect("新文件");
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    store
        .connection()
        .expect("连接")
        .execute(
            "UPDATE comic SET size_bytes = ?1, mtime = ?2 WHERE id = ?3",
            rusqlite::params![metadata.len() as i64, mtime, target.id],
        )
        .expect("改写记账值");
    assert_eq!(
        scan_library(&store, ScanOptions::default())
            .expect("重扫")
            .updated,
        0
    );
    rescan_comic(&store, target.id, None).expect("强制重扫");
    let refreshed = store
        .list_comics(0)
        .expect("列表")
        .into_iter()
        .find(|comic| comic.id == target.id)
        .expect("记录仍在");
    assert_eq!(refreshed.page_count, 5);
    assert_eq!(
        store
            .search(&SearchQuery {
                list_id: Some(list.id),
                filter: LibraryFilter::All,
                ..Default::default()
            })
            .expect("列表仍可查")
            .len(),
        3,
        "强制重扫不应产生重复记录"
    );

    // 缺失 → 清理
    std::fs::remove_file(dir.path().join("连载/第二卷.cbz")).expect("删文件");
    let missing = scan_library(&store, ScanOptions::default()).expect("再扫");
    assert_eq!(missing.missing, 1);
    assert_eq!(store.count_missing().expect("缺失计数"), 1);
    assert_eq!(store.purge_missing().expect("清理缺失"), 1);
    assert_eq!(store.count_missing().expect("缺失计数"), 0);

    // ComicInfo 20 字段映射（M3-4）：新字段可被搜索语法命中
    let by_penciller = store
        .search(&SearchQuery {
            keyword: "penciller:Lee".to_string(),
            ..Default::default()
        })
        .expect("按画师搜索");
    assert_eq!(by_penciller.len(), 3, "样本里有 3 本写了 Penciller");

    // 排序键照常工作（文件名）
    let by_name = store
        .search(&SearchQuery {
            sort: SortKey::FileName,
            ..Default::default()
        })
        .expect("按文件名");
    assert_eq!(by_name.len(), 3);
}
