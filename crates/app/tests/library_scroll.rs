//! 书库网格滚动位置回归（用户 2026-10-01 反馈）：
//! 目录里的漫画超过一屏、滚到中间后切到另一个目录，网格必须回到顶部。
//!
//! 此前 `grid-scroll-y`（ListView 的 `content-y`）在换范围时不重置，短列表会停在
//! 之前的偏移上——看起来像「只加载出几部 / 一片空白」，「更新库」也不会恢复。
//!
//! 为什么单独一个测试文件：Slint 测试后端每个进程只能初始化一次（装全局 platform），
//! 文件级隔离 = 进程级隔离，不和 `library_flow` 抢事件循环。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, Model, SharedString};

/// 等条件成立（或超时）：真实事件循环里每 20ms 检查一次。
fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool + 'static) -> bool {
    let satisfied = Rc::new(Cell::new(false));
    let timer = slint::Timer::default();
    let deadline = Instant::now() + timeout;
    {
        let satisfied = Rc::clone(&satisfied);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(20),
            move || {
                let ok = condition();
                if ok || Instant::now() >= deadline {
                    satisfied.set(ok);
                    if let Err(error) = slint::quit_event_loop() {
                        eprintln!("退出事件循环失败: {error}");
                    }
                }
            },
        );
    }
    if let Err(error) = slint::run_event_loop() {
        panic!("事件循环失败: {error}");
    }
    timer.stop();
    satisfied.get()
}

fn wait_until_ui(
    ui: &AppWindow,
    timeout: Duration,
    condition: impl Fn(&AppWindow) -> bool + 'static,
) -> bool {
    let ui = ui.clone_strong();
    wait_until(timeout, move || condition(&ui))
}

/// 写一个只有一页的 CBZ（写完立即可读，供扫描入库）。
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

/// 侧栏里某个目录行的 id（kind = 2 是目录）。
fn folder_id(ui: &AppWindow, label: &str) -> i64 {
    let items = ui.get_sidebar_rows();
    (0..items.row_count())
        .filter_map(|index| items.row_data(index))
        .find(|item| item.kind == 2 && item.label == label)
        .map(|item| item.id as i64)
        .unwrap_or_else(|| panic!("侧栏应出现目录「{label}」"))
}

#[test]
fn switching_scope_resets_grid_scroll() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    let long_folder = library_root.join("多漫画");
    let short_folder = library_root.join("少漫画");
    std::fs::create_dir_all(&long_folder).expect("建目录");
    std::fs::create_dir_all(&short_folder).expect("建目录");
    // 40 本 = 至少 4 屏（1280×860 的窗口一屏 ~2 行）；3 本 = 不到一屏
    for index in 0..40u32 {
        write_cbz(
            &long_folder.join(format!("长 {index:02}.cbz")),
            (index % 200) as u8 + 10,
        );
    }
    for index in 0..3u32 {
        write_cbz(
            &short_folder.join(format!("短 {index:02}.cbz")),
            200 + index as u8,
        );
    }
    {
        let store = LibraryStore::create(&library_root, "滚动测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 43, "首扫应入库 43 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root.clone());
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), |ui| ui.get_total_count()
            == 43),
        "打开库后网格应有 43 部漫画，实际 {}",
        ui.get_total_count()
    );

    // ① 进入 40 本的目录，模拟「滚到中间」
    let long_id = folder_id(&ui, "多漫画");
    ui.invoke_select_item(SharedString::from(format!("folder:{long_id}")));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count()
            == 40),
        "「多漫画」应有 40 部，实际 {}",
        ui.get_total_count()
    );
    ui.set_grid_scroll_y(1500.0);
    assert_eq!(
        ui.get_grid_scroll_y(),
        1500.0,
        "先造出「滚到中间」的状态（ListView 的 content-y 就是这个属性）"
    );

    // ② 切到 3 本的目录：必须回到顶部（此前会停在 1500px → 只能看到最后一点内容）
    let short_id = folder_id(&ui, "少漫画");
    ui.invoke_select_item(SharedString::from(format!("folder:{short_id}")));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 3),
        "「少漫画」应有 3 部，实际 {}",
        ui.get_total_count()
    );
    assert_eq!(
        ui.get_grid_scroll_y(),
        0.0,
        "切目录后网格必须回到顶部（用户 2026-10-01 反馈：以前保留上一次的滚动位置）"
    );

    // ③ 切回大目录也一样从顶部开始
    ui.invoke_select_item(SharedString::from(format!("folder:{long_id}")));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count()
            == 40),
        "切回「多漫画」应有 40 部"
    );
    assert_eq!(ui.get_grid_scroll_y(), 0.0, "切回大目录同样从顶部开始");

    // ④ 默认列表之间切换同样回顶部（不是目录专属规则）
    ui.set_grid_scroll_y(900.0);
    ui.invoke_select_item(SharedString::from("view:favorites"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_view_title()
            == "收藏"),
        "切到「收藏」视图"
    );
    assert_eq!(ui.get_grid_scroll_y(), 0.0, "默认列表切换也回到顶部");

    // ⑤ 导航历史（LIB-38）不受影响：后退仍然恢复到进入前的位置
    ui.set_grid_scroll_y(700.0);
    ui.invoke_select_item(SharedString::from("view:unread"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_view_title()
            == "未读"),
        "切到「未读」"
    );
    ui.invoke_go_back();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_view_title()
            == "收藏"),
        "后退应回到「收藏」"
    );
    assert_eq!(
        ui.get_grid_scroll_y(),
        700.0,
        "后退应恢复压栈时记录的滚动位置（LIB-38 不回退）"
    );
}
