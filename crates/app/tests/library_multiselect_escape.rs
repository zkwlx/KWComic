//! 多选模式的两个安全回归（用户 2026-11-06）：
//! 1. 在目录 A 多选后进入目录 B，旧选择必须清空；删除 B 里的 1 部不能带上 A；
//! 2. `Esc` 只在多选模式下退出多选（关闭模式 + 清空选择），普通单选不响应。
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
fn multiselect_clears_on_folder_change_and_esc_exits_mode() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    let folder_a = library_root.join("A");
    let folder_b = library_root.join("B");
    std::fs::create_dir_all(&folder_a).expect("建 A");
    std::fs::create_dir_all(&folder_b).expect("建 B");
    for (dir, name, red) in [
        (&folder_a, "Alpha 1.cbz", 20u8),
        (&folder_a, "Alpha 2.cbz", 40),
        (&folder_b, "Beta 1.cbz", 60),
        (&folder_b, "Beta 2.cbz", 80),
    ] {
        write_cbz(&dir.join(name), red);
    }
    {
        let store = LibraryStore::create(&library_root, "多选安全测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 4, "首扫应入库 4 部");
    }
    let (folder_a_id, folder_b_id) = {
        let store = LibraryStore::open(&library_root).expect("打开库");
        let folders = store.list_folders().expect("目录");
        let id_of = |name: &str| {
            folders
                .iter()
                .find(|folder| folder.name == name)
                .map(|folder| folder.id)
                .expect("目录应存在")
        };
        (id_of("A"), id_of("B"))
    };

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root.clone());
    ui.window().set_size(slint::PhysicalSize::new(1280, 760));
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), |ui| ui.get_total_count() == 4),
        "打开库后应有 4 部"
    );

    // 目录 A：全选（多选模式 ON）。
    ui.invoke_select_item(SharedString::from(format!("folder:{folder_a_id}")));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 2),
        "目录 A 应有 2 部"
    );
    ui.invoke_select_all_view();
    assert_eq!(ui.get_selected_count(), 2);
    assert!(ui.get_multi_select(), "全选会进入多选模式");

    // 目录 B：上一目录的选择必须清空，不能参与后续删除。
    ui.invoke_select_item(SharedString::from(format!("folder:{folder_b_id}")));
    assert_eq!(
        ui.get_selected_count(),
        0,
        "切换目录后必须清空上一目录的选择"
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
        "目录 B 应有 2 部 Beta"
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
    assert_eq!(ui.get_selected_count(), 1);
    ui.invoke_request_delete_comics(beta_id);
    assert!(ui.get_show_delete_confirm());
    let confirm = ui.get_delete_confirm_text().to_string();
    assert!(
        confirm.contains("1 部漫画") && confirm.contains("Beta 1"),
        "删除确认只能包含当前目录的 Beta 1：{confirm}"
    );
    assert!(!confirm.contains("Alpha"), "不能带上上一目录的 Alpha");
    ui.invoke_cancel_delete_comics();

    // Esc 在多选模式下：关闭多选并清空选择。
    assert!(ui.get_multi_select());
    ui.invoke_escape_pressed();
    assert!(!ui.get_multi_select(), "Esc 应退出多选模式");
    assert_eq!(ui.get_selected_count(), 0, "Esc 退出多选时应清空选择");

    // Esc 在普通单选下不改变选择。
    ui.invoke_select_comic_with(beta_id, false, false);
    assert_eq!(ui.get_selected_count(), 1);
    assert!(!ui.get_multi_select());
    ui.invoke_escape_pressed();
    assert_eq!(
        ui.get_selected_count(),
        1,
        "非多选模式下 Esc 不应清掉普通单选"
    );
}
