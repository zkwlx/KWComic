//! 双页缩放在 Retina（dpr=2）下的回归用例（用户 2026-10-16 反馈）。
//!
//! 场景：1024×1024 的两页在双页「整页」模式下并排装不下 → 合成回退到整体等比缩放。
//! 回退路径原先把缩放夹在 1.0（`plan_spread_maximized` 的 `uniform.min(1.0)`），
//! 于是两张方页保持 1:1、整屏缩在窗口中间——宽高都没占满（实测 1032×512 逻辑像素）。
//!
//! 测试后端默认 dpr=1，这个坑在别的用例里复现不出来（dpr=1 时回退缩放 < 1，钳制不生效），
//! 所以这里手动把 scale factor 切到 2；窗口物理 2560×1720 = 逻辑 1280×860。
//! 修复前显示 1032×512，修复后 2048×1021（回退路径允许放大，占满页面区宽度）。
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
use slint::{ComponentHandle, PhysicalSize, SharedString};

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

/// 造一个每页 1024×1024 的 CBZ（复刻用户那本 AI 生成漫画的方页）。
fn write_square_cbz(path: &Path, pages: u32) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("写条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(1024, 1024, image::Rgba([(page * 30) as u8, 120, 90, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

#[test]
fn square_spread_fills_the_viewport_at_dpr2() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: false,
            threading: true,
            renderer_name: Some("skia".into()),
        },
    )))
    .expect("设置测试后端");

    let temp = tempfile::tempdir().expect("tempdir");
    let comic = temp.path().join("squares.cbz");
    write_square_cbz(&comic, 6);

    let data_root = temp.path().join("data");
    let settings = Settings::load(AppScope::Reader, &data_root);
    let store = ReaderStateStore::in_memory().expect("内存状态库");
    let manager = Arc::new(SessionManager::new(Arc::new(store)));
    let cache_root = temp.path().join("cache");
    let ui = ReaderWindow::new().expect("创建阅读器窗口");
    ui.set_app_version(SharedString::from(comic_suite_desktop::APP_VERSION));
    let app = App::new(&ui, manager, data_root, cache_root, settings);

    // Retina：dpr=2，物理 2560×1720 → 逻辑 1280×860（与默认窗口同逻辑尺寸）
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
    ui.window().set_size(PhysicalSize::new(2560, 1720));
    app.open_external_path(comic);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_has_comic() && !ui.get_page_loading()
        }),
        "应打开并完成首屏渲染"
    );
    ui.invoke_set_mode(1);
    ui.invoke_goto_page(4);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_index() == 4 && !ui.get_page_loading()
        }),
        "应到达第 4 页并渲染完成"
    );
    // 窗口尺寸变化会再触发一次渲染，等它稳定后再读数
    let _ = ui.window().take_snapshot();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| !ui.get_page_loading()),
        "应再次稳定"
    );
    let width = ui.get_page_display_width();
    let height = ui.get_page_display_height();
    assert!(
        width >= 1500.0,
        "回退路径要放大到占满页面区：宽度应明显大于源图 1024，实际 {width}×{height}"
    );
    assert!(
        height >= 900.0,
        "高度要随宽度一起放大（修复前 512）：实际 {width}×{height}"
    );
    assert!(width > height, "横向跨页应比它更高：实际 {width}×{height}");
}
