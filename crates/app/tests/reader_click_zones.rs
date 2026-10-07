//! 页面区点击区域（`docs/06` READ-12）集成测试：
//! 左右半屏翻页（RTL 互换）/ 中间条切工具栏 / 双击切缩放 / 拖动不算点击 / buttons 模式不翻页。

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

/// 造一个 `pages` 页的 CBZ（每页 40×60）。
fn write_cbz(path: &Path, pages: u32) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("写条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(40, 60, image::Rgba([page as u8 * 40, 80, 120, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

fn press(ui: &ReaderWindow, x: f32, y: f32) {
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerPressed {
            position: slint::LogicalPosition::new(x, y),
            button: slint::platform::PointerEventButton::Left,
        });
}

fn release(ui: &ReaderWindow, x: f32, y: f32) {
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position: slint::LogicalPosition::new(x, y),
            button: slint::platform::PointerEventButton::Left,
        });
}

fn move_to(ui: &ReaderWindow, x: f32, y: f32) {
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(x, y),
        });
}

/// 一次单击（按下即松开，Slint 会按「点击」投递给页面点击区）。
fn click(ui: &ReaderWindow, x: f32, y: f32) {
    press(ui, x, y);
    release(ui, x, y);
}

/// 双击：两对「按下 / 松开」在同一位置连发（Slint 的 click interval 内 → double-clicked）。
fn double_click(ui: &ReaderWindow, x: f32, y: f32) {
    click(ui, x, y);
    click(ui, x, y);
}

/// 跑一段事件循环：越过 Slint 的 500ms 双击窗口，避免上一段手势的 click-count 污染下一段。
fn settle(millis: u64) {
    let done = Rc::new(Cell::new(false));
    let flag = Rc::clone(&done);
    slint::Timer::single_shot(Duration::from_millis(millis), move || {
        flag.set(true);
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop().expect("事件循环");
    assert!(done.get(), "等待 {millis}ms 失败");
}

#[test]
fn click_zones_page_toggle_and_zoom() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    let comic = temp.path().join("点击区 001.cbz");
    write_cbz(&comic, 3);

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
    ui.invoke_set_mode(0);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_mode_index() == 0 && !ui.get_page_loading()
    }));
    assert_eq!(ui.get_page_index(), 1);

    // 右半屏 = 下一页；左半屏 = 上一页（LTR）
    click(&ui, 900.0, 400.0);
    assert_eq!(ui.get_page_index(), 2, "右半屏单击应翻到下一页");
    click(&ui, 300.0, 400.0);
    assert_eq!(ui.get_page_index(), 1, "左半屏单击应回到上一页");

    // 中间 20%（40%–60%）= 切换工具栏
    assert!(ui.get_show_toolbar(), "窗口模式默认显示工具栏");
    click(&ui, 640.0, 400.0);
    assert!(!ui.get_show_toolbar(), "中间条单击应收起工具栏");
    settle(600); // 两次中间点击要按两次独立单击算（否则第二击是双击，会连缩放一起切）
    click(&ui, 640.0, 400.0);
    assert!(ui.get_show_toolbar(), "再点一次应唤回工具栏");

    // 拖动（>5px）不算点击：页面不动
    press(&ui, 900.0, 400.0);
    move_to(&ui, 700.0, 400.0);
    release(&ui, 700.0, 400.0);
    assert_eq!(ui.get_page_index(), 1, "拖动不能触发翻页");

    // 双击 = 切换缩放：两次单击的翻页要撤回，页码不变
    settle(600); // 让拖动的 press 过期，双击从干净的 click-count 开始
    double_click(&ui, 900.0, 400.0);
    assert_eq!(ui.get_page_index(), 1, "双击不应翻页（第一击要撤回来）");
    assert!(
        (ui.get_zoom() - 2.0).abs() < 0.01,
        "双击应从适配整页切到 2×（当前 {}）",
        ui.get_zoom()
    );
    double_click(&ui, 900.0, 400.0);
    assert_eq!(ui.get_page_index(), 1);
    assert!(
        (ui.get_zoom() - 1.0).abs() < 0.01,
        "再双击应回到适配整页（当前 {}）",
        ui.get_zoom()
    );

    // RTL（漫画）：左右互换——左半屏是「阅读方向的下一页」（step_page(+1) 在 RTL 下页码 -1）
    ui.invoke_goto_page(3);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_page_index() == 3 && !ui.get_page_loading()
    }));
    ui.invoke_set_direction(1);
    click(&ui, 300.0, 400.0);
    assert_eq!(ui.get_page_index(), 2, "RTL 下左半屏 = 阅读方向的下一页");
    click(&ui, 900.0, 400.0);
    assert_eq!(ui.get_page_index(), 3, "RTL 下右半屏 = 阅读方向的上一页");

    // buttons 模式：左键不翻页（留给拖拽平移）
    ui.invoke_set_mouse_mode(1);
    click(&ui, 900.0, 400.0);
    assert_eq!(ui.get_page_index(), 3, "buttons 模式单击不翻页");
    assert_eq!(
        Settings::load(AppScope::Reader, &data_root)
            .value()
            .mouse_mode,
        "buttons",
        "鼠标模式应落盘"
    );
}
