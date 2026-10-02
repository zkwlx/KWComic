//! 重复检测 / 合并单测（`crates/library/src/duplicates.rs` 的子模块）。

use std::io::Write;

use super::*;

/// 写一个 zip；`tag` 相同 → 内容完全相同（哈希相同），不同 → 独立记录。
fn write_book(dir: &Path, file_name: &str, tag: u8) {
    let file = std::fs::File::create(dir.join(file_name)).expect("创建");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("001.png", options).expect("条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(6, 9, image::Rgba([tag, 20, 30, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码");
    writer.write_all(&png).expect("图片");
    writer.finish().expect("收尾");
}

fn seeded() -> (tempfile::TempDir, LibraryStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    write_book(dir.path(), "a.cbz", 1);
    write_book(dir.path(), "b.cbz", 1);
    write_book(dir.path(), "c.cbz", 1);
    write_book(dir.path(), "other.cbz", 2);
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
    (dir, store)
}

fn comic_id(store: &LibraryStore, file_name: &str) -> i64 {
    store
        .list_comics(100)
        .expect("列表")
        .into_iter()
        .find(|row| row.file_name == file_name)
        .expect("存在")
        .id
}

#[test]
fn groups_identical_files_and_suggests_keeper() {
    let (_dir, store) = seeded();
    let report = store.duplicate_groups(2, false).expect("检测");
    assert_eq!(report.groups.len(), 1, "只有 3 份同内容的一组");
    let group = &report.groups[0];
    assert_eq!(group.copies.len(), 3);
    assert!(
        group
            .copies
            .iter()
            .filter(|copy| copy.suggested_keeper)
            .count()
            == 1
    );
    let keeper = group
        .copies
        .iter()
        .find(|copy| copy.suggested_keeper)
        .expect("保留项");
    assert_eq!(keeper.file_name, "a.cbz", "都没打开过时保留路径最短的");
    assert_eq!(
        report.total_wasted_bytes,
        group
            .copies
            .iter()
            .filter(|copy| !copy.suggested_keeper)
            .map(|copy| copy.size_bytes)
            .sum::<i64>()
    );
    assert!(group.differences.is_empty(), "同内容副本默认没有差异摘要");
    // 副本共享同一条 comic_info（阅读进度/最近打开也共享），保留项因此回落到路径规则
    assert_eq!(keeper.path, "a.cbz");
}

#[test]
fn reports_differences_between_stale_copies() {
    let (_dir, store) = seeded();
    let c_id = comic_id(&store, "c.cbz");
    store
        .connection()
        .expect("连接")
        .execute(
            "UPDATE comic SET size_bytes = size_bytes + 4096, mtime = mtime + 86400 * 3
             WHERE id = ?1",
            [c_id],
        )
        .expect("制造差异");
    let report = store.duplicate_groups(2, false).expect("检测");
    let differences = &report.groups[0].differences;
    assert!(
        differences.iter().any(|text| text.contains("体积不同")),
        "{differences:?}"
    );
    assert!(
        differences.iter().any(|text| text.contains("修改时间")),
        "{differences:?}"
    );
}

#[test]
fn ignore_list_hides_group_until_explicitly_included() {
    let (_dir, store) = seeded();
    let hash = store.duplicate_groups(2, false).expect("检测").groups[0]
        .hash
        .clone();
    store.set_duplicate_ignored(&hash, true).expect("忽略");
    let report = store.duplicate_groups(2, false).expect("检测");
    assert!(report.groups.is_empty());
    assert_eq!(report.ignored_group_count, 1);
    let report = store.duplicate_groups(2, true).expect("含忽略");
    assert!(report.groups[0].ignored);
    store.set_duplicate_ignored(&hash, false).expect("取消");
    assert_eq!(
        store.duplicate_groups(2, false).expect("检测").groups.len(),
        1
    );
}

#[test]
fn exports_csv_report() {
    let (dir, store) = seeded();
    let target = dir.path().join("reports");
    let path = store.export_duplicates_csv(&target, false).expect("导出");
    assert_eq!(
        path.file_name().and_then(|name| name.to_str()),
        Some("duplicates.csv")
    );
    let csv = std::fs::read_to_string(&path).expect("读取");
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 4, "表头 + 3 份副本");
    assert!(lines[0].starts_with("hash,series,number,file_name"));
    assert!(csv.contains("a.cbz") && csv.contains("b.cbz") && csv.contains("c.cbz"));
}

