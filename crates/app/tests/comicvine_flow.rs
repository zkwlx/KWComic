//! Comic Vine 三步向导的端到端用例（LIB-24）：
//! 配置 Key → 选卷 → 期号自动匹配 → 应用（写元数据 + 下载自定义封面）。
//!
//! 网络用 mock 传输（`ComicVineTransport` 的替身，不发真请求）；数据目录与库都在 `tempfile` 里。
//! 覆盖 `crates/app/src/library/app/comicvine.rs` 的全部回调链路，断言最终落库的字段与封面。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use comic_library_core::comicvine::{ComicVineTransport, TransportResponse};
use comic_library_core::{LibraryError, LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::common::keychain::{ComicVineKeyStore, MemoryKeyStore};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, Model};

/// 等条件成立（或超时）：在真实事件循环里每 20ms 检查一次。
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
                if condition() {
                    satisfied.set(true);
                    slint::quit_event_loop().ok();
                } else if Instant::now() >= deadline {
                    slint::quit_event_loop().ok();
                }
            },
        );
    }
    slint::run_event_loop().ok();
    timer.stop();
    satisfied.get()
}

fn wait_until_ui(
    ui: &AppWindow,
    timeout: Duration,
    mut condition: impl FnMut(&AppWindow) -> bool + 'static,
) -> bool {
    let ui = ui.as_weak();
    wait_until(timeout, move || match ui.upgrade() {
        Some(ui) => condition(&ui),
        None => false,
    })
}

