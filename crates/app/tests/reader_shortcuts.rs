//! 快捷键自定义（`docs/17` #6）集成测试：录制改键 → 落盘 → 新键生效 / 旧键失效 / 冲突拒绝。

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
use slint::{ComponentHandle, Model, SharedString};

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

/// 造一个 `pages` 页的 CBZ（每页 40×60）。
fn write_cbz(path: &Path, pages: u32) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("写条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(40, 60, image::Rgba([page as u8 * 40, 80, 120, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

fn send_key(ui: &ReaderWindow, text: &str) {
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: SharedString::from(text),
        });
}

#[test]
fn rebind_bare_key_takes_effect_and_conflicts_are_rejected() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    let comic = temp.path().join("键位 001.cbz");
    write_cbz(&comic, 3);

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
            ui.get_page_count() == 3
        }),
        "3 页 CBZ 应打开完成"
    );
    ui.invoke_set_mode(0);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_mode_index() == 0 && !ui.get_page_loading()
    }));
    assert_eq!(ui.get_page_index(), 1);

    // "n" 默认没绑任何动作
    send_key(&ui, "n");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(2), |ui| ui.get_page_index() == 1),
        "未绑定的键不应翻页"
    );

    // 打开编辑器，录制 "n" 绑给「下一页」
    ui.invoke_open_shortcuts();
    assert!(ui.get_show_shortcuts(), "菜单 / 设置面板应能打开编辑器");
    let rows = ui.get_shortcut_editor_rows();
    assert!(
        (0..rows.row_count()).any(|index| {
            rows.row_data(index)
                .map(|row| row.id == "next-page")
                .unwrap_or(false)
        }),
        "编辑器应列出 next-page"
    );
    ui.invoke_record_shortcut(SharedString::from("next-page"));
    assert!(ui.get_shortcut_recording(), "进入录制态");
    send_key(&ui, "n");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_shortcut_hint().contains("已绑定") && !ui.get_shortcut_recording()
        }),
        "录制后应提示已绑定（当前 {}）",
        ui.get_shortcut_hint()
    );
    // 落盘：只写与默认不同的项
    let saved = Settings::load(AppScope::Reader, &data_root)
        .value()
        .shortcuts
        .clone();
    assert!(
        saved.contains("next-page") && saved.contains("\"n\""),
        "改键应落盘：{saved}"
    );
    // 帮助浮层的键位也跟着生效映射走
    let help = ui.get_shortcut_rows();
    assert!(
        (0..help.row_count()).any(|index| {
            help.row_data(index)
                .map(|row| row.keys == "N")
                .unwrap_or(false)
        }),
        "帮助浮层应显示新键位 N"
    );
    ui.invoke_close_shortcuts();
    assert!(!ui.get_show_shortcuts(), "关闭编辑器");

    // 新键生效：n 翻到第 2 页
    send_key(&ui, "n");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_page_index() == 2),
        "改键后 n 应翻页（当前第 {} 页）",
        ui.get_page_index()
    );
    // 旧默认键（→）不再触发这个动作
    send_key(&ui, "\u{F703}");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(2), |ui| ui.get_page_index() == 2),
        "覆盖后 → 不应再翻页（当前第 {} 页）",
        ui.get_page_index()
    );

    // 冲突：把 "n" 再绑给「上一页」应被拒（提示 + 原绑定不变）
    ui.invoke_open_shortcuts();
    ui.invoke_record_shortcut(SharedString::from("prev-page"));
    send_key(&ui, "n");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_shortcut_hint().contains("占用")
        }),
        "冲突应提示（当前 {}）",
        ui.get_shortcut_hint()
    );
    assert_eq!(ui.get_page_index(), 2, "冲突期间不应触发任何动作");
    ui.invoke_close_shortcuts();

    // 「上一页」仍是默认的 ←：按一下回到第 1 页
    send_key(&ui, "\u{F702}");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_page_index() == 1),
        "冲突拒绝后上一页仍走默认 ←（当前第 {} 页）",
        ui.get_page_index()
    );

    // 恢复默认：next-page 回到 → 且 n 失效
    ui.invoke_open_shortcuts();
    ui.invoke_reset_all_shortcuts();
    ui.invoke_close_shortcuts();
    let saved = Settings::load(AppScope::Reader, &data_root)
        .value()
        .shortcuts
        .clone();
    assert_eq!(saved.trim(), "{}", "全部恢复默认后设置应为空对象：{saved}");
    send_key(&ui, "\u{F703}");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_page_index() == 2),
        "恢复默认后 → 应重新翻页（当前第 {} 页）",
        ui.get_page_index()
    );
}
