//! 书库交互回归（2026-10-03 用户反馈）：
//! ① 右栏评分与网格不同步（信息面板刷新读到旧的查询缓存）；
//! ② 搜索应从整个库找，而不是只查当前目录；
//! ③ 搜索时左栏目录只列命中结果（含祖先链），清空搜索回到搜索前的视图；
//! ④ 清空搜索按钮 / Esc 走同一条 `clear-search` 链路。
//!
//! 为什么单独一个测试文件：Slint 测试后端每个进程只能初始化一次（装全局 platform），
//! 文件级隔离 = 进程级隔离，不和 `library_flow` / `library_scroll` 抢事件循环。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, Model, PhysicalSize, SharedString};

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

fn wait_until_ui(
    ui: &AppWindow,
    timeout: Duration,
    condition: impl Fn(&AppWindow) -> bool + 'static,
) -> bool {
    let ui = ui.clone_strong();
    wait_until(timeout, move || condition(&ui))
}

/// 跑一小段事件循环（让点击 / 防抖的异步结果落地）。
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

/// 在窗口逻辑坐标 (x, y) 合成一次左键点击。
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

/// 在窗口逻辑坐标 (x, y) 合成一次右键点击（书库卡片的右键走 PointerPressed）。
fn right_click_at(ui: &AppWindow, x: f32, y: f32) {
    let window = ui.window();
    let position = slint::LogicalPosition::new(x, y);
    window.dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
    window.dispatch_event(slint::platform::WindowEvent::PointerPressed {
        position,
        button: slint::platform::PointerEventButton::Right,
    });
    window.dispatch_event(slint::platform::WindowEvent::PointerReleased {
        position,
        button: slint::platform::PointerEventButton::Right,
    });
}

/// 网格卡片模型里的选中标记（界面画选中效果读的就是它）。
fn card_selected(ui: &AppWindow, comic_id: i32) -> bool {
    let cards = ui.get_comics();
    (0..cards.row_count())
        .filter_map(|index| cards.row_data(index))
        .any(|card| card.id == comic_id && card.selected)
}

