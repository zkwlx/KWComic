//! 从未打开提示（docs/05 LIB-08 / LIB-09）：卡片状态与目录子树的绿点数据链。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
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

fn write_cbz(path: &Path, red: u8) {
    std::fs::create_dir_all(path.parent().expect("父目录")).expect("建目录");
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file("001.png", zip::write::SimpleFileOptions::default())
        .expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(8, 12, image::Rgba([red, 90, 40, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

fn folder_unread(ui: &AppWindow, label: &str) -> Option<i32> {
    let rows = ui.get_sidebar_rows();
    (0..rows.row_count())
        .filter_map(|index| rows.row_data(index))
        .find(|row| row.kind == 2 && row.label == label)
        .map(|row| row.unread_count)
}

fn all_cards_never_opened(ui: &AppWindow) -> bool {
    let cards = ui.get_comics();
    (0..cards.row_count())
        .filter_map(|index| cards.row_data(index))
        .all(|card| !card.has_been_opened)
}

#[test]
fn unopened_badges_follow_cards_and_ancestor_folders() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    write_cbz(&library_root.join("系列/卷一/a.cbz"), 20);
    write_cbz(&library_root.join("系列/卷一/b.cbz"), 60);
    write_cbz(&library_root.join("系列/卷二/c.cbz"), 100);
    {
        let store = LibraryStore::create(&library_root, "提示测试库").expect("建库");
        scan_library(&store, ScanOptions::default()).expect("扫描");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建书库窗口");
    let app = App::new(&ui, settings, data_root);
    ui.window().set_size(slint::PhysicalSize::new(1280, 760));
    app.open_from_finder(library_root.clone());
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_total_count() == 3
            && folder_unread(ui, "系列") == Some(3)
            && folder_unread(ui, "卷一") == Some(2)
            && folder_unread(ui, "卷二") == Some(1)
    }));
    assert!(
        all_cards_never_opened(&ui),
        "新入库的 3 本都应有从未打开标记"
    );

    {
        let store = LibraryStore::open(&library_root).expect("打开库");
        let first = store
            .list_comics(0)
            .expect("列表")
            .into_iter()
            .find(|comic| comic.file_name == "a.cbz")
            .expect("a.cbz");
        store.set_progress(first.id, 1, false).expect("打开第一本");
    }
    ui.invoke_scan_library();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            let cards = ui.get_comics();
            let opened = (0..cards.row_count())
                .filter_map(|index| cards.row_data(index))
                .any(|card| card.title == "a" && card.has_been_opened);
            opened
                && folder_unread(ui, "系列") == Some(2)
                && folder_unread(ui, "卷一") == Some(1)
                && folder_unread(ui, "卷二") == Some(1)
        }),
        "打开一本后，卡片和所有祖先目录的未打开数都应减少"
    );
}
