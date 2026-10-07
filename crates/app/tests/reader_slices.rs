//! 连续 / 条漫长页的纵向切片集成测试（`docs/17` #5 第二步）。
//!
//! 无头后端 + 真实会话/渲染池：开一本「长条页 + 普通页」的 CBZ，切连续模式，
//! 断言长页只取「可见窗口 ± 预取」里的横带、滚动后补新带并裁掉旧带。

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
use slint::{ComponentHandle, Model};

/// 等条件成立（或超时）：真实事件循环里每 20ms 检查一次（与 `reader_flow` 同口径）。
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

/// 造一本「长条页（400×6000）+ 普通页（400×600）」的 CBZ。
fn write_long_cbz(path: &Path) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (index, (width, height)) in [(400u32, 6000u32), (400, 600)].into_iter().enumerate() {
        writer
            .start_file(format!("{:03}.png", index + 1), options)
            .expect("写条目");
        let mut page = image::RgbaImage::new(width, height);
        for (x, y, pixel) in page.enumerate_pixels_mut() {
            *pixel = image::Rgba([40, (x % 256) as u8, (y % 256) as u8, 255]);
        }
        let mut png = Vec::new();
        page.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

/// 读第 `index` 行（0 起）的横带 `(y, height)` 列表。
fn slices_of(ui: &ReaderWindow, index: usize) -> Vec<(f32, f32)> {
    let model = ui.get_pages();
    let Some(item) = model.row_data(index) else {
        return Vec::new();
    };
    item.slices
        .iter()
        .map(|slice| (slice.y, slice.height))
        .collect()
}

#[test]
fn continuous_long_page_uses_scroll_windowed_slices() {
    // 真实光栅化（Skia）+ 真实时间：下面要看「页有没有被纵向压扁」，需要能取快照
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
    let cache_root = temp.path().join("cache");
    let comic = temp.path().join("长条 001.cbz");
    write_long_cbz(&comic);

    let store = ReaderStateStore::open(comic_core::paths::reader_state_db_path(&data_root))
        .expect("状态库");
    let manager = Arc::new(SessionManager::new(Arc::new(store)));
    let settings = Settings::load(AppScope::Reader, &data_root);
    let ui = ReaderWindow::new().expect("创建阅读器窗口");
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
    let app = App::new(
        &ui,
        manager,
        data_root.clone(),
        cache_root.clone(),
        settings,
    );

    app.open_external_path(comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 2
        }),
        "两页的 CBZ 应打开完成"
    );
    ui.invoke_set_mode(2);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_mode_index() == 2
        }),
        "应切到连续模式"
    );

    // 逐页尺寸是后台探测的：先等模型拿到真实比例（6000/400 = 15），再谈切片
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_pages()
                .row_data(0)
                .map(|item| item.ratio > 14.0)
                .unwrap_or(false)
        }),
        "后台探测落地后第 1 行比例应为 15（当前 {:?}）",
        ui.get_pages().row_data(0).map(|item| item.ratio)
    );

    // 长页（第 1 行）只取可见窗口附近的横带：页高 ≈ 1256×15 ≈ 18840，窗口 ≈ 1-2 条 1024 的带。
    let observed = Rc::new(Cell::new(0usize));
    let observed_in_closure = Rc::clone(&observed);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), move |ui| {
            let slices = slices_of(ui, 0);
            observed_in_closure.set(slices.len());
            !slices.is_empty() && slices.iter().all(|(_, height)| *height < 0.2)
        }),
        "长页应按比例出现窄横带（当前 {:?}）",
        slices_of(&ui, 0)
    );
    let first = slices_of(&ui, 0);
    assert!(first.len() <= 4, "只应取可见窗口 ± 预取里的几条：{first:?}");
    assert!(first[0].0 < 0.01, "第一条横带应从页首开始：{first:?}");
    let covered: f32 = first.iter().map(|(_, height)| *height).sum();
    assert!(
        covered < 0.5,
        "不应把整页都取下来（覆盖 {covered}，页高 18840）：{first:?}"
    );
    // 普通页（第 2 行）不切片
    assert!(
        slices_of(&ui, 1).is_empty(),
        "普通页仍走整页交付，不应有横带"
    );

    // 滚到长页中段（真实滚轮事件）：补该窗口的横带，页首的旧带被裁掉
    for _ in 0..40 {
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
                position: slint::LogicalPosition::new(640.0, 400.0),
                delta_x: 0.0,
                delta_y: -200.0,
            });
    }
    assert!(
        ui.get_continuous_scroll_y() < -4000.0,
        "滚轮应把内容滚下去（当前 {}）",
        ui.get_continuous_scroll_y()
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            slices_of(ui, 0).iter().any(|(y, _)| *y > 0.4 && *y < 0.6)
        }),
        "滚到中段应补该窗口的横带（当前 {:?}）",
        slices_of(&ui, 0)
    );
    let scrolled = slices_of(&ui, 0);
    assert!(
        scrolled.iter().all(|(y, _)| y.is_finite()),
        "横带位置应是有效比例：{scrolled:?}"
    );
    assert!(
        scrolled.iter().all(|(y, _)| *y > 0.2),
        "滚走后的旧横带应被裁掉（只留窗口内的）：{scrolled:?}"
    );

    // 页面保持原始纵横比（回归：行高曾用「宽 ÷ 高宽比」，长页被纵向压扁成 1/N）。
    // 用内容总高间接量 Slint 的真实行高：长页行 ≈ (1256-24)×15 + 8 + 8 ≈ 18848、
    // 普通页行 ≈ 1856 —— 滚到底时 content-y ≈ -(总高 - 视口) ≈ -19900。
    ui.set_continuous_scroll_y(-1_000_000.0);
    let bottom = ui.get_continuous_scroll_y();
    assert!(
        bottom < -18_000.0,
        "长页行高应按「页宽 × 高宽比」计（滚到底 content-y 应 ≈ -19900，当前 {}）",
        bottom
    );
}