/// 造一本带 ComicInfo（series / number）的 CBZ。
fn write_cbz(path: &Path, series: &str, number: &str) {
    let file = std::fs::File::create(path).expect("创建 cbz");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("ComicInfo.xml", options).expect("条目");
    writer
        .write_all(
            format!("<ComicInfo><Series>{series}</Series><Number>{number}</Number></ComicInfo>")
                .as_bytes(),
        )
        .expect("元数据");
    for page in 1..=2 {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(8, 12, image::Rgba([30, 60, 90, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

/// mock Comic Vine：按 URL 返回录制的响应；封面 URL 回一张真 PNG。
#[derive(Default)]
struct MockComicVine {
    calls: Mutex<Vec<String>>,
}

impl MockComicVine {
    fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }
}

impl ComicVineTransport for MockComicVine {
    fn get(&self, url: &str) -> Result<TransportResponse, LibraryError> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(url.to_string());
        }
        if url.contains("/volumes/") {
            return Ok(TransportResponse {
                status: 200,
                body: r#"{"status_code":1,"error":"OK","results":[{
                    "id":4050,"name":"夜航西飞","start_year":2019,
                    "publisher":{"name":"幻冬舍"},"count_of_issues":2,
                    "description":"一部测试漫画",
                    "image":{"medium_url":"https://comicvine.example/cover/4050.jpg"}}]}"#
                    .as_bytes()
                    .to_vec(),
            });
        }
        if url.contains("/issues/") {
            return Ok(TransportResponse {
                status: 200,
                body: r#"{"status_code":1,"error":"OK","results":[
                {"id":9001,"issue_number":"1","name":"启航","cover_date":"2019-05-01",
                 "description":"第一卷","person_credits":[
                    {"name":"张三","role":"writer"},{"name":"李四","role":"writer"},
                    {"name":"王五","role":"penciller"}],
                 "image":{"medium_url":"https://comicvine.example/cover/9001.jpg"}},
                {"id":9002,"issue_number":"2","name":"风暴","cover_date":"2019-06-01",
                 "description":"第二卷","person_credits":[{"name":"张三","role":"writer"}],
                 "image":{"medium_url":"https://comicvine.example/cover/9002.jpg"}}]}"#
                    .as_bytes()
                    .to_vec(),
            });
        }
        if url.contains("/cover/") {
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(20, 30, image::Rgba([200, 120, 60, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码封面");
            return Ok(TransportResponse {
                status: 200,
                body: png,
            });
        }
        Err(LibraryError::Invalid(format!("mock 没有这个 URL: {url}")))
    }
}

#[test]
fn comicvine_wizard_writes_metadata_and_cover() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    write_cbz(&library_root.join("vol1.cbz"), "夜航西飞", "1");
    write_cbz(&library_root.join("vol2.cbz"), "夜航西飞", "2");
    {
        let store = LibraryStore::create(&library_root, "测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 2, "首扫应入库 2 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let transport = Arc::new(MockComicVine::default());
    let key_store = Arc::new(MemoryKeyStore::new());
    let _app = App::with_comicvine(
        &ui,
        settings,
        data_root.clone(),
        transport.clone(),
        key_store.clone(),
    );

    // 打开库（与库下拉菜单同一条链路）
    ui.invoke_switch_library(slint::SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| ui.get_total_count() == 2),
        "打开库后网格应有 2 部漫画"
    );

    // 目标漫画（第 1 期；先通过 UI 选中它，右键菜单的 id 由调用方给）
    let store = Arc::new(LibraryStore::open(&library_root).expect("打开库"));
    let comics = store.list_comics(0).expect("列表");
    let first = comics
        .iter()
        .find(|row| row.number == "1")
        .expect("应有第 1 期")
        .id;
    let first = first as i32;

    // ── ① 配置 Key：保存后自动做连通性测试（搜索卷）──
    ui.invoke_open_comicvine(first);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_show_comicvine()),
        "向导应打开"
    );
    assert_eq!(
        ui.get_comicvine_step(),
        "key",
        "首次没有 Key，应停在配置步骤"
    );
    assert_eq!(
        ui.get_comicvine_keyword(),
        "夜航西飞",
        "关键词应由 series 预填"
    );
    ui.invoke_comicvine_save_key(slint::SharedString::from("test-api-key"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_comicvine_step() == "volume" && ui.get_comicvine_volumes().row_count() == 1
        }),
        "保存 Key 后应搜到 1 卷"
    );

    // ── ② 选卷：拉期号并自动匹配 ──
    ui.invoke_comicvine_pick_volume(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_comicvine_step() == "issues" && ui.get_comicvine_matches().row_count() == 1
        }),
        "选卷后应进入期号匹配"
    );
    let row = ui
        .get_comicvine_matches()
        .row_data(0)
        .expect("匹配行应存在");
    assert_eq!(row.matched_index, 0, "第 1 期应精确匹配到期号 1");
    assert!(row.matched.contains("#1"), "匹配文案：{}", row.matched);

    // ── ③ 应用：写元数据 + 下载封面为自定义封面 ──
    let stamp_before = store
        .comic_row(first as i64)
        .expect("查询")
        .expect("这一本应还在")
        .cover_stamp;
    ui.invoke_comicvine_apply();
    assert!(
        wait_until(Duration::from_secs(30), {
            let store = Arc::clone(&store);
            let transport = Arc::clone(&transport);
            move || {
                // 元数据先写、封面后下载（各一次请求，间隔 1200 ms 节流）：两者都完成再断言
                let covered = transport
                    .calls()
                    .iter()
                    .any(|url| url.contains("/cover/9001.jpg"));
                // 请求发出 ≠ 封面已落库：等版本号真的递增（`set_custom_cover` 里递增）
                let written = store
                    .comic_row(first as i64)
                    .ok()
                    .flatten()
                    .is_some_and(|row| row.publisher == "幻冬舍" && row.cover_stamp > stamp_before);
                covered && written
            }
        }),
        "应用后应写入出版社并下载封面"
    );

    let row = store
        .comic_row(first as i64)
        .expect("查询")
        .expect("这一本应还在");
    assert_eq!(row.series, "夜航西飞", "系列来自卷名");
    assert_eq!(row.number, "1", "期号来自期号");
    assert_eq!(row.title, "启航", "标题来自期号标题");
    assert_eq!(row.publisher, "幻冬舍", "出版社来自卷");
    assert_eq!(row.year, Some(2019), "年份来自发行日期");
    assert_eq!(row.writer, "张三, 李四", "编剧按角色过滤后合并");
    assert!(
        row.cover_stamp > stamp_before,
        "应写入自定义封面（版本号递增）：{} → {}",
        stamp_before,
        row.cover_stamp
    );

    let calls = transport.calls();
    assert!(
        calls.iter().any(|url| url.contains("/cover/9001.jpg")),
        "应下载过封面：{calls:?}"
    );
    assert!(
        calls
            .iter()
            .all(|url| !url.contains("api_key=") || url.contains("test-api-key")),
        "所有请求都应带当前 Key"
    );
    // 凭据进了 KeyStore（生产 = Keychain），设置文件里不留明文
    assert_eq!(key_store.load().as_deref(), Some("test-api-key"));
    let settings = Settings::load(AppScope::Library, &data_root);
    assert!(
        settings.value().comic_vine_api_key.is_empty(),
        "明文 API Key 不应留在设置文件里"
    );
}
