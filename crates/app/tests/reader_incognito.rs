//! 无痕阅读（READ-31）集成测试：开着时不写进度 / 最近 / 打开次数，关掉后恢复正常。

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
use slint::ComponentHandle;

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

/// 造一个 `pages` 页的 CBZ。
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

/// 状态库快照：`(进度页, 阅读秒数, 打开次数, 最近打开时间)`。
fn snapshot(db: &Path, hash: &str) -> (u32, i64, i64, i64) {
    let store = ReaderStateStore::open(db).expect("状态库");
    let recent = store.recent(20).expect("最近列表");
    let entry = recent
        .iter()
        .find(|entry| entry.hash == hash)
        .expect("最近列表里应有这本");
    let (seconds, open_count) = store.reading_totals(hash).expect("读账本").expect("账本");
    (entry.current_page, seconds, open_count, entry.opened_at)
}

#[test]
fn incognito_stops_progress_and_recent_writes_until_disabled() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    let comic = temp.path().join("无痕 001.cbz");
    write_cbz(&comic, 4);
    let db_path = comic_core::paths::reader_state_db_path(&data_root);

    let store = ReaderStateStore::open(&db_path).expect("状态库");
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
            ui.get_page_count() == 4
        }),
        "4 页 CBZ 应打开完成"
    );
    ui.invoke_set_mode(0);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_mode_index() == 0 && !ui.get_page_loading()
    }));

    // 找状态库里的键（内容哈希）并留一份基准快照
    let hash = {
        let store = ReaderStateStore::open(&db_path).expect("状态库");
        store.recent(20).expect("最近列表")[0].hash.clone()
    };
    let before = snapshot(&db_path, &hash);
    assert_eq!(before.0, 1, "刚打开应停在第 1 页");
    assert!(before.2 >= 1, "正常打开应记一次打开次数");

    // 开无痕 → 翻两页 → 退出前 flush → 状态库应一动不动
    ui.invoke_toggle_incognito();
    assert!(ui.get_incognito(), "面板 / 菜单入口应切换状态");
    ui.invoke_next_page();
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 2
    }));
    ui.invoke_next_page();
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 3
    }));
    // 等过进度防抖（350ms）再走退出收尾（⌘W / 红叉同一条路）
    std::thread::sleep(Duration::from_millis(600));
    app.shutdown();
    std::thread::sleep(Duration::from_millis(200));
    let during = snapshot(&db_path, &hash);
    assert_eq!(
        during, before,
        "无痕期间翻页与退出都不应改状态库（页 / 秒 / 次数 / 最近时间）"
    );

    // 关无痕 → 再翻一页 → 进度恢复写入
    let db_path_for_wait = db_path.clone();
    let hash_for_wait = hash.clone();
    ui.invoke_toggle_incognito();
    assert!(!ui.get_incognito());
    ui.invoke_next_page();
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 4
    }));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |_ui| {
            snapshot(&db_path_for_wait, &hash_for_wait).0 == 4
        }),
        "关掉无痕后进度应恢复写入（当前 {:?}）",
        snapshot(&db_path, &hash)
    );
}
