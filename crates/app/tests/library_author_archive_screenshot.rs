//! 归集到作者目录的视觉回归（对话框第一步：分组 / 目标目录 / 歧义确认）。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, Model, PhysicalSize, SharedPixelBuffer, SharedString};

const BASELINE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/screenshots");
static SKIPPED: AtomicUsize = AtomicUsize::new(0);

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

fn assert_matches_baseline(name: &str, snapshot: &SharedPixelBuffer<slint::Rgba8Pixel>) {
    let path: PathBuf = Path::new(BASELINE_DIR).join(format!("{name}.png"));
    let actual = image::RgbaImage::from_raw(
        snapshot.width(),
        snapshot.height(),
        snapshot.as_bytes().to_vec(),
    )
    .expect("构造截图");
    if std::env::var_os("UPDATE_SCREENSHOTS").is_some() {
        std::fs::create_dir_all(BASELINE_DIR).expect("建基线目录");
        actual.save(&path).expect("写基线");
        println!("已更新基线：{}", path.display());
        return;
    }
    let Ok(baseline) = image::open(&path) else {
        SKIPPED.fetch_add(1, Ordering::Relaxed);
        println!("跳过截图 {name}：本地没有基线 {}", path.display());
        return;
    };
    let baseline = baseline.to_rgba8();
    assert_eq!(
        (baseline.width(), baseline.height()),
        (actual.width(), actual.height()),
        "窗口尺寸变了（{name}）"
    );
    let total = (baseline.width() * baseline.height()) as usize;
    let diff = baseline
        .pixels()
        .zip(actual.pixels())
        .filter(|(left, right)| {
            left.0
                .iter()
                .zip(right.0.iter())
                .any(|(a, b)| (*a as i16 - *b as i16).abs() > 6)
        })
        .count();
    assert!(
        diff as f64 / total as f64 <= 0.005,
        "截图 {name} 差异 {:.3}%",
        diff as f64 / total as f64 * 100.0
    );
}

#[test]
fn author_archive_groups_render() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: false,
            threading: true,
            renderer_name: Some("skia".into()),
        },
    )))
    .expect("设置测试后端");

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    for (index, name) in [
        "[クリムゾン (赤木リオ)] 作品A.cbz",
        "[赤木リオ] 作品B.cbz",
        "[クリムゾン] 作品C.cbz",
    ]
    .iter()
    .enumerate()
    {
        write_cbz(
            &library_root.join(format!("2026-0{}/{}", index + 1, name)),
            index as u8 * 40,
        );
    }
    {
        let store = LibraryStore::create(&library_root, "作者归集截图库").expect("建库");
        scan_library(&store, ScanOptions::default()).expect("扫描");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root);
    ui.window().set_size(PhysicalSize::new(1280, 760));
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(wait_until_ui(&ui, Duration::from_secs(15), |ui| {
        ui.get_total_count() == 3
    }));
    ui.invoke_search_changed(SharedString::from("作品"));
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_author_context_visible()
    }));
    ui.invoke_open_author_archive_all();
    assert!(wait_until_ui(&ui, Duration::from_secs(5), |ui| {
        ui.get_show_author_archive() && ui.get_author_archive_groups().row_count() == 3
    }));
    wait_until_ui(&ui, Duration::from_millis(300), |_| false);
    let snapshot = ui.window().take_snapshot().expect("归集对话框截图");
    assert_matches_baseline("author-archive-groups", &snapshot);
}
