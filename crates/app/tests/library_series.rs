//! 系列详情页头部（`docs/17` #2）集成测试：卷数 / 已读进度 / 缺卷提示 / 封面墙 / 切走隐藏。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, Model, SharedString};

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

/// 造一册带 ComicInfo 的 CBZ：`Series = 连载`、`Number = 00X`、`Count = total`。
fn write_volume(path: &Path, number: u32, total: Option<u32>, red: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("ComicInfo.xml", options).expect("写条目");
    let count = total
        .map(|total| format!("<Count>{total}</Count>"))
        .unwrap_or_default();
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <ComicInfo><Series>连载</Series><Number>{number:03}</Number>{count}\
         <Title>连载 第 {number} 期</Title></ComicInfo>"
    );
    writer.write_all(xml.as_bytes()).expect("写 ComicInfo");
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(60, 84, image::Rgba([red, 110, 70, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

#[test]
fn series_header_shows_progress_missing_and_cover_wall() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    // 4 卷在库，ComicInfo 标注共 6 卷 → 缺 2；最后一卷标成已读
    for number in 1..=4u32 {
        write_volume(
            &library_root.join(format!("连载 {number:03}.cbz")),
            number,
            Some(6),
            (number * 50) as u8,
        );
    }
    {
        let store = LibraryStore::create(&library_root, "lib").expect("建库");
        scan_library(&store, ScanOptions::default()).expect("扫描");
        let comics = store.list_comics(10).expect("列表");
        assert_eq!(comics.len(), 4, "夹具应有 4 卷");
        let last = comics.last().expect("最后一卷");
        store.set_read(last.id, true).expect("标已读");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建书库窗口");
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
    let app = App::new(&ui, settings, data_root.clone());
    app.open_from_finder(library_root.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_total_count() == 4
        }),
        "打开库后网格应有 4 卷（当前 {}）",
        ui.get_total_count()
    );
    assert!(!ui.get_show_series_header(), "全库视图不该有系列头部");

    // 侧栏点「连载」系列 → 头部出现：4 卷、已读 1、缺 2、封面墙 4 格
    ui.invoke_select_item(SharedString::from("series:连载"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_show_series_header() && ui.get_total_count() == 4
        }),
        "选中系列后应显示头部（当前头部 {}，{} 部）",
        ui.get_show_series_header(),
        ui.get_total_count()
    );
    assert_eq!(ui.get_series_header_name(), "连载");
    assert_eq!(ui.get_series_header_summary(), "4 卷 · 已读 1 卷");
    assert!((ui.get_series_header_progress() - 0.25).abs() < 0.01);
    assert_eq!(
        ui.get_series_header_missing(),
        "缺 2 卷（ComicInfo 标注共 6 卷）"
    );
    assert_eq!(ui.get_series_covers().row_count(), 4, "封面墙应列出 4 卷");
    // 封面异步解码：应陆续就绪（同一份卡片封面缓存，网格也在请求）
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            let covers = ui.get_series_covers();
            (0..covers.row_count())
                .filter_map(|index| covers.row_data(index))
                .all(|item| item.status == 1)
        }),
        "封面墙应全部解码完成"
    );

    // 切回「全部漫画」：头部隐藏
    ui.invoke_select_item(SharedString::from("view:all"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            !ui.get_show_series_header() && ui.get_total_count() == 4
        }),
        "切走系列后头部应隐藏"
    );
}
