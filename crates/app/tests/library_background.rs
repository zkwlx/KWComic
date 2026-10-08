//! 封面背景层（`docs/05` LIB-37）集成测试：
//! 开关 / 不透明度 / 模糊写设置；选中漫画后取背景封面（模糊档决定交付分辨率）；关掉清空两层。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::ComponentHandle;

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

/// 造一个单页 CBZ（400×600，扫描时生成 2:3 封面；尺寸要够大，
/// 才能验证「模糊档 → 更低交付分辨率」这条链路）。
fn write_cbz(path: &Path, red: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(400, 600, image::Rgba([red, 90, 60, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

/// 当前**显示中**那层背景图的宽度（另一层留着旧图做交叉淡入，所以不能取 max）。
fn background_width(ui: &AppWindow) -> u32 {
    if ui.get_background_layer_a() {
        ui.get_background_cover_a().size().width
    } else {
        ui.get_background_cover_b().size().width
    }
}

#[test]
fn cover_background_follows_selection_and_settings() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    for index in 0..3u8 {
        write_cbz(
            &library_root.join(format!("背景 {index:03}.cbz")),
            40 + index * 60,
        );
    }
    let comic_id = {
        let store = LibraryStore::create(&library_root, "lib").expect("建库");
        scan_library(&store, ScanOptions::default()).expect("扫描");
        store.list_comics(10).expect("列表")[0].id as i32
    };

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建书库窗口");
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
    let app = App::new(&ui, settings, data_root.clone());
    app.open_from_finder(library_root.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_total_count() == 3),
        "打开库后网格应有 3 部"
    );
    assert!(!ui.get_background_from_cover(), "默认关闭（LIB-37）");
    assert_eq!(background_width(&ui), 0, "没开时两层都是空图");

    // 选中一部 → 打开背景：设置落盘 + 后台取一张背景封面
    ui.invoke_select_comic_with(comic_id, true, false);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), move |ui| {
        ui.get_has_selection() && ui.get_detail().id == comic_id
    }));
    ui.invoke_set_background_from_cover(true);
    let with_background = ui.clone_strong();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), move |_| {
            with_background.get_background_from_cover()
                && (with_background.get_background_layer_a()
                    && with_background.get_background_cover_a().size().width > 0
                    || !with_background.get_background_layer_a()
                        && with_background.get_background_cover_b().size().width > 0)
        }),
        "打开后应取到背景封面（当前 {}）",
        background_width(&ui)
    );
    let saved = Settings::load(AppScope::Library, &data_root);
    assert!(saved.value().library_background_from_cover);
    // 默认模糊 24 → 交付 96 宽（`background_cover_width` 的档位）
    assert_eq!(
        background_width(&ui),
        96,
        "默认模糊档应交付 96 宽的低分辨率封面"
    );

    // 模糊调大 → 交付分辨率变小（缓存键跟着变，重新请求）
    ui.invoke_set_background_blur(30.0);
    let blurred = ui.clone_strong();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), move |_| {
            let width = if blurred.get_background_layer_a() {
                blurred.get_background_cover_a().size().width
            } else {
                blurred.get_background_cover_b().size().width
            };
            width > 0 && width <= 64
        }),
        "模糊 30 应换到更低的交付档（当前 {}）",
        background_width(&ui)
    );
    assert_eq!(
        Settings::load(AppScope::Library, &data_root)
            .value()
            .library_background_blur,
        30.0
    );

    ui.invoke_set_background_opacity(0.6);
    assert!((ui.get_background_opacity() - 0.6).abs() < 0.01);
    assert!(
        (Settings::load(AppScope::Library, &data_root)
            .value()
            .library_background_opacity
            - 0.6)
            .abs()
            < 0.01
    );

    // 关掉 → 清空两层 + 落盘
    ui.invoke_set_background_from_cover(false);
    assert_eq!(background_width(&ui), 0, "关掉后两层都清空");
    assert!(
        !Settings::load(AppScope::Library, &data_root)
            .value()
            .library_background_from_cover
    );
}
