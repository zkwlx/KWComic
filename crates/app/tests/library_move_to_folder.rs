//! 移动到目录（2026-11-08）：选中漫画 → 指定库内目录 → 移动 → 撤销。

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

#[test]
fn selected_comics_move_to_one_folder_and_undo() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    let files = [
        library_root.join("2026-01/A.cbz"),
        library_root.join("2026-02/B.cbz"),
        library_root.join("2026-03/C.cbz"),
    ];
    for (index, path) in files.iter().enumerate() {
        write_cbz(path, index as u8 * 50);
    }
    {
        let store = LibraryStore::create(&library_root, "移动测试库").expect("建库");
        assert_eq!(
            scan_library(&store, ScanOptions::default())
                .expect("扫描")
                .added,
            3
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
        ui.get_total_count() == 3
    }));

    ui.invoke_select_all_view();
    ui.invoke_open_move_to_folder(-1);
    assert!(wait_until_ui(&ui, Duration::from_secs(5), |ui| {
        ui.get_show_move_to_folder() && ui.get_move_to_folder_count() == 3
    }));
    ui.invoke_edit_move_to_folder_target(SharedString::from("归档/选中漫画"));
    ui.invoke_apply_move_to_folder();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), move |ui| {
            ui.get_move_to_folder_run_id() >= 0
        }),
        "移动应生成可撤销批次，状态：{}",
        ui.get_move_to_folder_status()
    );
    for name in ["A.cbz", "B.cbz", "C.cbz"] {
        assert!(library_root.join("归档/选中漫画").join(name).exists());
    }

    ui.invoke_undo_move_to_folder();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), move |ui| {
            ui.get_move_to_folder_run_id() < 0 && files.iter().all(|path| path.exists())
        }),
        "撤销后 3 部应回原目录"
    );
}
