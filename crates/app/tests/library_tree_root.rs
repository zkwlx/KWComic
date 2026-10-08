//! 目录树右键两项（`docs/12` R12）集成测试：
//! 「更新此文件夹」只扫子树（前缀外不动）；「设为根 / 返回全部目录」是视图状态。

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

/// 造一个单页 CBZ。
fn write_cbz(path: &Path, red: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(40, 60, image::Rgba([red, 90, 60, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

/// 侧栏目录行里有没有这个 label。
fn sidebar_has_folder(ui: &AppWindow, label: &str) -> bool {
    let rows = ui.get_sidebar_rows();
    (0..rows.row_count())
        .filter_map(|index| rows.row_data(index))
        .any(|row| row.kind == 2 && row.label == label)
}

#[test]
fn subtree_update_and_display_root() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(library_root.join("甲/卷一")).expect("甲");
    std::fs::create_dir_all(library_root.join("乙")).expect("乙");
    write_cbz(&library_root.join("甲/卷一/甲-01.cbz"), 60);
    write_cbz(&library_root.join("乙/乙-01.cbz"), 200);
    let (jia_id, sibling_path, jia_comic_path) = {
        let store = LibraryStore::create(&library_root, "lib").expect("建库");
        scan_library(&store, ScanOptions::default()).expect("扫描");
        let folders = store.list_folders().expect("目录树");
        let jia_id = folders
            .iter()
            .find(|folder| folder.name == "甲")
            .expect("甲目录")
            .id as i32;
        (
            jia_id,
            library_root.join("乙/乙-01.cbz"),
            library_root.join("甲/卷一/甲-01.cbz"),
        )
    };

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建书库窗口");
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
    let app = App::new(&ui, settings, data_root.clone());
    app.open_from_finder(library_root.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_total_count() == 2 && sidebar_has_folder(ui, "乙")
        }),
        "打开库后应有两部漫画与甲乙两个目录"
    );

    // 「更新此文件夹」：前缀外（乙）删掉文件也不该动它的记录
    std::fs::remove_file(&sibling_path).expect("删除乙里的文件");
    ui.invoke_update_folder(jia_id);
    let finished = ui.clone_strong();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), move |_| {
            !finished.get_scanning() && finished.get_toast_text().contains("更新完成")
        }),
        "子树更新应完成并提示（当前 {}）",
        ui.get_toast_text()
    );
    assert!(
        ui.get_toast_text().contains("「甲」更新完成"),
        "提示里要带目录名（当前 {}）",
        ui.get_toast_text()
    );
    {
        let store = LibraryStore::open(&library_root).expect("打开库");
        assert_eq!(
            store.list_comics(0).expect("列表").len(),
            2,
            "前缀外（乙）的缺失不归这次扫描管"
        );
    }

    // 「设为根」：侧栏只剩甲的子树（甲的「卷一」还在，乙消失），面包屑首项变成「← 返回全部目录」
    ui.invoke_set_tree_root(jia_id);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), move |ui| {
            ui.get_tree_root_id() == jia_id
                && sidebar_has_folder(ui, "卷一")
                && !sidebar_has_folder(ui, "乙")
        }),
        "设为根后侧栏只显示甲的子树（当前 root={}，卷一={}，乙={}）",
        ui.get_tree_root_id(),
        sidebar_has_folder(&ui, "卷一"),
        sidebar_has_folder(&ui, "乙")
    );
    assert_eq!(ui.get_view_title(), "甲", "设为根会顺手切到这个目录");
    let crumbs = ui.get_folder_crumbs();
    assert!(crumbs.row_count() >= 1);
    let first = crumbs.row_data(0).expect("面包屑首项");
    assert!(
        first.label.contains("返回全部目录"),
        "面包屑首项应是「← 返回全部目录」（当前 {}）",
        first.label
    );
    assert_eq!(first.key, SharedString::from("tree-root:clear"));

    // 点面包屑首项（与用户点击同一条链路）= 退出显示根，乙回来
    ui.invoke_select_item(first.key.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_tree_root_id() == -1 && sidebar_has_folder(ui, "乙")
        }),
        "返回全部目录后完整目录树应恢复"
    );

    // 甲/ 里的文件删掉再「更新此文件夹」：前缀内正常标缺失
    std::fs::remove_file(&jia_comic_path).expect("删除甲里的文件");
    ui.invoke_update_folder(jia_id);
    let finished = ui.clone_strong();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), move |_| {
            !finished.get_scanning() && finished.get_toast_text().contains("移除 1")
        }),
        "前缀内的缺失应被清理（当前 {}）",
        ui.get_toast_text()
    );
}
