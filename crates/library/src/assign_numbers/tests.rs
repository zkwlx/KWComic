//! 编号（LIB-27） 单测（`crates/library/src/assign_numbers.rs` 的子模块）。

use std::io::Write;

use super::*;
use crate::query::{SearchQuery, SortKey};

/// 建一个库：每本一个 zip，`ComicInfo.xml` 带系列与期号（标题带序号，保证内容哈希互不相同）。
fn seeded(books: &[(&str, &str, &str)]) -> (tempfile::TempDir, LibraryStore, Vec<i64>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    for (index, (file_name, series, number)) in books.iter().enumerate() {
        let path = dir.path().join(file_name);
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        writer
            .write_all(
                format!(
                    "<ComicInfo><Title>Book {index}</Title><Series>{series}</Series><Number>{number}</Number></ComicInfo>"
                )
                .as_bytes(),
            )
            .expect("元数据");
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([10, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
    }
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
    let ids: Vec<i64> = store
        .list_comics(100)
        .expect("列表")
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids.len(), books.len(), "应全部入库");
    (dir, store, ids)
}

/// 文件名 → `comic.id`（`list_comics` 按文件名排序，测试里按名字定位更稳）。
fn comic_id(store: &LibraryStore, file_name: &str) -> i64 {
    store
        .list_comics(100)
        .expect("列表")
        .into_iter()
        .find(|row| row.file_name == file_name)
        .expect("存在该文件")
        .id
}

/// 库内 id → (系列, 期号)，供断言使用。
fn numbers(store: &LibraryStore) -> Vec<(String, String)> {
    store
        .list_comics(100)
        .expect("列表")
        .into_iter()
        .map(|row| (row.series, row.number))
        .collect()
}

fn options(start: i64, step: i64, only_empty: bool) -> AssignNumbersOptions {
    AssignNumbersOptions {
        start,
        step,
        only_empty,
    }
}

#[test]
fn rejects_invalid_options() {
    let (_dir, store, ids) = seeded(&[("a.cbz", "Starfall", "")]);
    assert!(
        store
            .assign_numbers_preview(&ids, options(-1, 1, false))
            .is_err()
    );
    assert!(
        store
            .assign_numbers_preview(&ids, options(1, 0, false))
            .is_err()
    );
    assert!(
        store
            .assign_numbers_preview(&[], options(1, 1, false))
            .is_err()
    );
}

#[test]
fn preview_numbers_in_order_and_skips_numbered_rows() {
    let (_dir, store, ids) = seeded(&[
        ("a.cbz", "Starfall", ""),
        ("b.cbz", "Starfall", "9"),
        ("c.cbz", "Starfall", ""),
    ]);
    let preview = store
        .assign_numbers_preview(&ids, options(1, 1, true))
        .expect("预览");
    assert_eq!(
        preview
            .rows
            .iter()
            .map(|row| row.status)
            .collect::<Vec<_>>(),
        vec![
            AssignNumberStatus::WillChange,
            AssignNumberStatus::Skipped,
            AssignNumberStatus::WillChange
        ]
    );
    assert_eq!(preview.rows[0].new_number, "1", "跳过的行不占号");
    assert_eq!(preview.rows[2].new_number, "2");
    assert!(preview.conflicts.is_empty());
}

#[test]
fn preview_reports_conflicts_with_same_series_outside_batch() {
    let (_dir, store, _ids) = seeded(&[
        ("taken.cbz", "Starfall", "2"),
        ("new.cbz", "Starfall", ""),
        ("other.cbz", "Moonfall", "2"),
    ]);
    // 只给 new.cbz 分配：起始 2 → 与库里的 Starfall #2 冲突；Moonfall 的同号不算冲突。
    let preview = store
        .assign_numbers_preview(&[comic_id(&store, "new.cbz")], options(2, 1, false))
        .expect("预览");
    assert_eq!(preview.rows[0].status, AssignNumberStatus::Conflict);
    assert!(preview.rows[0].detail.contains("taken.cbz"));
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].number, "2");
    assert_eq!(preview.conflicts[0].occupied_by, vec!["taken.cbz"]);

    // 整批一起分配时不报冲突：被改写的行会腾出旧期号。
    let preview = store
        .assign_numbers_preview(
            &[comic_id(&store, "taken.cbz"), comic_id(&store, "new.cbz")],
            options(1, 1, false),
        )
        .expect("预览");
    assert!(preview.conflicts.is_empty());
}

