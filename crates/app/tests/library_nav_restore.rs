//! 导航栈跨重启恢复（`docs/05` LIB-38）集成测试：
//! `lastNavigationState` → 打开库恢复目录 / 选中 / 滚动 → 看门狗写回 → 目录被删时回退父目录。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::library::nav_stack::{NAV_STATE_KEY, NavEntry, NavState};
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

/// 跑一次事件循环把定时器（导航看门狗 1s）走满 `millis`。
fn settle(millis: u64) {
    let done = Rc::new(Cell::new(false));
    let flag = Rc::clone(&done);
    slint::Timer::single_shot(Duration::from_millis(millis), move || {
        flag.set(true);
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop().expect("事件循环");
    assert!(done.get(), "等待 {millis}ms 失败");
}

/// 造一个单页 CBZ。
fn write_cbz(path: &Path, red: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(40, 60, image::Rgba([red, 90, 60, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

fn write_snapshot(store: &LibraryStore, state: &NavState) {
    store
        .set_setting(NAV_STATE_KEY, &state.to_json().expect("导航快照应能序列化"))
        .expect("写导航快照");
}

fn read_snapshot(library_root: &Path) -> NavState {
    let raw = LibraryStore::open(library_root)
        .expect("打开库")
        .setting(NAV_STATE_KEY)
        .expect("读设置")
        .expect("应有导航快照");
    NavState::from_json(&raw).expect("快照应能解析")
}

#[test]
fn nav_state_restores_across_restart_and_remaps_removed_folder() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(library_root.join("系列/卷一")).expect("建目录");
    // 60 本保证网格真的能滚动（滚动位置才有可验证的恢复值）
    for index in 0..60u32 {
        write_cbz(
            &library_root.join(format!("系列/卷一/连载 {index:03}.cbz")),
            (index * 3) as u8,
        );
    }

    let (series_id, volume_id, comic_id) = {
        let store = LibraryStore::create(&library_root, "lib").expect("建库");
        scan_library(&store, ScanOptions::default()).expect("扫描");
        let folders = store.list_folders().expect("目录树");
        let series_id = folders
            .iter()
            .find(|folder| folder.name == "系列")
            .expect("系列目录")
            .id;
        let volume_id = folders
            .iter()
            .find(|folder| folder.name == "卷一")
            .expect("卷一目录")
            .id;
        let comic_id = store.list_comics(10).expect("列表")[0].id as i32;

        // 模拟上次退出时的快照：在「系列/卷一」里、选中第一本、滚到 240px
        let current = NavEntry {
            view_key: format!("folder:{volume_id}"),
            folder_path: "系列/卷一".to_string(),
            selected_id: comic_id,
            scroll_y: 240.0,
            ..Default::default()
        };
        let state = NavState {
            current,
            back: vec![NavEntry::default()],
            forward: Vec::new(),
        };
        write_snapshot(&store, &state);
        (series_id, volume_id, comic_id)
    };

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建书库窗口");
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
    let app = App::new(&ui, settings, data_root.clone());
    // start() 起导航看门狗（1s）；注册表为空时它只会写一条「还没有漫画库」状态
    app.start();
    app.open_from_finder(library_root.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(60), |ui| {
            ui.get_total_count() == 60 && ui.get_view_title() == "卷一"
        }),
        "打开库应恢复上次的目录（标题 {}, {} 部）",
        ui.get_view_title(),
        ui.get_total_count()
    );
    assert_eq!(ui.get_search_text(), "", "上次没有搜索词");
    assert_eq!(ui.get_selected_id(), comic_id, "选中项应恢复");
    assert!(ui.get_can_go_back(), "后退栈（view:all）应恢复");
    assert!(!ui.get_can_go_forward(), "上次没有前进历史，前进按钮应禁用");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            // 行模型重建完才落回滚动位置
            ui.get_grid_scroll_y() > 100.0
        }),
        "滚动位置应恢复（当前 {}）",
        ui.get_grid_scroll_y()
    );

    // 看门狗（1s）把「滚动后」的当前位置写回：`scrollY` 跟着变，1.6s 内至少跨过一个 tick
    ui.set_grid_scroll_y(55.0);
    settle(1600);
    let saved = read_snapshot(&library_root);
    assert_eq!(saved.current.view_key, format!("folder:{volume_id}"));
    assert!(
        (saved.current.scroll_y - 55.0).abs() < 1.0,
        "看门狗应写回新的滚动位置（当前 {}）",
        saved.current.scroll_y
    );
    assert_eq!(saved.back.len(), 1, "两层栈一起落盘");

    // 目录被删除 / 改名（docs/05 LIB-38 边界）：按保存的路径回到最近的可用父目录
    {
        let store = LibraryStore::open(&library_root).expect("打开库");
        let current = NavEntry {
            view_key: "folder:9999".to_string(),
            folder_path: "系列/已删除".to_string(),
            ..Default::default()
        };
        write_snapshot(
            &store,
            &NavState {
                current,
                back: Vec::new(),
                forward: Vec::new(),
            },
        );
    }
    app.open_from_finder(library_root.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(60), |ui| {
            ui.get_view_title() == "系列"
        }),
        "目录不存在时应回到最近的可用父目录（当前 {}）",
        ui.get_view_title()
    );
    assert!(
        ui.get_toast_text().contains("上次看的目录已不存在"),
        "回退应提示用户（当前 {}）",
        ui.get_toast_text()
    );
    // 回退后的状态由看门狗（1s）写回：等一个 tick 再读快照
    settle(1200);
    let remapped = read_snapshot(&library_root);
    assert_eq!(
        remapped.current.view_key,
        format!("folder:{series_id}"),
        "回退后的快照应指向父目录"
    );
}
