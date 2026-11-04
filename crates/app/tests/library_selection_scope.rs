//! 选择作用域回归（用户 2026-11-01 严重 bug）：搜索框里按 ⌘A 不能全选漫画；
//! 改变搜索条件 / 视图范围必须清空旧选择；删除只能命中当前视图里的选中项。
//!
//! 背景：用户在搜索 A 时全选了漫画，改搜 B 后删除 1 部，结果把 A 的整批也删了。
//! 根因是选择集合跨搜索保留 + 搜索框 ⌘A 被「全选漫画」菜单抢走 + 删除只信选择集合。
//!
//! 为什么单独一个测试文件：Slint 测试后端每个进程只能初始化一次。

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

#[test]
fn selection_is_scoped_to_search_and_view() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    for (index, name) in ["Alpha 1", "Alpha 2", "Beta 1", "Beta 2"]
        .iter()
        .enumerate()
    {
        write_cbz(&library_root.join(format!("{name}.cbz")), index as u8 * 40);
    }
    {
        let store = LibraryStore::create(&library_root, "选择作用域测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 4, "首扫应入库 4 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root.clone());
    ui.window().set_size(slint::PhysicalSize::new(1280, 760));
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), |ui| ui.get_total_count() == 4),
        "打开库后应有 4 部，实际 {}",
        ui.get_total_count()
    );

    // ⌘A 在搜索框里必须让给文本输入：菜单项禁用；回到网格后可再全选漫画。
    ui.invoke_focus_search();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_search_focused()),
        "搜索框应获得焦点"
    );
    assert!(
        !ui.get_select_all_enabled(),
        "搜索框有焦点时「全选漫画」必须禁用，否则 ⌘A 会误选全部漫画"
    );
    ui.invoke_refocus();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| !ui.get_search_focused()),
        "refocus 后搜索框应失焦"
    );
    assert!(ui.get_select_all_enabled(), "网格焦点下 ⌘A 应可用");

    // 搜索 Alpha 并全选（模拟用户按 ⌘A）。
    ui.invoke_search_changed(SharedString::from("Alpha"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 2),
        "搜索 Alpha 应剩 2 部"
    );
    ui.invoke_select_all_view();
    assert_eq!(ui.get_selected_count(), 2, "Alpha 应选中 2 部");

    // 改搜 Beta：旧选择必须立刻清空，不能留下不可见的 2 部。
    ui.invoke_search_changed(SharedString::from("Beta"));
    assert_eq!(
        ui.get_selected_count(),
        0,
        "搜索条件变化后必须清空旧选择（否则会跨搜索删除）"
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            let comics = ui.get_comics();
            comics.row_count() == 2
                && (0..comics.row_count()).all(|index| {
                    comics
                        .row_data(index)
                        .map(|card| card.title.starts_with("Beta"))
                        .unwrap_or(false)
                })
        }),
        "搜索 Beta 应剩 2 部"
    );

    // 只选 Beta 1：删除确认必须只提这一部，不能带上 Alpha 的旧选择。
    let beta_id = {
        let comics = ui.get_comics();
        (0..comics.row_count())
            .filter_map(|index| comics.row_data(index))
            .find(|card| card.title.starts_with("Beta 1"))
            .map(|card| card.id)
            .expect("应找到 Beta 1")
    };
    ui.invoke_select_comic_with(beta_id, false, false);
    assert_eq!(ui.get_selected_count(), 1, "应只选中 Beta 1");
    ui.invoke_request_delete_comics(beta_id);
    assert!(ui.get_show_delete_confirm(), "应弹出删除确认");
    let confirm = ui.get_delete_confirm_text().to_string();
    assert!(
        confirm.contains("1 部漫画") && confirm.contains("Beta 1"),
        "删除确认应明确只处理 1 部 Beta 1：{confirm}"
    );
    assert!(!confirm.contains("Alpha"), "确认文案不应包含旧搜索结果");
    ui.invoke_cancel_delete_comics();

    // 切到「未读」范围：旧选择也必须清空（搜索词仍在，所以结果仍是 Beta 2 部）。
    ui.invoke_select_item(SharedString::from("view:unread"));
    assert_eq!(ui.get_selected_count(), 0, "切换视图后必须清空选择");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 2),
        "搜索词仍生效时应保持 2 部"
    );
    ui.invoke_select_item(SharedString::from("view:all"));
    ui.invoke_clear_search();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 4),
        "清空搜索后应回到 4 部"
    );
    assert_eq!(ui.get_selected_count(), 0, "清空搜索后不应有隐藏选择");

    // 「仅移除记录」实测：只移除当前视图选中的 Beta 1，Alpha 两部必须完好。
    ui.invoke_search_changed(SharedString::from("Beta"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            let comics = ui.get_comics();
            comics.row_count() == 2
                && (0..comics.row_count()).all(|index| {
                    comics
                        .row_data(index)
                        .map(|card| card.title.starts_with("Beta"))
                        .unwrap_or(false)
                })
        }),
        "再次搜索 Beta 应有 2 部"
    );
    let beta_id = {
        let comics = ui.get_comics();
        (0..comics.row_count())
            .filter_map(|index| comics.row_data(index))
            .find(|card| card.title.starts_with("Beta 1"))
            .map(|card| card.id)
            .expect("应找到 Beta 1")
    };
    ui.invoke_select_comic_with(beta_id, false, false);
    ui.invoke_request_delete_comics(beta_id);
    assert!(ui.get_show_delete_confirm());
    ui.invoke_confirm_delete_comics(false);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 1),
        "仅移除 Beta 1 后当前搜索应剩 1 部"
    );
    {
        let store = LibraryStore::open(&library_root).expect("重新打开库");
        assert_eq!(
            store.list_comics(100).expect("列出库记录").len(),
            3,
            "数据库应只少 1 部（Alpha 两部必须保留）"
        );
    }
    assert!(
        library_root.join("Alpha 1.cbz").exists(),
        "Alpha 1 文件必须仍在"
    );
    assert!(
        library_root.join("Alpha 2.cbz").exists(),
        "Alpha 2 文件必须仍在"
    );
    ui.invoke_clear_search();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 3),
        "清空搜索后应剩 3 部"
    );
}