/// 写一个只有一页的 CBZ（写完立即可读，供扫描入库）。
///
/// 页面用 800×1200（不是别处那种 8×12 的点阵）：封面解码**不放大**小图，
/// 要验证「详情大图 512×768 / 卡片小图 256×384」的差别，源图必须够大。
fn write_cbz(path: &Path, red: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(800, 1200, image::Rgba([red, 90, 40, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

/// 侧栏里某个目录行的 id（kind = 2 是目录）。
fn folder_id(ui: &AppWindow, label: &str) -> i64 {
    let items = ui.get_sidebar_rows();
    (0..items.row_count())
        .filter_map(|index| items.row_data(index))
        .find(|item| item.kind == 2 && item.label == label)
        .map(|item| item.id as i64)
        .unwrap_or(0)
}

/// 侧栏里目录分区的标签与计数（搜索时应只剩命中目录）。
fn folder_rows(ui: &AppWindow) -> Vec<(String, String)> {
    let items = ui.get_sidebar_rows();
    (0..items.row_count())
        .filter_map(|index| items.row_data(index))
        .filter(|item| item.kind == 2)
        .map(|item| (item.label.to_string(), item.count_text.to_string()))
        .collect()
}

/// 网格里指定 id 的卡片评分。
fn card_rating(ui: &AppWindow, comic_id: i32) -> Option<f32> {
    let comics = ui.get_comics();
    (0..comics.row_count())
        .filter_map(|index| comics.row_data(index))
        .find(|card| card.id == comic_id)
        .map(|card| card.rating)
}

#[test]
fn library_interactions_smoke() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(library_root.join("系列 A")).expect("建目录 A");
    std::fs::create_dir_all(library_root.join("系列 B")).expect("建目录 B");
    write_cbz(&library_root.join("系列 A").join("夜航西飞 001.cbz"), 10);
    write_cbz(&library_root.join("系列 A").join("夜航西飞 002.cbz"), 20);
    write_cbz(&library_root.join("系列 B").join("城市之光 001.cbz"), 30);
    write_cbz(&library_root.join("根目录漫画 001.cbz"), 40);
    {
        let store = LibraryStore::create(&library_root, "测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 4, "首扫应入库 4 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    // 固定窗口尺寸：搜索框 ✕ 的坐标按 1280px 宽布局（与截图基线同一档）
    ui.window().set_size(PhysicalSize::new(1280, 860));
    let _app = App::new(&ui, settings, data_root.clone());

    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), |ui| ui.get_total_count() == 4),
        "打开库后网格应有 4 部漫画，实际 {}",
        ui.get_total_count()
    );

    // ── 1. 评分同步：右栏点星后，卡片 subtitle 与信息面板必须是同一个值 ──
    let first_id = {
        let comics = ui.get_comics();
        (0..comics.row_count())
            .filter_map(|index| comics.row_data(index))
            .map(|card| card.id)
            .find(|id| *id > 0)
            .expect("网格里应有卡片")
    };
    ui.invoke_select_comic(first_id);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_has_selection() && ui.get_detail().id == first_id
        }),
        "选中漫画后信息面板应有内容"
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            card_selected(ui, first_id)
        }),
        "选中要把卡片模型里的 selected 打开（此前程序化选中只更新信息面板，卡片没有任何选中效果）"
    );
    // 封面尺寸适配（用户 2026-10-03）：详情栏要**大图**（512×768 预算），
    // 网格卡片用**按卡片宽度量化的档位**（2026-10-04 起跟着缩略图滑块走）——
    // 不能把卡片封面直接放大给详情栏（会糊）。
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui
            .get_detail()
            .cover
            .size()
            .width
            >= 512),
        "详情栏应拿到 512×768 预算的大封面，实际 {:?}",
        ui.get_detail().cover.size()
    );
    // 卡片封面的档位：按「实际卡片宽度 × 屏幕像素比」量化到 192/256/320/384/512，
    // 且**不小于**卡片需要的物理像素（不然 Retina 下会糊）
    let presets = [192u32, 256, 320, 384, 512];
    let card_width = ui.get_card_width();
    let scale = ui.window().scale_factor();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            let comics = ui.get_comics();
            (0..comics.row_count())
                .filter_map(|index| comics.row_data(index))
                .find(|card| card.id == first_id)
                .is_some_and(|card| {
                    let width = card.cover.size().width;
                    presets.contains(&width) && (width as f32) + 0.5 >= card_width * scale
                })
        }),
        "卡片封面应是量化档位且覆盖卡片像素（卡片宽 {card_width}、像素比 {scale}），实际 {:?}",
        ui.get_comics().row_data(0).map(|card| card.cover.size())
    );
    ui.invoke_set_rating(first_id, 4.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            card_rating(ui, first_id) == Some(4.0) && ui.get_detail().rating == 4.0
        }),
        "右栏评分后网格与信息面板都要变成 4（网格 {} / 面板 {}）",
        card_rating(&ui, first_id).unwrap_or(-1.0),
        ui.get_detail().rating
    );
    // 再点同一颗星 = 取消评分，两边都要归零
    ui.invoke_set_rating(first_id, 4.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            card_rating(ui, first_id) == Some(0.0) && ui.get_detail().rating == 0.0
        }),
        "再点同一颗星应取消评分并同步到网格（网格 {} / 面板 {}）",
        card_rating(&ui, first_id).unwrap_or(-1.0),
        ui.get_detail().rating
    );

    // ── 2. 搜索从全库找：当前在「系列 A」目录里搜「城市」，命中必须在系列 B ──
    let series_a = folder_id(&ui, "系列 A");
    assert!(series_a > 0, "侧栏应有「系列 A」目录");
    ui.invoke_select_item(SharedString::from(format!("folder:{series_a}")));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 2),
        "进入系列 A 后应只看到 2 部，实际 {}",
        ui.get_total_count()
    );
    ui.invoke_search_changed(SharedString::from("城市"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 1),
        "搜索应从全库找（系列 B 的「城市之光」），实际 {}",
        ui.get_total_count()
    );
    assert!(
        ui.get_view_title().contains("搜索"),
        "全库搜索时标题应提示搜索态，实际「{}」",
        ui.get_view_title()
    );
    // 左栏目录只列命中目录：系列 B 在、系列 A 不在，且「全部目录」给出命中总数
    let rows = folder_rows(&ui);
    assert!(
        rows.iter()
            .any(|(label, count)| label == "系列 B" && count == "1 部"),
        "搜索时左栏应只剩命中目录「系列 B」且计数为 1 部，实际 {rows:?}"
    );
    assert!(
        !rows.iter().any(|(label, _)| label == "系列 A"),
        "搜索时未命中的目录不应出现，实际 {rows:?}"
    );
    assert_eq!(
        rows.first()
            .map(|(label, count)| (label.as_str(), count.as_str())),
        Some(("全部目录", "1 部")),
        "「全部目录」行应显示命中总数，实际 {rows:?}"
    );

    // ── 3. 清空搜索：回到搜索前的目录视图（系列 A / 2 部），左栏目录恢复完整 ──
    ui.invoke_clear_search();
    assert_eq!(ui.get_search_text(), "", "清空搜索要同步清掉输入框");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 2),
        "清空搜索后应回到系列 A 的 2 部，实际 {}",
        ui.get_total_count()
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            let rows = folder_rows(ui);
            rows.iter().any(|(label, _)| label == "系列 A")
                && rows.iter().any(|(label, _)| label == "系列 B")
        }),
        "清空搜索后左栏目录应恢复完整"
    );

    // ── 4. 信息面板元数据默认收起（用户点击才展开）──
    assert!(
        !ui.get_inspector_metadata_expanded(),
        "信息面板的元数据分区默认应收起"
    );

    // ── 5. 搜索框 ✕：点一下清空输入并回到搜索前的视图 ──
    ui.set_search_text(SharedString::from("城市"));
    ui.invoke_search_changed(SharedString::from("城市"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 1),
        "搜「城市」应命中 1 部（全库），实际 {}",
        ui.get_total_count()
    );
    settle(150);
    // ✕ 在搜索框右缘（自绘 SearchField：右侧 16px 圆形按钮；1280px 宽 + 工具栏多了
    // 「后退 / 前进」两个按钮后，中心约 x=645）
    click_at(&ui, 645.0, 66.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_search_text().is_empty() && ui.get_total_count() == 2
        }),
        "点 ✕ 应清空搜索并回到系列 A 的 2 部（text=「{}」 count={}）",
        ui.get_search_text(),
        ui.get_total_count()
    );

    // ── 6. 右键也要把被点的漫画选中（用户 2026-10-03：右键后卡片没有任何选中效果）──
    let second_id = {
        let comics = ui.get_comics();
        (0..comics.row_count())
            .filter_map(|index| comics.row_data(index))
            .map(|card| card.id)
            .filter(|id| *id > 0 && *id != first_id)
            .nth(1)
            .expect("网格里应有第二部漫画")
    };
    // 第二张卡片的封面中心：侧栏 236 + 内容内边距 16 + 卡宽 + 卡间距 + 半张卡
    let card_width = ui.get_card_width();
    let click_x = 236.0 + 16.0 + card_width + 14.0 + card_width / 2.0;
    assert_ne!(
        ui.get_selected_id(),
        second_id,
        "前置条件：右键前这一部不能已经是选中项，否则断言无意义"
    );
    right_click_at(&ui, click_x, 240.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_has_selection()
                && ui.get_selected_id() == second_id
                && card_selected(ui, second_id)
        }),
        "右键应把被点的这一部选中（selected_id={} detail={}）",
        ui.get_selected_id(),
        ui.get_detail().id
    );
    assert!(ui.get_show_context_menu(), "右键应同时弹出上下文菜单");

    // ── 6b. 标签 / 阅读列表小节默认折叠（用户 2026-10-13：右键菜单太长、要滚很久）──
    // 建一个标签让这一小节出现；先关掉菜单，否则右键会被菜单的浮层吃掉
    LibraryStore::open(&library_root)
        .expect("打开库")
        .create_label("待重读", None)
        .expect("建标签");
    ui.set_show_context_menu(false);
    settle(100);
    right_click_at(&ui, click_x, 240.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_show_context_menu()
                && ui.get_context_labels().row_count() == 1
                && !ui.get_context_taxo_summary().is_empty()
        }),
        "重新右键后应刷新归属模型与折叠行摘要，实际 summary=「{}」",
        ui.get_context_taxo_summary()
    );
    assert!(
        !ui.get_taxo_section_expanded(),
        "标签 / 阅读列表小节默认应是折叠的（菜单默认保持短）"
    );
    assert!(
        ui.get_context_taxo_summary().contains("已选 0 / 共 1"),
        "折叠行摘要应给出「已选 / 共」，实际「{}」",
        ui.get_context_taxo_summary()
    );
    // 展开后勾一个：摘要更新、菜单保持打开（可以连续勾选多个）
    let label_item = ui.get_context_labels().row_data(0).expect("标签项");
    ui.set_taxo_section_expanded(true);
    ui.invoke_toggle_taxonomy(label_item.kind, label_item.id);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_context_taxo_summary().contains("已选 1 / 共 1") && ui.get_show_context_menu()
        }),
        "勾选后摘要应更新为「已选 1 / 共 1」且菜单保持打开，实际「{}」",
        ui.get_context_taxo_summary()
    );
    // 重新打开菜单：回到折叠态
    ui.set_show_context_menu(false);
    settle(100);
    right_click_at(&ui, click_x, 240.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_show_context_menu() && !ui.get_taxo_section_expanded()
        }),
        "重新打开右键菜单应回到折叠态"
    );
    ui.set_show_context_menu(false);
    settle(100);

    // ── 7. 列表模式（用户 2026-10-04 选定「右侧预览」方案）──
    // 回到「全部漫画」，让列表顺序确定（4 部，按文件名）
    ui.invoke_select_item(SharedString::from("folder:all"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 4),
        "切回全部漫画后应有 4 部"
    );
    ui.set_view_mode(1);
    settle(150);
    assert_eq!(ui.get_view_mode(), 1, "应切到列表视图");

    // 点第一行（列表在工具栏 52 + 面包屑 32 + 表头 26 之后；基线 library-list 实测首行中心 y=165）
    click_at(&ui, 500.0, 165.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_has_selection() && ui.get_selected_index() == 0
        }),
        "点列表第一行应选中它（selected_id={} index={}）",
        ui.get_selected_id(),
        ui.get_selected_index()
    );

    // ↑↓ / Home / End：选中项跟着移动，且 selected-index 同步（列表据此把行滚进视口）
    ui.invoke_list_key_nav(SharedString::from("down"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_selected_index() == 1
        }),
        "↓ 应把选中移到第二行（index={}）",
        ui.get_selected_index()
    );
    let second_list_id = ui.get_selected_id();
    ui.invoke_list_key_nav(SharedString::from("end"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_selected_index() == ui.get_total_count() - 1
        }),
        "End 应选中最后一行（index={}）",
        ui.get_selected_index()
    );
    ui.invoke_list_key_nav(SharedString::from("home"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_selected_index() == 0 && ui.get_selected_id() != second_list_id
        }),
        "Home 应回到第一行"
    );

    // 表头排序：点「评分」列（列宽 84/62/66/52：评分列的 x 区间约 754–816，表头中心 y=135）
    // → 走同一条 sort-changed（工具栏排序下拉的标签也要跟着变）
    click_at(&ui, 770.0, 135.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_sort_index() == 7),
        "列表表头点「评分」应把排序键切到评分（sort-index={}）",
        ui.get_sort_index()
    );
    ui.invoke_sort_changed(0);
    settle(120);
    ui.set_view_mode(0);
    settle(120);

    // ── 8. 缩略图大小滑块（用户 2026-10-04）──
    let width_before = ui.get_card_width();
    ui.set_show_thumb_size_menu(true);
    settle(120);
    ui.invoke_set_card_target_width(260.0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_card_width() > width_before + 20.0
        }),
        "调大缩略图后卡片宽度应变大（{width_before} → {}）",
        ui.get_card_width()
    );
    let generation_before = ui.get_cover_generation();
    ui.invoke_refresh_card_covers();
    assert!(
        ui.get_cover_generation() > generation_before,
        "松手后封面代际应 +1（屏幕上的卡片按新档重新请求封面）"
    );
    ui.set_show_thumb_size_menu(false);
    // 落盘：同一份 data_root 重新读设置应拿到新值
    let reloaded = Settings::load(AppScope::Library, &data_root);
    assert!(
        (reloaded.value().library_card_target_width - 260.0).abs() < 0.01,
        "缩略图大小应落盘，实际 {}",
        reloaded.value().library_card_target_width
    );
    ui.invoke_set_card_target_width(150.0);
    settle(120);

    // ── 9. macOS 习惯：⌘ 点击切换、⇧ 点击选范围（用户 2026-10-04 反馈）──
    // 修饰键本身由 AppKit 的当前事件读取（`common::pointer_modifiers`，因为 Slint 1.18 的
    // 指针事件在 macOS 上不一定带修饰键）；测试后端合成不了「修饰键 + 点击」，
    // 所以这里直接带 flags 走同一条 Rust 选择链路，验证选择语义。
    // 用数组（Copy）：下面几个闭包各自按值捕获，避免 Vec 被第一个闭包 move 走
    let ids: [i32; 3] = {
        let comics = ui.get_comics();
        let all: Vec<i32> = (0..comics.row_count())
            .filter_map(|index| comics.row_data(index))
            .map(|card| card.id)
            .filter(|id| *id > 0)
            .collect();
        assert!(all.len() >= 3, "前置条件：当前视图里至少 3 部漫画");
        [all[0], all[1], all[2]]
    };
    ui.invoke_select_comic_with(ids[0], false, false);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_selected_count() == 1 && card_selected(ui, ids[0])
        }),
        "普通点击应单选"
    );
    ui.invoke_select_comic_with(ids[1], true, false);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_selected_count() == 2 && card_selected(ui, ids[0]) && card_selected(ui, ids[1])
        }),
        "⌘ 点击应把这一部加入选择（此时已选 {}）",
        ui.get_selected_count()
    );
    ui.invoke_select_comic_with(ids[1], true, false);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_selected_count() == 1 && !card_selected(ui, ids[1])
        }),
        "⌘ 再点同一部应把它移出选择"
    );
    ui.invoke_select_comic_with(ids[2], false, true);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_selected_count() == 2
                && !card_selected(ui, ids[0])
                && card_selected(ui, ids[1])
                && card_selected(ui, ids[2])
        }),
        "⇧ 点击应从锚点（上一次点击项）选到这一部"
    );
    ui.invoke_select_comic_with(ids[0], false, false);
    settle(120);

    // ── 4. 「继续阅读」横幅（LIB-17 / On Deck）──
    // 造一本 3 页的漫画（其余 fixture 只有 1 页：读到最后一页会自动算「已读」，进不了横幅）
    write_cbz_pages(&library_root.join("继续阅读 001.cbz"), 3);
    ui.invoke_scan_library();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_total_count() == 5),
        "扫描后应有 5 部"
    );
    let on_deck_id = {
        let store = LibraryStore::open(&library_root).expect("打开库");
        let comics = store.list_comics(0).expect("列表");
        let id = comics
            .iter()
            .find(|row| row.file_name == "继续阅读 001.cbz")
            .expect("新漫画应入库")
            .id;
        // 模拟「阅读器读到第 2 页后关掉书库」：直接写进度，然后重新打开库
        store.set_progress(id, 2, false).expect("写进度");
        id
    };
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_on_deck_visible() && ui.get_on_deck().row_count() == 1
        }),
        "重新打开库后，横幅应列出这一部（实际 {} 条）",
        ui.get_on_deck().row_count()
    );
    let entry = ui.get_on_deck().row_data(0).expect("横幅条目");
    assert_eq!(entry.id, on_deck_id as i32, "横幅应指向在读的那一部");
    assert!(
        entry.progress_text.contains("第 2 / 3 页"),
        "横幅应显示进度：{}",
        entry.progress_text
    );
    assert!(
        (entry.progress - 2.0 / 3.0).abs() < 0.01,
        "进度条长度应约 2/3"
    );

    // × 关闭：模型清空 + 状态写进库内设置（每库独立）
    ui.invoke_hide_on_deck();
    settle(120);
    assert_eq!(ui.get_on_deck().row_count(), 0, "关闭后横幅应清空");
    assert!(!ui.get_on_deck_visible(), "关闭后开关应为假");
    {
        let store = LibraryStore::open(&library_root).expect("打开库");
        assert_eq!(
            store
                .setting("continueReadingHidden")
                .expect("读设置")
                .as_deref(),
            Some("1"),
            "关闭状态应落库"
        );
    }

    // 「显示 → 继续阅读横幅」再打开：状态复位 + 条目回来
    ui.invoke_toggle_on_deck();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_on_deck_visible() && ui.get_on_deck().row_count() == 1
        }),
        "菜单再打开后横幅应恢复"
    );
    {
        let store = LibraryStore::open(&library_root).expect("打开库");
        assert_eq!(
            store
                .setting("continueReadingHidden")
                .expect("读设置")
                .as_deref(),
            Some("0"),
            "重新打开应写回 0"
        );
    }

    // ── 5. 智能列表（保存的搜索，docs/17 #4）──
    // 输入查询 → 保存 → 侧栏出现条目 → 点条目回到这个筛选 → 删除后消失
    // 真实界面里搜索框的 LineEdit 会先把文本写进 `search-text` 再回调；测试里两个都写
    ui.set_search_text(SharedString::from("rating>=4"));
    ui.invoke_search_changed(SharedString::from("rating>=4"));
    ui.invoke_open_smart_lists();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_show_smart_lists()),
        "智能列表对话框应打开"
    );
    ui.set_smart_list_name(SharedString::from("高分"));
    ui.invoke_save_smart_list(SharedString::from("高分"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_smart_list_rows().row_count() == 1
        }),
        "保存后应有一条智能列表"
    );
    let saved = ui.get_smart_list_rows().row_data(0).expect("智能列表行");
    assert_eq!(saved.name, "高分");
    assert_eq!(saved.query, "rating>=4");
    assert!(
        sidebar_has_smart(&ui, "高分"),
        "侧栏应出现「智能列表」分区条目"
    );
    ui.invoke_close_smart_lists();
    settle(80);

    // 点侧栏条目：查询回填搜索框，标题变成智能列表名
    ui.invoke_search_changed(SharedString::default());
    settle(120);
    ui.invoke_select_item(SharedString::from("smart:高分"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_view_title() == "高分" && ui.get_search_text() == "rating>=4"
        }),
        "点智能列表应回到保存的筛选（标题 {}，搜索 {}）",
        ui.get_view_title(),
        ui.get_search_text()
    );

    // 删除：对话框里的「删除」按钮 + 侧栏条目一起消失
    ui.invoke_open_smart_lists();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_show_smart_lists() && ui.get_smart_list_rows().row_count() == 1
        }),
        "重新打开对话框应列出这条智能列表"
    );
    ui.invoke_delete_smart_list(SharedString::from("高分"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_smart_list_rows().row_count() == 0 && !sidebar_has_smart(ui, "高分")
        }),
        "删除后对话框与侧栏都不应再有这条"
    );
    ui.invoke_close_smart_lists();
    settle(80);

    // ── 6. 系列分区（docs/17 #2）：文件名给了系列，点系列 = 只看这个系列的卷 ──
    assert!(
        sidebar_has_series(&ui, "夜航西飞"),
        "侧栏应有「系列」分区条目（文件名启发式给了 series）"
    );
    ui.invoke_select_item(SharedString::from("series:夜航西飞"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_view_title() == "夜航西飞"
                && ui.get_search_text() == "series:\"夜航西飞\""
                && ui.get_total_count() == 2
        }),
        "点系列应只看该系列的两卷（标题 {}，搜索 {}，{} 部）",
        ui.get_view_title(),
        ui.get_search_text(),
        ui.get_total_count()
    );

    // ── 7. 网络功能开关（设置 → 启用网络功能）──
    assert!(ui.get_network_enabled(), "默认应开启网络功能");
    ui.invoke_set_network_enabled(false);
    settle(120);
    assert!(!ui.get_network_enabled());
    {
        let settings = Settings::load(AppScope::Library, &data_root);
        assert!(
            !settings.value().network_enabled,
            "关闭状态应落到应用设置里"
        );
    }
    ui.invoke_open_comicvine(first_id);
    settle(150);
    assert!(
        !ui.get_show_comicvine(),
        "网络功能关闭时不应打开 Comic Vine 向导"
    );
    ui.invoke_set_network_enabled(true);
    settle(120);
    assert!(ui.get_network_enabled(), "可以再打开");
    {
        let settings = Settings::load(AppScope::Library, &data_root);
        assert!(settings.value().network_enabled);
    }
}

/// 侧栏的「系列」分区里是否有这个名字（key = `series:<名字>`）。
fn sidebar_has_series(ui: &AppWindow, name: &str) -> bool {
    let expected = format!("series:{name}");
    let rows = ui.get_sidebar_rows();
    (0..rows.row_count())
        .filter_map(|index| rows.row_data(index))
        .any(|row| row.key == expected)
}

/// 侧栏里是否有这条智能列表（key = `smart:<名字>`）。
fn sidebar_has_smart(ui: &AppWindow, name: &str) -> bool {
    let expected = format!("smart:{name}");
    let rows = ui.get_sidebar_rows();
    (0..rows.row_count())
        .filter_map(|index| rows.row_data(index))
        .any(|row| row.key == expected)
}

/// 写一本 `pages` 页的 CBZ（横幅场景需要「读了一部分」的漫画）。
fn write_cbz_pages(path: &Path, pages: u32) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("写条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(800, 1200, image::Rgba([120, 90, 40, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}
