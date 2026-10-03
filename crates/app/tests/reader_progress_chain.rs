//! 深度正确性第二条链路：**阅读器打开 → 翻页 → 进度回写 → 书库对账 → 统计**。
//!
//! 为什么单独测这条：它跨了四个「家」——阅读器会话（内存）→ 阅读器状态库（`reader-state.db`，
//! 按内容哈希）→ 书库对账（`sync_from_reader_state`，按 hash 合并）→ 统计面板（只读聚合）。
//! 单元测试各自只覆盖一段，段间的口径（页码取大、已读取或、账本取大、`has_been_opened`）只有
//! 端到端跑一遍才能确认没接错；顺带用 fd / RSS 探针确认整条链路不留句柄。

// 测试代码允许 panic/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_reader_core::{ReaderStateStore, SessionManager};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{ReaderWindow, reader::app::App};
use slint::ComponentHandle;

/// 漫画页数（够翻到中间页，验证「取更靠后的页码」）。
const PAGES: u32 = 5;
/// 读到第几页。
const READ_TO: u32 = 3;

/// 造一个含 `pages` 页的 CBZ。
fn write_cbz(path: &Path, pages: u32) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("ComicInfo.xml", options).expect("条目");
    writer
        .write_all("<ComicInfo><Series>链路</Series><Number>1</Number></ComicInfo>".as_bytes())
        .expect("元数据");
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(120, 180, image::Rgba([(page * 40) as u8, 90, 60, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
    }
    writer.finish().expect("收尾");
}

/// 等条件成立（或超时）：反复重进事件循环，避免被别处残留的 `quit_event_loop()` 提前打断。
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

/// 当前进程打开的 fd 数。
fn open_fds() -> usize {
    std::fs::read_dir("/dev/fd")
        .map(|entries| entries.count())
        .unwrap_or(0)
}

/// 当前进程常驻内存（KB）。
fn rss_kb() -> u64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

#[test]
fn reader_progress_reaches_library_stats_and_leaves_no_handles() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let library_root = temp.path().join("lib");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    let comic = library_root.join("链路 001.cbz");
    write_cbz(&comic, PAGES);

    // ── 书库侧：建库 + 首扫 ──
    let store = LibraryStore::create(&library_root, "链路库").expect("建库");
    let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
    assert_eq!(summary.added, 1, "样本应入库 1 本");
    let comic_id = store.list_comics(10).expect("列表")[0].id;
    let hash: String = store
        .connection()
        .expect("连接")
        .query_row(
            "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
            [comic_id],
            |row| row.get(0),
        )
        .expect("哈希");

    let fds_before = open_fds();
    let rss_before = rss_kb();

    // ── 阅读器侧：打开 → 翻到第 3 页 → 退出时冲刷进度与账本 ──
    let state_db = comic_core::paths::reader_state_db_path(&data_root);
    let reader_store = ReaderStateStore::open(&state_db).expect("阅读器状态库");
    let manager = Arc::new(SessionManager::new(Arc::new(reader_store)));
    let settings = Settings::load(AppScope::Reader, &data_root);
    let ui = ReaderWindow::new().expect("创建阅读器窗口");
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
    let app = App::new(&ui, manager, data_root.clone(), cache_root, settings);

    app.open_external_path(comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_page_count()
            == PAGES as i32),
        "打开后应有 {PAGES} 页，实际 {}",
        ui.get_page_count()
    );
    ui.invoke_goto_page(READ_TO as i32);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_page_index() == READ_TO as i32
        }),
        "应翻到第 {READ_TO} 页"
    );
    // 退出前冲刷：进度 + 阅读账本（同步写，不依赖 350ms 防抖）
    app.shutdown();

    // 阅读器状态库里应有这本、页码是 3、账本记了一次打开
    let reader_state = ReaderStateStore::open(&state_db).expect("重开状态库");
    let recent = reader_state.recent(5).expect("最近列表");
    assert_eq!(recent.len(), 1, "应有一条最近记录");
    assert_eq!(recent[0].hash, hash, "状态库按内容哈希索引");
    assert_eq!(
        recent[0].current_page, READ_TO,
        "退出前应把当前页写进状态库"
    );
    let ledger = reader_state.reading_totals(&hash).expect("账本");
    assert!(
        ledger.is_some_and(|(_, opens)| opens >= 1),
        "打开过一次，账本应记 ≥1 次：{ledger:?}"
    );

    // ── 书库对账：进度 / 已打开 / 账本并进库 ──
    let updated = store.sync_from_reader_state(&state_db, None).expect("对账");
    assert_eq!(updated, 1, "应对账到 1 本");
    let state = store.reading_state(comic_id).expect("阅读状态");
    assert_eq!(state.current_page, READ_TO, "页码应取阅读器里的进度");
    assert!(!state.read, "没读到最后一页不该算已读");

    // ── 统计：状态与账本都要反映出来 ──
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("时间")
        .as_secs() as i64;
    let stats = store.stats(now, 8 * 3_600).expect("统计");
    assert_eq!(stats.unread, 0, "打开过就不该算未读");
    assert_eq!(stats.in_progress, 1, "翻到中间页 → 在读");
    assert_eq!(stats.read, 0);
    assert_eq!(stats.top_by_open_count.len(), 1, "打开次数榜应有一条");
    assert!(stats.top_by_open_count[0].open_count >= 1);
    assert_eq!(
        stats.recent_days.last().expect("最后一格").count,
        1,
        "「最近 30 天」应把这次打开算在本地今天"
    );

    // ── 资源探针 ──
    let fds_after = open_fds();
    let rss_after = rss_kb();
    println!("链路探针：fd {fds_before} → {fds_after} · RSS {rss_before} → {rss_after} KB");
    assert!(
        fds_after <= fds_before + 16,
        "链路跑完应释放归档句柄：fd {fds_before} → {fds_after}"
    );
}
