//! 自动裁白边（READ-32）集成测试：设置面板开关 → 页面按内容框交付 → 落库 → 关掉还原。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use comic_reader_core::{ReaderStateStore, SessionManager};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{ReaderWindow, reader::app::App};
use slint::ComponentHandle;

fn wait_until_ui(
    ui: &ReaderWindow,
    timeout: Duration,
    condition: impl Fn(&ReaderWindow) -> bool + 'static,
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

/// 400×600 的页：四周 40px 纯白留白 + 中间渐变内容（内容非均匀，不会被继续裁）。
fn write_bordered_cbz(path: &Path) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file("001.png", zip::write::SimpleFileOptions::default())
        .expect("写条目");
    let mut page = image::RgbaImage::from_pixel(400, 600, image::Rgba([255, 255, 255, 255]));
    for y in 40..560 {
        for x in 40..360 {
            page.put_pixel(
                x,
                y,
                image::Rgba([(x % 251) as u8, (y % 241) as u8, 32, 255]),
            );
        }
    }
    let mut png = Vec::new();
    page.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

#[test]
fn crop_borders_toggle_changes_delivery_and_persists() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    let comic = temp.path().join("留白 001.cbz");
    write_bordered_cbz(&comic);

    let store = ReaderStateStore::open(comic_core::paths::reader_state_db_path(&data_root))
        .expect("状态库");
    let manager = Arc::new(SessionManager::new(Arc::new(store)));
    let settings = Settings::load(AppScope::Reader, &data_root);
    let ui = ReaderWindow::new().expect("创建阅读器窗口");
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
    let app = App::new(
        &ui,
        manager,
        data_root.clone(),
        cache_root.clone(),
        settings,
    );
    app.open_external_path(comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 1 && !ui.get_page_loading()
        }),
        "留白页应打开完成"
    );
    ui.invoke_set_mode(0);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_mode_index() == 0 && !ui.get_page_loading() && ui.get_page_display_width() > 100.0
    }));
    // 关着：整页 400×600 → 显示比例 2:3
    let plain_ratio = ui.get_page_display_height() / ui.get_page_display_width();
    assert!(
        (plain_ratio - 1.5).abs() < 0.02,
        "未裁边时应按 400×600 交付（当前比例 {plain_ratio}）"
    );

    // 打开「自动裁白边」：交付按内容框 320×520 → 显示比例 1.625
    ui.invoke_toggle_crop_borders();
    assert!(ui.get_crop_borders(), "面板开关应切换状态");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            !ui.get_page_loading()
                && ui.get_page_display_width() > 100.0
                && (ui.get_page_display_height() / ui.get_page_display_width() - 1.625).abs() < 0.02
        }),
        "裁边后应按 320×520 交付（当前比例 {}）",
        ui.get_page_display_height() / ui.get_page_display_width()
    );
    let saved = Settings::load(AppScope::Reader, &data_root)
        .value()
        .image_crop_borders;
    assert!(saved, "开着应落盘 imageCropBorders");

    // 关掉：回到整页比例
    ui.invoke_toggle_crop_borders();
    assert!(!ui.get_crop_borders());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            !ui.get_page_loading()
                && ui.get_page_display_width() > 100.0
                && (ui.get_page_display_height() / ui.get_page_display_width() - 1.5).abs() < 0.02
        }),
        "关掉后应回到整页交付（当前比例 {}）",
        ui.get_page_display_height() / ui.get_page_display_width()
    );
    let saved = Settings::load(AppScope::Reader, &data_root)
        .value()
        .image_crop_borders;
    assert!(!saved, "关掉也应落盘");
}