#[test]
fn apply_writes_numbers_and_undo_restores_original_values() {
    let (_dir, store, ids) = seeded(&[
        ("a.cbz", "Starfall", "5"),
        ("b.cbz", "Starfall", ""),
        ("c.cbz", "Starfall", "Annual 1"),
    ]);
    let preview = store
        .assign_numbers_preview(&ids, options(1, 1, false))
        .expect("预览");
    let summary = store
        .assign_numbers_apply(&preview.rows, options(1, 1, false), 1_700_000_000)
        .expect("应用");
    assert_eq!(summary.assigned, 3);
    assert_eq!(summary.skipped, 0);
    assert_eq!(summary.failed, 0);
    let run_id = summary.run_id.expect("批次 id");

    let after = numbers(&store);
    assert_eq!(
        after
            .iter()
            .map(|(_series, number)| number.as_str())
            .collect::<Vec<_>>(),
        vec!["1", "2", "3"]
    );
    // 分配期号同样是「用户编辑」，扫描不再覆盖。
    let edited: i64 = store
        .connection()
        .expect("连接")
        .query_row("SELECT edited FROM comic_info LIMIT 1", [], |row| {
            row.get(0)
        })
        .expect("查询");
    assert_eq!(edited, 1);

    let last = store
        .last_assign_numbers_run()
        .expect("最近批次")
        .expect("存在");
    assert_eq!(last.run_id, run_id);
    assert_eq!(last.assigned, 3);

    let undo = store
        .assign_numbers_undo(run_id, 1_700_000_100)
        .expect("撤销");
    assert_eq!(undo.restored, 3);
    assert_eq!(undo.failed, 0);
    let numbers: Vec<String> = store
        .list_comics(100)
        .expect("列表")
        .into_iter()
        .map(|row| row.number)
        .collect();
    assert!(
        numbers.contains(&"".to_string()) && numbers.contains(&"Annual 1".to_string()),
        "撤销后恢复原值: {numbers:?}"
    );
    assert!(store.last_assign_numbers_run().expect("查询").is_none());
    assert!(
        store.assign_numbers_undo(run_id, 1_700_000_200).is_err(),
        "不能撤销两次"
    );
}

#[test]
fn apply_without_changes_creates_no_run() {
    let (_dir, store, ids) = seeded(&[("a.cbz", "Starfall", "1")]);
    let preview = store
        .assign_numbers_preview(&ids, options(1, 1, false))
        .expect("预览");
    assert_eq!(preview.rows[0].status, AssignNumberStatus::Unchanged);
    let summary = store
        .assign_numbers_apply(&preview.rows, options(1, 1, false), 1_700_000_000)
        .expect("应用");
    assert_eq!(summary.run_id, None);
    assert_eq!(summary.assigned, 0);
    assert_eq!(summary.skipped, 1);
    assert!(store.last_assign_numbers_run().expect("查询").is_none());
}

#[test]
fn conflicts_are_skipped_and_step_is_honoured() {
    let (_dir, store, _ids) = seeded(&[
        ("taken.cbz", "Starfall", "3"),
        ("a.cbz", "Starfall", ""),
        ("b.cbz", "Starfall", ""),
        ("c.cbz", "Starfall", ""),
    ]);
    let preview = store
        .assign_numbers_preview(
            &[
                comic_id(&store, "a.cbz"),
                comic_id(&store, "b.cbz"),
                comic_id(&store, "c.cbz"),
            ],
            AssignNumbersOptions {
                start: 1,
                step: 2,
                only_empty: false,
            },
        )
        .expect("预览");
    assert_eq!(preview.rows[0].new_number, "1");
    assert_eq!(preview.rows[1].new_number, "3");
    assert_eq!(preview.rows[1].status, AssignNumberStatus::Conflict);
    assert_eq!(preview.rows[2].new_number, "5");
    let summary = store
        .assign_numbers_apply(
            &preview.rows,
            AssignNumbersOptions {
                start: 1,
                step: 2,
                only_empty: false,
            },
            1_700_000_000,
        )
        .expect("应用");
    assert_eq!(summary.assigned, 2);
    assert_eq!(summary.skipped, 1, "冲突行计入跳过");
    let target_ids: Vec<i64> = ["a.cbz", "b.cbz", "c.cbz"]
        .iter()
        .map(|file_name| comic_id(&store, file_name))
        .collect();
    let assigned: Vec<String> = {
        let connection = store.connection().expect("连接");
        target_ids
            .iter()
            .map(|comic_id| {
                connection
                    .query_row(
                        "SELECT info.number FROM comic c JOIN comic_info info ON info.id = c.comic_info_id WHERE c.id = ?1",
                        [comic_id],
                        |row| row.get::<_, String>(0),
                    )
                    .expect("查询")
            })
            .collect()
    };
    assert_eq!(
        assigned,
        vec!["1", "", "5"],
        "冲突行保持原值（b.cbz 原为空期号）"
    );
    assert_eq!(
        store
            .list_comics(100)
            .expect("列表")
            .into_iter()
            .find(|row| row.file_name == "taken.cbz")
            .expect("存在")
            .number,
        "3",
        "被占用的那本不受影响"
    );
}

#[test]
fn assigned_order_matches_natural_sort_in_grid() {
    // LIB-28 验收：20 部漫画按当前顺序分配 1..20 后，网格的自然序与拖拽顺序一致。
    let books: Vec<(String, String, String)> = (0..20)
        .map(|index| {
            (
                format!("book{index:02}.cbz"),
                "Starfall".to_string(),
                format!("{}", 100 - index),
            )
        })
        .collect();
    let borrowed: Vec<(&str, &str, &str)> = books
        .iter()
        .map(|(file_name, series, number)| (file_name.as_str(), series.as_str(), number.as_str()))
        .collect();
    let (_dir, store, ids) = seeded(&borrowed);
    // list_comics 默认按文件名排序（book00..book19），与传入顺序一致。
    let preview = store
        .assign_numbers_preview(&ids, options(1, 1, false))
        .expect("预览");
    store
        .assign_numbers_apply(&preview.rows, options(1, 1, false), 1_700_000_000)
        .expect("应用");

    let sorted: Vec<String> = store
        .search(&SearchQuery {
            sort: SortKey::Series,
            limit: 0,
            ..SearchQuery::default()
        })
        .expect("查询")
        .into_iter()
        .map(|row| row.file_name)
        .collect();
    let expected: Vec<String> = (0..20).map(|index| format!("book{index:02}.cbz")).collect();
    assert_eq!(sorted, expected, "自然序应与分配顺序一致");
}
