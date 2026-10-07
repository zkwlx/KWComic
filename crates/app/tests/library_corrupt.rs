//! 「库受损」启动向导（LIB-30）集成测试：破坏 DB → 打开失败弹向导 → 从备份恢复 → 状态与记录一致。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{BackupKind, LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, Model};

fn wait_until_ui(
    ui: &AppWindow,
    timeout: Duration,
    condition: impl Fn(&AppWindow) -> bool + 'static,
) -> bool {
    let ui = ui.clone_strong();
    let satisfied = Rc::new(Cell::new(false));
    let timer = slint::Timer::default();
    let deadline = Instant::now() + timeout;
    {
        let satisfied = Rc::clone(&satisfied);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(20),
            move || {
                let ok = condition(&ui);
                if ok || Instant::now() >= deadline {
                    satisfied.set(ok);
                    let _ = slint::quit_event_loop();
                }
            },
        );
    }
    while !satisfied.get() && Instant::now() < deadline {
        slint::run_event_loop().expect("事件循环");
    }
    timer.stop();
    satisfied.get()
}

/// 造一本 1 页的 CBZ（40×60 PNG）。
fn write_cbz(path: &Path) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file("001.png", zip::write::SimpleFileOptions::default())
        .expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(40, 60, image::Rgba([40, 80, 120, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

#[test]
fn corrupt_library_offers_repair_and_restores_from_backup() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    write_cbz(&library_root.join("样书 001.cbz"));
    write_cbz(&library_root.join("样书 002.cbz"));

    // 先在「没有应用连接」的状态下把库建好（真实场景就是「上次关掉时库已经坏了」）：
    // 建库 → 扫描 → 留下用户状态 → 备份 → 破坏 DB 文件头
    let comic_id = {
        let store = LibraryStore::create(&library_root, "lib").expect("建库");
        scan_library(&store, ScanOptions::default()).expect("扫描");
        let comics = store.list_comics(10).expect("列表");
        assert_eq!(comics.len(), 2, "夹具应有 2 部");
        let id = comics.first().expect("至少一部").id;
        store.set_rating(id, 4.5).expect("评分");
        store.set_comic_favorite(id, true).expect("收藏");
        store.set_read(id, true).expect("已读");
        let entry = store
            .backup_now(BackupKind::Manual, 1_700_000_000)
            .expect("备份");
        assert!(entry.exists, "备份文件应落盘");
        id
    };
    let db_path = library_root.join(".kwcomic").join("library.db");
    std::fs::write(&db_path, b"garbage header").expect("破坏 DB");

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建书库窗口");
    let app = App::new(&ui, settings, data_root.clone());

    // 打开失败 → 自动弹「库受损」向导
    app.open_from_finder(library_root.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_show_corrupt()),
        "损坏的库应弹出修复向导"
    );
    assert!(
        ui.get_corrupt_diagnosis().contains("library.db"),
        "向导应带体检结果（当前 {}）",
        ui.get_corrupt_diagnosis()
    );
    let backups = ui.get_corrupt_backups();
    assert!(backups.row_count() >= 1, "向导应列出备份");
    let backup_id = backups.row_data(0).expect("备份行").id;

    // 从备份恢复：恢复成功后自动重开，DB 里的用户状态与文件记录都应回来
    ui.invoke_corrupt_restore(backup_id);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            !ui.get_show_corrupt() && ui.get_comics().row_count() == 2
        }),
        "恢复后应自动重开并回到 2 部（当前 {} 部，向导 {}）",
        ui.get_comics().row_count(),
        ui.get_show_corrupt()
    );
    let store = LibraryStore::open(&library_root).expect("重新打开库");
    let row = store.comic_row(comic_id).expect("读行").expect("行存在");
    assert!(row.read, "已读状态应从备份恢复");
    assert!(row.favorite, "收藏状态应从备份恢复");
    assert!((row.rating - 4.5).abs() < 0.01, "评分应从备份恢复");
    assert_eq!(
        store.list_comics(10).expect("列表").len(),
        2,
        "文件记录一致"
    );
    // 恢复前的损坏库另存到 recovery/（可回退）
    let recovery = library_root.join(".kwcomic").join("recovery");
    let quarantined = std::fs::read_dir(&recovery)
        .map(|entries| entries.count())
        .unwrap_or(0);
    assert!(quarantined >= 1, "恢复前应把当前库另存到 recovery/");
}
