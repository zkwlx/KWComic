//! 阅读器应用集成测试（`docs/12` P3-1）：无头后端 + 真实会话/渲染池 + 临时漫画。
//!
//! 单独一个测试二进制（测试后端每进程只能初始化一次）：打开 CBZ → 页数 → 翻页 → 状态库落进度。
//! 数据目录、状态库与磁盘缓存目录全部注入 `tempfile`，不碰真实 `HOME`。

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

/// 等条件成立（或超时）：真实事件循环里每 20ms 检查一次。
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
    slint::run_event_loop().expect("事件循环");
    timer.stop();
    satisfied.get()
}

/// 造一个含 `pages` 页的 CBZ（每页一个小 PNG）。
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

#[test]
fn reader_flow_smoke() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    let comic = temp.path().join("测试 003.cbz");
    write_cbz(&comic, 3);

    let store = ReaderStateStore::open(comic_core::paths::reader_state_db_path(&data_root))
        .expect("状态库");
    let manager = Arc::new(SessionManager::new(Arc::new(store)));
    let settings = Settings::load(AppScope::Reader, &data_root);

    let ui = ReaderWindow::new().expect("创建阅读器窗口");
    let app = App::new(
        &ui,
        manager,
        data_root.clone(),
        cache_root.clone(),
        settings,
    );

    // ── 打开漫画：页数来自会话（后台线程读 CBZ）──
    app.open_external_path(comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_page_count() == 3),
        "打开后应有 3 页，实际 {}",
        ui.get_page_count()
    );
    assert_eq!(ui.get_page_index(), 1, "打开后停在第 1 页");
    assert!(
        cache_root.join("reader/rgba/page-cache.db").is_file(),
        "磁盘缓存应建在注入的目录里"
    );

    // ── 切单页模式（默认是双页：第 2/3 页会拼成一屏）──
    ui.invoke_set_mode(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_mode_index() == 0),
        "应切到单页模式"
    );

    // ── 翻页：next-page 回调 → 页码推进（渲染在后台，页码先动）──
    ui.invoke_next_page();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_page_index() == 2),
        "按「下一页」后应停在第 2 页，实际 {}",
        ui.get_page_index()
    );
    ui.invoke_next_page();
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 3
    }));
    ui.invoke_next_page();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_page_index() == 3),
        "末页再按下一页应停在 3（不越界）"
    );

    // ── 进度落库：页码变化后 350ms 防抖写入状态库 ──
    let state_db = comic_core::paths::reader_state_db_path(&data_root);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut persisted_page = 0;
    while Instant::now() < deadline {
        let store = ReaderStateStore::open(&state_db).expect("状态库");
        let rows = store.recent(5).expect("最近列表");
        persisted_page = rows.first().map(|row| row.current_page).unwrap_or(0);
        if persisted_page == 3 {
            break;
        }
        // 让出事件循环，等防抖定时器跑完
        let timer = slint::Timer::default();
        let done = Rc::new(Cell::new(false));
        {
            let done = Rc::clone(&done);
            timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(50),
                move || {
                    done.set(true);
                    let _ = slint::quit_event_loop();
                },
            );
        }
        slint::run_event_loop().expect("事件循环");
    }
    assert_eq!(persisted_page, 3, "翻到第 3 页后应写进阅读状态库");
}