#[test]
fn delete_requires_same_hash_and_keeps_one_copy() {
    let (dir, store) = seeded();
    let a_id = comic_id(&store, "a.cbz");
    let b_id = comic_id(&store, "b.cbz");
    let c_id = comic_id(&store, "c.cbz");
    let other_id = comic_id(&store, "other.cbz");

    // 保留项不能在删除列表里（否则会删光）
    assert!(store.delete_duplicate_copies(a_id, &[a_id, b_id]).is_err());
    // 不同哈希不能一起删
    assert!(store.delete_duplicate_copies(a_id, &[other_id]).is_err());
    assert!(dir.path().join("other.cbz").exists(), "校验失败时不动磁盘");

    let summary = store
        .delete_duplicate_copies(a_id, &[b_id, c_id])
        .expect("删除副本");
    assert_eq!(summary.deleted, 2);
    assert!(summary.failures.is_empty());
    assert!(!dir.path().join("b.cbz").exists());
    assert!(!dir.path().join("c.cbz").exists());
    assert!(dir.path().join("a.cbz").exists(), "保留项必须还在");
    let remaining = store.duplicate_groups(2, false).expect("检测");
    assert!(remaining.groups.is_empty(), "只剩一份就不算重复组");
}

#[test]
fn removing_last_copy_cleans_up_orphan_record() {
    let (_dir, store) = seeded();
    let other_id = comic_id(&store, "other.cbz");
    let info_id: i64 = store
        .connection()
        .expect("连接")
        .query_row(
            "SELECT comic_info_id FROM comic WHERE id = ?1",
            [other_id],
            |row| row.get(0),
        )
        .expect("查询");
    store.remove_comic(other_id).expect("移除");
    let left: i64 = store
        .connection()
        .expect("连接")
        .query_row(
            "SELECT COUNT(*) FROM comic_info WHERE id = ?1",
            [info_id],
            |row| row.get(0),
        )
        .expect("查询");
    assert_eq!(left, 0, "无人引用的元数据记录应被清理");
}

#[test]
fn merges_same_hash_records_and_keeps_user_state() {
    let (_dir, store) = seeded();
    let a_id = comic_id(&store, "a.cbz");
    let other_id = comic_id(&store, "other.cbz");
    let (_, survivor_info_id, survivor_hash) = store.comic_location(a_id).expect("位置");
    let (_, merged_info_id, merged_hash) = store.comic_location(other_id).expect("位置");
    assert_ne!(survivor_info_id, merged_info_id);

    // 被合并记录带进度与评分；存活记录只有 0 值 → 合并后取并集
    // （样本是单页文件，set_progress 会被页数钳制，这里直接写库模拟已读到第 5 页）
    store
        .connection()
        .expect("连接")
        .execute(
            "UPDATE comic_info SET current_page = 5 WHERE id = ?1",
            [merged_info_id],
        )
        .expect("进度");
    store.set_rating(other_id, 4.0).expect("评分");
    store.set_progress(a_id, 2, false).expect("存活记录进度");

    let merged = store
        .merge_comic_info_into_hash(merged_info_id, &survivor_hash, 1_700_000_000)
        .expect("合并");
    assert_eq!(merged, Some(survivor_info_id));
    let (_, info_id, hash) = store.comic_location(other_id).expect("位置");
    assert_eq!(info_id, survivor_info_id, "副本重指向存活记录");
    assert_eq!(hash, survivor_hash);
    let (total, page, rating): (i64, i64, f64) = store
        .connection()
        .expect("连接")
        .query_row(
            "SELECT (SELECT COUNT(*) FROM comic_info WHERE hash = ?1), current_page, rating
             FROM comic_info WHERE id = ?2",
            rusqlite::params![survivor_hash, survivor_info_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("查询");
    assert_eq!(total, 1, "两条记录已并成一条（原 hash 记录已删除）");
    assert_eq!(page, 5, "进度取较大值");
    assert_eq!(rating, 4.0, "评分取较高值");
    assert_ne!(merged_hash, survivor_hash);

    // 合并后的两份文件在重复检测里成为一组
    let report = store.duplicate_groups(2, false).expect("检测");
    let group = report
        .groups
        .iter()
        .find(|group| group.hash == survivor_hash)
        .expect("合并后的组");
    assert_eq!(group.copies.len(), 4, "原先三份同内容 + 刚并入的一份");

    // 哈希未被占用时只登记哈希
    let (_, free_info_id, _) = store.comic_location(other_id).expect("位置");
    let outcome = store
        .merge_comic_info_into_hash(free_info_id, "brand-new-hash", 1_700_000_100)
        .expect("登记");
    assert_eq!(outcome, None);
    let (_, _, hash) = store.comic_location(other_id).expect("位置");
    assert_eq!(hash, "brand-new-hash");
}
