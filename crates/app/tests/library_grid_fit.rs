//! 网格重排回归（用户 2026-10-16 反馈）：拖动侧栏宽度 / 窗口变窄后，网格必须按**实际**
//! 可用宽度重排列数，行宽永远不超过视口——不允许出现「横向滚动才能看到右边一列」。
//!
//! 此前 `layout_changed` 用固定的默认侧栏宽（236）算列数，拖侧栏也不会触发重排：
//! 侧栏拖宽后行宽溢出视口，右侧的卡片被盖住（只能横向滚动）。
//!
//! 为什么单独一个测试文件：Slint 测试后端每个进程只能初始化一次（装全局 platform），
//! 文件级隔离 = 进程级隔离。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, PhysicalSize, SharedString};

/// 与 `library::app` 保持一致的布局常量（测试只做独立口径的换算）。
const SIDEBAR_MIN_WIDTH: f32 = 180.0;
const SIDEBAR_MAX_WIDTH: f32 = 420.0;
const INSPECTOR_WIDTH: f32 = 320.0;
const GRID_GAP: f32 = 14.0;
const GRID_PADDING: f32 = 32.0;
const SCROLLBAR_RESERVE: f32 = 14.0;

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

/// 写一个只有一页的 CBZ。
fn write_cbz(path: &Path, red: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(8, 12, image::Rgba([red, 90, 40, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

/// 按应用同一口径算当前网格可用宽度（逻辑像素）。
fn available_width(ui: &AppWindow) -> f32 {
    let window = ui.window();
    let scale = f64::from(window.scale_factor()).max(1.0) as f32;
    let width = window.size().width as f32 / scale;
    let sidebar = if ui.get_show_sidebar() {
        ui.get_sidebar_width()
            .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
    } else {
        0.0
    };
    let inspector = if ui.get_show_inspector() {
        INSPECTOR_WIDTH
    } else {
        0.0
    };
    width - sidebar - inspector - SCROLLBAR_RESERVE
}

/// 一行封面实际占的宽度（列数 × 卡片宽 + 列间距 + 两侧留白）。
fn row_width(ui: &AppWindow) -> f32 {
    let columns = ui.get_columns().max(1) as f32;
    columns * ui.get_card_width() + GRID_GAP * (columns - 1.0) + GRID_PADDING
}

fn assert_row_fits(ui: &AppWindow, step: &str) {
    let available = available_width(ui);
    let row = row_width(ui);
    assert!(
        row <= available + 0.5,
        "{step}：行宽 {row:.1} 超出可用宽度 {available:.1}（列数 {}、卡片宽 {:.1}，会横向滚动）",
        ui.get_columns(),
        ui.get_card_width()
    );
}

#[test]
fn grid_columns_follow_the_dragged_sidebar() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    for index in 0..20u32 {
        write_cbz(
            &library_root.join(format!("样书 {index:02}.cbz")),
            index as u8,
        );
    }
    {
        let store = LibraryStore::create(&library_root, "排版测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 20, "首扫应入库 20 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root.clone());
    ui.window().set_size(PhysicalSize::new(1280, 860));
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), |ui| ui.get_total_count()
            == 20),
        "打开库后网格应有 20 部漫画，实际 {}",
        ui.get_total_count()
    );
    assert_row_fits(&ui, "初始窗口");
    let columns_before = ui.get_columns();

    // ① 把侧栏拖宽到上限：列数必须减少，行宽仍不超过可用宽度
    ui.set_sidebar_width(420.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| ui.get_columns()
            < columns_before),
        "拖宽侧栏后网格应换更少的列（当前列数 {}，之前 {columns_before}）",
        ui.get_columns()
    );
    assert_row_fits(&ui, "侧栏 420px");

    // ② 窗口缩到最小（960）：侧栏 420 + 信息面板都在，网格只剩很窄的一条——
    //    列数应降到 1，而不是撑出视口
    ui.window().set_size(PhysicalSize::new(960, 700));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_columns() == 1),
        "960px 窗口 + 420px 侧栏 + 信息面板时网格应只剩 1 列，实际 {}",
        ui.get_columns()
    );
    assert_row_fits(&ui, "960px 窗口");

    // ③ 侧栏拖回下限：列数应恢复（同一窗口下更宽 → 更多列），行宽仍然不溢出
    let columns_narrow_sidebar = ui.get_columns();
    ui.set_sidebar_width(SIDEBAR_MIN_WIDTH);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| ui.get_columns()
            > columns_narrow_sidebar),
        "侧栏拖回 180px 后应恢复更多列（当前 {}）",
        ui.get_columns()
    );
    assert_row_fits(&ui, "侧栏 180px");
    ui.window().set_size(PhysicalSize::new(1280, 860));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| ui.get_columns()
            >= columns_before),
        "窗口恢复 1280 后列数应恢复（当前 {}，最初 {columns_before}）",
        ui.get_columns()
    );
    assert_row_fits(&ui, "窗口恢复");
}
