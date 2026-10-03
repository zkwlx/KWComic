//! 侧栏点击不该让目录列表滚动（用户 2026-10-03 反馈）：
//! 目录很多时，点列表下方的目录项，原来的「游标行居中」逻辑会把左栏滚走——
//! 用户看到的却是「点完之后目录列表跳回了上面」。
//!
//! 根因（Slint 语义）：`ListView` 继承 `Flickable`，`content-y` 向下滚动时是**负值**，
//! 运行时会把正值夹回 0。旧实现写的是 `max(0px, …)` 的居中值，等于每次游标一动就把列表
//! 推回顶部。修复后只在游标行不在视口里时滚最小距离，且偏移用负值。
//!
//! 判定方式（不依赖像素）：40 个顶层目录、600px 高的窗口——侧栏必须滚动才看得到底部。
//! 先用键盘游标走到最深处（列表必须把游标行滚进视口），再点击视口里两个**不同高度**的
//! 目录行；两次点到的目录编号都应是「深处的」，且第二次比第一次更深：
//! 旧实现（列表停在顶部）第一次点击只能点到浅目录，第二次更会被拉回顶部。
//!
//! 为什么单独一个测试文件：Slint 测试后端每个进程只能初始化一次（装全局 platform）。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, PhysicalSize, SharedString};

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

/// 跑一小段事件循环（触发一次渲染 / 布局）。
fn settle(millis: u64) {
    let done = Rc::new(Cell::new(false));
    let flag = Rc::clone(&done);
    slint::Timer::single_shot(Duration::from_millis(millis), move || {
        flag.set(true);
        let _ = slint::quit_event_loop();
    });
    let _ = slint::run_event_loop();
    assert!(done.get(), "等待 {millis}ms 失败");
}

fn wait_until_ui(
    ui: &AppWindow,
    timeout: Duration,
    condition: impl Fn(&AppWindow) -> bool + 'static,
) -> bool {
    let ui = ui.clone_strong();
    wait_until(timeout, move || condition(&ui))
}

/// 在窗口逻辑坐标 (x, y) 合成一次左键点击（测试后端没有内置的公开点击 API）。
fn click_at(ui: &AppWindow, x: f32, y: f32) {
    let window = ui.window();
    let position = slint::LogicalPosition::new(x, y);
    window.dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
    window.dispatch_event(slint::platform::WindowEvent::PointerPressed {
        position,
        button: slint::platform::PointerEventButton::Left,
    });
    window.dispatch_event(slint::platform::WindowEvent::PointerReleased {
        position,
        button: slint::platform::PointerEventButton::Left,
    });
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

/// 目录名「系列NNN」→ 编号；不是这个形状时返回 0。
fn series_number(title: &str) -> u32 {
    title
        .strip_prefix("系列")
        .and_then(|number| number.parse::<u32>().ok())
        .unwrap_or(0)
}

#[test]
fn clicking_bottom_sidebar_row_keeps_the_list_in_place() {
    // 需要 Skia 光栅化：先渲染一帧，ListView 的 `visible-height` / `content-height`
    // 才有值（纯逻辑测试里这两个是 0，游标滚动的条件永远算不出「要滚动」）。
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: false,
            threading: true,
            renderer_name: Some("skia".into()),
        },
    )))
    .expect("设置测试后端");

    // 40 个顶层目录（每个 1 部漫画）→ 侧栏 41 行，600px 高的窗口必须滚动才看得到底部
    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    for series in 0..40u32 {
        let directory = library_root.join(format!("系列{series:03}"));
        std::fs::create_dir_all(&directory).expect("建目录");
        write_cbz(
            &directory.join(format!("漫画 {series:03}.cbz")),
            series as u8,
        );
    }
    {
        let store = LibraryStore::create(&library_root, "侧栏滚动库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 40, "首扫应入库 40 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root.clone());
    ui.window().set_size(PhysicalSize::new(960, 600));
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| ui.get_total_count()
            == 40),
        "打开库后网格应有 40 部漫画，实际 {}",
        ui.get_total_count()
    );
    // 渲染两帧：第一帧完成布局（ListView 高度），第二帧确保取到最新内容
    let _ = ui.window().take_snapshot();
    settle(100);
    let _ = ui.window().take_snapshot();
    settle(100);

    // 键盘游标走到最深一行：列表必须把游标行滚进视口（旧实现做不到——正值被夹回顶部）
    ui.invoke_select_item(SharedString::from("folder:all"));
    for _ in 0..40 {
        ui.invoke_sidebar_key_nav(SharedString::from("down"));
    }
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui
            .get_tree_cursor_index()
            >= 40),
        "键盘游标应走到目录深处，实际 {}",
        ui.get_tree_cursor_index()
    );

    // 视口中部（y=400）应该是「深处的目录」：列表没滚动的话这里只会是 系列012 左右
    click_at(&ui, 120.0, 400.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| series_number(
            &ui.get_view_title()
        ) >= 25),
        "点击视口中部应命中深处的目录（游标已把列表滚到底部），实际标题「{}」",
        ui.get_view_title()
    );
    let first_clicked = series_number(&ui.get_view_title());

    // 再点更靠下的一行：列表**不能**因为上一次点击（游标改变）跳回顶部
    click_at(&ui, 120.0, 560.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            let clicked = series_number(&ui.get_view_title());
            clicked > first_clicked && clicked >= 30
        }),
        "点击下方目录行后列表不该跳回顶部：第一次点到 系列{first_clicked:03}，第二次「{}」",
        ui.get_view_title()
    );
}
