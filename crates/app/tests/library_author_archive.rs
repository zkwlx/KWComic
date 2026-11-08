//! 归集到作者目录集成测试（2026-11-08）：
//! 搜索 → 作者上下文 → 分组/歧义确认 → 目标目录 → 预览 → 移动 → 撤销。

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
    std::fs::create_dir_all(path.parent().expect("父目录")).expect("建目录");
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
fn author_archive_moves_cross_directory_and_undoes() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    let a = library_root.join("2026-01/[クリムゾン (赤木リオ)] 作品A.cbz");
    let b = library_root.join("2026-02/[赤木リオ] 作品B.cbz");
    let c = library_root.join("2026-03/[クリムゾン] 作品C.cbz");
    write_cbz(&a, 20);
    write_cbz(&b, 50);
    write_cbz(&c, 80);
    {
        let store = LibraryStore::create(&library_root, "作者归集测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 3, "首扫应入库 3 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root.clone());
    ui.window().set_size(slint::PhysicalSize::new(1280, 760));
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(wait_until_ui(&ui, Duration::from_secs(15), |ui| {
        ui.get_total_count() == 3
    }));

    ui.invoke_search_changed(SharedString::from("作品"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_total_count() == 3 && ui.get_author_context_visible()
        }),
        "搜索应有 3 部且出现作者上下文，实际 {} / {}",
        ui.get_total_count(),
        ui.get_author_context_visible()
    );
    assert!(ui.get_author_context_text().contains("作者"));
    ui.invoke_open_author_archive_all();
    assert!(wait_until_ui(&ui, Duration::from_secs(5), |ui| {
        ui.get_show_author_archive() && ui.get_author_archive_groups().row_count() == 3
    }));

    let groups = ui.get_author_archive_groups();
    let keys: Vec<(String, String, String)> = (0..groups.row_count())
        .filter_map(|index| groups.row_data(index))
        .map(|row| {
            (
                row.key.to_string(),
                row.author.to_string(),
                row.organization.to_string(),
            )
        })
        .collect();
    assert!(
        keys.iter()
            .any(|(_, author, org)| { author == "赤木リオ" && org == "クリムゾン" })
    );

    for (key, author, organization) in keys {
        if author == "赤木リオ" && organization.is_empty() {
            ui.invoke_set_author_group_role(SharedString::from(key.clone()), true);
        } else if author == "クリムゾン" && organization.is_empty() {
            ui.invoke_set_author_group_role(SharedString::from(key.clone()), false);
        }
        let (final_author, final_org) = if author == "クリムゾン" {
            ("赤木リオ".to_string(), "クリムゾン".to_string())
        } else {
            (author, organization)
        };
        ui.invoke_edit_author_group(
            SharedString::from(key.clone()),
            SharedString::from(final_author),
            SharedString::from(final_org),
        );
        ui.invoke_edit_author_target(SharedString::from(key), SharedString::from("作者/赤木リオ"));
    }

    ui.invoke_preview_author_archive();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_author_archive_step() == 1 && ui.get_author_archive_previews().row_count() == 3
        }),
        "预览应有 3 行，状态：{}",
        ui.get_author_archive_status()
    );
    ui.invoke_apply_author_archive();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), move |ui| {
            ui.get_author_archive_run_id() >= 0
        }),
        "归集应生成可撤销批次，状态：{}",
        ui.get_author_archive_status()
    );
    assert!(
        library_root
            .join("作者/赤木リオ/[クリムゾン (赤木リオ)] 作品A.cbz")
            .exists()
    );
    assert!(
        library_root
            .join("作者/赤木リオ/[赤木リオ] 作品B.cbz")
            .exists()
    );
    assert!(
        library_root
            .join("作者/赤木リオ/[クリムゾン] 作品C.cbz")
            .exists()
    );
    assert!(!a.exists() && !b.exists() && !c.exists());

    ui.invoke_undo_author_archive();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), move |ui| {
            ui.get_author_archive_run_id() < 0 && a.exists() && b.exists() && c.exists()
        }),
        "撤销后 3 部应回原目录"
    );
}
