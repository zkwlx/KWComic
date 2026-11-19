//! 搜索换结果后网格必须回到顶部（用户 2026-11-19）：
//! 旧结果滚到半行时开始搜索，新结果只有一行也不能被旧的 content-y 裁掉。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, SharedString};

fn wait_until_ui(
    ui: &AppWindow,
    timeout: Duration,
    condition: impl Fn(&AppWindow) -> bool + 'static,
) -> bool {
    let ui = ui.clone_strong();
    let ok = Rc::new(Cell::new(false));
    let timer = slint::Timer::default();
    let deadline = Instant::now() + timeout;
    {
        let ok = Rc::clone(&ok);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(20),
            move || {
                let value = condition(&ui);
                if value || Instant::now() >= deadline {
                    ok.set(value);
                    let _ = slint::quit_event_loop();
                }
            },
        );
    }
    while !ok.get() && Instant::now() < deadline {
        slint::run_event_loop().expect("事件循环");
    }
    timer.stop();
    ok.get()
}

fn write_cbz(path: &Path, red: u8) {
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

#[test]
fn search_resets_grid_scroll_even_when_result_is_one_row() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    for index in 0..30u8 {
        write_cbz(
            &library_root.join(if index == 29 {
                "唯一目标.cbz".to_string()
            } else {
                format!("其他漫画 {index:02}.cbz")
            }),
            index,
        );
    }
    {
        let store = LibraryStore::create(&library_root, "搜索滚动测试库").expect("建库");
        assert_eq!(
            scan_library(&store, ScanOptions::default())
                .expect("扫描")
                .added,
            30
        );
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root);
    ui.window().set_size(slint::PhysicalSize::new(1280, 760));
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(wait_until_ui(&ui, Duration::from_secs(15), |ui| {
        ui.get_total_count() == 30
    }));

    ui.set_grid_scroll_y(180.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(2), |ui| {
            ui.get_grid_scroll_y() > 20.0
        }),
        "测试前应能把网格滚离顶部，实际 {}",
        ui.get_grid_scroll_y()
    );

    ui.invoke_search_changed(SharedString::from("唯一目标"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_total_count() == 1 && ui.get_grid_scroll_y() == 0.0
        }),
        "搜索结果只剩一行时必须回到顶部，实际 total={} scroll={}",
        ui.get_total_count(),
        ui.get_grid_scroll_y()
    );
}
