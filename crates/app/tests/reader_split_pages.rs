//! 跨页拆分（`docs/06` READ-32 附）集成测试：
//! 单页模式下横向页翻两半（LTR 先左后右 / RTL 先右后左）、底部条标出半页、关掉恢复一页一屏。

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

/// 造一个每页尺寸不同的 CBZ：`(宽, 高)` 列表。
fn write_cbz_pages(path: &Path, sizes: &[(u32, u32)]) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (index, (width, height)) in sizes.iter().enumerate() {
        writer
            .start_file(format!("{:03}.png", index + 1), options)
            .expect("写条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(
            *width,
            *height,
            image::Rgba([(index * 60) as u8, 90, 60, 255]),
        )
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

#[test]
fn split_wide_pages_walks_halves_in_single_mode() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    let comic = temp.path().join("跨页 001.cbz");
    // 第 2 页是 3200×2400 的横向跨页（宽 > 高 → wide_pages::detect 命中）
    write_cbz_pages(&comic, &[(1600, 2400), (3200, 2400), (1600, 2400)]);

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
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_page_count() == 3),
        "3 页 CBZ 应打开完成"
    );
    // 逐页尺寸探测完成后会提示「检测到 N 张横向页」——等它，拆页判定需要这份数据
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_toast_text().contains("横向页")
        }),
        "应提示检测到横向页（当前 {}）",
        ui.get_toast_text()
    );
    ui.invoke_set_mode(0);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_mode_index() == 0 && !ui.get_page_loading()
    }));
    assert_eq!(ui.get_page_index(), 1);
    assert_eq!(ui.get_page_half(), 0);

    // 开着拆页：单页模式横向页逐半翻（LTR 先左半）
    ui.invoke_toggle_split_wide_pages();
    assert!(ui.get_split_wide_pages());
    ui.invoke_next_page();
    assert_eq!(
        (ui.get_page_index(), ui.get_page_half()),
        (2, 0),
        "先落到整页"
    );
    ui.invoke_next_page();
    assert_eq!((ui.get_page_index(), ui.get_page_half()), (2, 1));
    assert_eq!(
        ui.get_page_half_side().as_str(),
        "左半",
        "LTR 的第一半是左半"
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            // 半页是竖版（1600×2400 ≈ 2:3），整页是横版（4:3）
            ui.get_page_display_width() > 0.0
                && (ui.get_page_display_width() / ui.get_page_display_height() - 2.0 / 3.0).abs()
                    < 0.05
        }),
        "半页交付应是竖版（当前 {}×{}）",
        ui.get_page_display_width(),
        ui.get_page_display_height()
    );
    ui.invoke_next_page();
    assert_eq!((ui.get_page_index(), ui.get_page_half()), (2, 2));
    assert_eq!(ui.get_page_half_side().as_str(), "右半");
    ui.invoke_next_page();
    assert_eq!(
        (ui.get_page_index(), ui.get_page_half()),
        (3, 0),
        "两半翻完才进下一页"
    );
    // 往回翻：先落第二半，再到第一半，最后回上一页
    ui.invoke_prev_page();
    assert_eq!((ui.get_page_index(), ui.get_page_half()), (2, 2));
    ui.invoke_prev_page();
    assert_eq!((ui.get_page_index(), ui.get_page_half()), (2, 1));
    ui.invoke_prev_page();
    assert_eq!((ui.get_page_index(), ui.get_page_half()), (2, 0));
    ui.invoke_prev_page();
    assert_eq!((ui.get_page_index(), ui.get_page_half()), (1, 0));

    // RTL：第一半是右半
    ui.invoke_set_direction(1);
    ui.invoke_goto_page(2);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_page_index() == 2 && ui.get_page_half() == 0
    }));
    ui.invoke_next_page();
    assert_eq!(ui.get_page_half(), 1);
    assert_eq!(
        ui.get_page_half_side().as_str(),
        "右半",
        "RTL 的第一半是右半"
    );
    ui.invoke_set_direction(0);
    ui.invoke_goto_page(2);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_page_half() == 0
    }));

    // 关掉拆页：一页一屏（1 → 2 → 3）
    ui.invoke_toggle_split_wide_pages();
    assert!(!ui.get_split_wide_pages());
    ui.invoke_goto_page(1);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_page_index() == 1 && !ui.get_page_loading()
    }));
    ui.invoke_next_page();
    assert_eq!((ui.get_page_index(), ui.get_page_half()), (2, 0));
    ui.invoke_next_page();
    assert_eq!((ui.get_page_index(), ui.get_page_half()), (3, 0));
}
