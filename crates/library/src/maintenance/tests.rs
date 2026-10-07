//! 维护 / 备份 / 诊断（LIB-30） 单测（`crates/library/src/maintenance.rs` 的子模块）。

use std::io::Write;

use super::*;
use std::path::PathBuf;

fn write_book(dir: &Path, file_name: &str, tag: u8) {
    let file = std::fs::File::create(dir.join(file_name)).expect("创建");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("ComicInfo.xml", options).expect("条目");
    writer
        .write_all(
            format!("<ComicInfo><Series>Starfall</Series><Number>{tag}</Number></ComicInfo>")
                .as_bytes(),
        )
        .expect("元数据");
    writer.start_file("001.png", options).expect("条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(6, 9, image::Rgba([tag, 20, 30, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码");
    writer.write_all(&png).expect("图片");
    writer.finish().expect("收尾");
}

fn seeded(books: usize) -> (tempfile::TempDir, LibraryStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    for index in 0..books {
        write_book(dir.path(), &format!("book{index}.cbz"), index as u8 + 1);
    }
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
fn backup_creates_valid_copy_and_history_entry() {
    let (_dir, store) = seeded(2);
    let entry = store
        .backup_now(BackupKind::Manual, 1_700_000_000)
        .expect("备份");
    assert!(Path::new(&entry.file_path).exists());
    assert!(entry.size_bytes > 0);
    assert_eq!(entry.kind, "manual");

    let history = store.backups().expect("历史");
    assert_eq!(history.len(), 1);
    assert!(history[0].exists);
    // 备份本身是一份可打开的库
    let copy = Connection::open(&entry.file_path).expect("打开备份");
    let name: String = copy
        .query_row("SELECT name FROM library_info WHERE id = 1", [], |row| {
            row.get(0)
        })
        .expect("库信息");
    assert_eq!(name, "测试库");
    let comics: i64 = copy
        .query_row("SELECT COUNT(*) FROM comic", [], |row| row.get(0))
        .expect("计数");
    assert_eq!(comics, 2);
}

#[test]
fn auto_backups_are_pruned_to_retention() {
    let (_dir, store) = seeded(1);
    for index in 0..7 {
        store
            .backup_now(BackupKind::Auto, 1_700_000_000 + index)
            .expect("备份");
    }
    let history = store.backups().expect("历史");
    assert_eq!(history.len(), AUTO_RETENTION);
    let files: Vec<_> = std::fs::read_dir(backup_dir(store.root()))
        .expect("读取目录")
        .filter_map(Result::ok)
        .collect();
    assert_eq!(
        files.len(),
        AUTO_RETENTION,
        "超出保留份数的备份文件应被清理"
    );
    let newest = history.first().expect("最新");
    assert_eq!(newest.created_at, 1_700_000_006);
}

#[test]
fn restore_quarantines_current_database_and_brings_data_back() {
    let (_dir, store) = seeded(2);
    let first = comic_id(&store, "book0.cbz");
    store.set_rating(first, 4.5).expect("评分");
    let entry = store
        .backup_now(BackupKind::Manual, 1_700_000_000)
        .expect("备份");

    // 备份后删掉一部并清空评分
    let second = comic_id(&store, "book1.cbz");
    store.delete_comic(second).expect("删除");
    store.set_rating(first, 0.0).expect("清空评分");
    assert_eq!(store.counts().expect("计数").comics, 1);

    let outcome = store.restore_backup(entry.id, 1_700_000_100).expect("恢复");
    assert_eq!(outcome.version_after, 15);
    assert!(outcome.recovery_copy.is_some(), "恢复前应隔离当前库");
    let recovery = PathBuf::from(outcome.recovery_copy.expect("隔离文件"));
    assert!(recovery.exists());
    assert_eq!(store.counts().expect("计数").comics, 2);
    let restored = comic_id(&store, "book0.cbz");
    assert_eq!(
        store
            .list_comics(10)
            .expect("列表")
            .into_iter()
            .find(|row| row.id == restored)
            .expect("记录")
            .rating,
        4.5
    );
}

#[test]
fn restore_rejects_broken_backups() {
    let (dir, store) = seeded(1);
    let broken = dir.path().join(".kwcomic").join("broken.db");
    std::fs::write(&broken, b"not a database").expect("写坏文件");
    {
        let connection = store.connection().expect("连接");
        connection
            .execute(
                "INSERT INTO backup_history (file_path, kind, size_bytes, created_at)
                 VALUES (?1, 'manual', 0, 1)",
                [broken.display().to_string()],
            )
            .expect("插入");
    }
    let id: i64 = store
        .connection()
        .expect("连接")
        .query_row("SELECT MAX(id) FROM backup_history", [], |row| row.get(0))
        .expect("查询");
    let error = store.restore_backup(id, 1_700_000_000).expect_err("应拒绝");
    assert!(
        error.to_string().contains("备份文件")
            && (error.to_string().contains("不可读") || error.to_string().contains("无法打开")),
        "应明确说明备份文件不可用: {error}"
    );

    // 历史记录指向的文件被外部删除
    store.delete_backup(id).expect("删除备份记录");
    assert!(store.backups().expect("历史").is_empty());
}

#[test]
fn repair_cleans_orphan_metadata() {
    let (_dir, store) = seeded(1);
    store
        .connection()
        .expect("连接")
        .execute(
            "INSERT INTO comic_info (hash, title, added) VALUES ('orphan', '孤立', 0)",
            [],
        )
        .expect("插入孤儿");
    let report = store.repair(false, 1_700_000_000).expect("修复");
    assert!(report.ok, "健康库应通过 quick_check：{:?}", report.problems);
    assert!(
        report
            .actions
            .iter()
            .any(|action| action.contains("孤立元数据"))
    );
    let orphans: i64 = store
        .connection()
        .expect("连接")
        .query_row(
            "SELECT COUNT(*) FROM comic_info WHERE hash = 'orphan'",
            [],
            |row| row.get(0),
        )
        .expect("查询");
    assert_eq!(orphans, 0);
}

#[test]
fn diagnose_detects_damaged_database_file() {
    let (dir, store) = seeded(1);
    let root = dir.path().to_path_buf();
    drop(store);
    let db_path = root.join(".kwcomic").join("library.db");
    std::fs::write(&db_path, b"garbage header").expect("破坏文件");

    let diagnosis = diagnose_library(&root).expect("体检");
    assert!(diagnosis.db_exists);
    assert!(!diagnosis.ok);
    assert!(!diagnosis.problems.is_empty());
    let report = repair_library(&root, false, 1_700_000_000).expect("修复尝试");
    assert!(!report.ok);
}

/// 损坏库里 `backup_history` 也读不出来：诊断要回退到扫描备份目录，恢复能按路径走（LIB-30）。
#[test]
fn damaged_library_lists_backup_files_and_restores_by_path() {
    let (dir, store) = seeded(1);
    let root = dir.path().to_path_buf();
    let entry = store
        .backup_now(BackupKind::Manual, 1_700_000_000)
        .expect("备份");
    drop(store);
    std::fs::write(
        root.join(METADATA_DIR).join("library.db"),
        b"garbage header",
    )
    .expect("破坏文件");

    let diagnosis = diagnose_library(&root).expect("体检");
    assert_eq!(
        diagnosis.backups.len(),
        1,
        "表读不出来时应回退到扫描备份目录：{:?}",
        diagnosis.problems
    );
    assert_eq!(
        diagnosis.backups[0].file_path, entry.file_path,
        "扫到的就是刚才那份备份"
    );
    let outcome = restore_library_file(&root, Path::new(&entry.file_path), 1_700_000_001)
        .expect("按路径恢复");
    assert!(outcome.recovery_copy.is_some(), "恢复前应隔离当前库");
    let reopened = LibraryStore::open(&root).expect("恢复后应能重新打开");
    assert_eq!(
        reopened.list_comics(10).expect("列表").len(),
        1,
        "恢复后文件记录应回来"
    );
}

#[test]
fn rebuild_keeps_user_state_metadata_and_relations() {
    let (_dir, store) = seeded(2);
    let target = comic_id(&store, "book0.cbz");
    let label = store.create_label("待重读", None).expect("标签");
    let list = store.create_reading_list("2026 待读").expect("列表");
    store
        .set_comic_label(target, label.id, true)
        .expect("打标签");
    store
        .set_comic_in_list(target, list.id, true)
        .expect("入列表");
    store.set_comic_favorite(target, true).expect("收藏");
    store.set_rating(target, 4.5).expect("评分");
    store
        .update_metadata(
            target,
            &crate::metadata_edit::MetadataPatch {
                title: Some("我改过的标题".to_string()),
                ..crate::metadata_edit::MetadataPatch::default()
            },
            None,
            1_700_000_000,
        )
        .expect("编辑");

    let report = store.rebuild_index(1_700_000_100).expect("重建");
    assert_eq!(report.comics, 2);
    assert_eq!(report.labels_relinked, 1);
    assert_eq!(report.lists_relinked, 1);
    assert_eq!(report.favorites_relinked, 1);
    assert!(Path::new(&report.exported_state).exists());
    assert_eq!(store.counts().expect("计数").comics, 2);

    let rebuilt = comic_id(&store, "book0.cbz");
    let taxonomy = store.taxonomy_of_comic(rebuilt).expect("归属");
    assert_eq!(taxonomy.label_ids, vec![label.id]);
    assert_eq!(taxonomy.list_ids, vec![list.id]);
    assert!(taxonomy.favorite);
    let detail = store.metadata_detail(rebuilt).expect("详情");
    assert_eq!(detail.title, "我改过的标题");
    assert!(detail.edited);
    let row = store
        .list_comics(10)
        .expect("列表")
        .into_iter()
        .find(|row| row.id == rebuilt)
        .expect("记录");
    assert_eq!(row.rating, 4.5);
}

#[test]
fn maintenance_lock_is_exclusive() {
    let (dir, _store) = seeded(0);
    let first = MaintenanceLock::acquire(dir.path(), Duration::ZERO).expect("第一把锁");
    let error = MaintenanceLock::acquire(dir.path(), Duration::ZERO).expect_err("应被占用");
    assert!(error.to_string().contains("请关闭后重试"), "{error}");
    drop(first);
    MaintenanceLock::acquire(dir.path(), Duration::ZERO).expect("释放后可用");
}

#[test]
fn timestamp_key_formats_utc_without_colons() {
    assert_eq!(timestamp_key(0), "1970-01-01T00-00-00");
    assert_eq!(timestamp_key(1_700_000_000), "2023-11-14T22-13-20");
}
