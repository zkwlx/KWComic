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
use slint::{ComponentHandle, Model, SharedString};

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
    // 事件循环可能被**别处残留的 `quit_event_loop()`**（上一段等待的定时器、应用自己的
    // 异步回调）提前结束：那时 `satisfied` 还是 false，条件却可能已经成立。这里反复重进
    // 事件循环直到条件成立或超时——否则会出现「实际值就是期望值、断言却说没等到」的假失败
    // （2026-10-02 实测：同一用例三次失败分别落在不同断言上，其中一次的报错信息自相矛盾）。
    while !satisfied.get() && Instant::now() < deadline {
        slint::run_event_loop().expect("事件循环");
    }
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

/// 造一个每页尺寸可指定的 CBZ（宽幅跨页测试用）。
fn write_cbz_with_sizes(path: &Path, sizes: &[(u32, u32)]) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (index, (width, height)) in sizes.iter().enumerate() {
        writer
            .start_file(format!("{:03}.png", index + 1), options)
            .expect("写条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(*width, *height, image::Rgba([40, 80, 120, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

/// 阅读器主链路的端到端冒烟场景（**一条连续的叙事，不是多个独立用例**）。
///
/// 为什么不拆成多个 `#[test]`：下面这些阶段是状态递进的——平铺/自动滚动/放大镜共用同一屏、
/// 书签把进度停在第 5 页再被平铺阶段复位、旋转要**重开同一本书**验证「应用到全部页」的持久化、
/// 全局阅读配置要**换一本书**验证沿用。拆开就得为每个测试重建临时库 + Slint 应用
/// （实测整套 8 秒里构造占 1.5–2 秒，16 段 ≈ 30–40 秒），且这些跨阶段断言会丢失。
/// 失败定位靠的是每条断言自带的中文说明 + 下面的阶段地图，而不是测试名。
///
/// 阶段地图（按执行顺序，断言数见括号）：
/// 1. 打开漫画（页数来自会话，后台线程读 CBZ）
/// 2. 单页模式（默认双页：第 2/3 页会拼成一屏）
/// 3. 翻页（`next-page` 回调 → 页码先动，渲染在后台）
/// 4. 进度落库（页码变化后 350ms 防抖写状态库）
/// 5. 宽幅跨页（READ-05：横向页独占一屏 + 手动标记 / 取消）
/// 6. 双页模式下的横向页（至少一条边填满视口）
/// 7. 平铺总览（READ-29：两条带、从左到右、点击进单页）
/// 8. 自动滚动（READ-21：自动推进，用户操作暂停）
/// 9. 放大镜（READ-20：专属交付 = 镜片 × 设备像素比 的切片；连续模式不可用）
/// 10. 末尾提示（READ-03：先提示，再翻一次进下一部）
/// 11. 导出页码范围对话框（READ-22：范围校验 + 开关 + Esc）
/// 12. 外部 7z / unrar 后备开关落盘（`docs/03`）
/// 13. 书签对话框（READ-17：三格 + 缩略图 + 清除）
/// 14. 逐页旋转（READ-10：R 只转当前页；应用全部页后重开保持）
/// 15. 全局阅读配置（`viewMode` / 方向 / 封面单独成页：换书沿用）
/// 16. 全屏不显示顶部工具栏与底部 bar
/// 17. 加密压缩包密码（`docs/04` §3/§9：错密码可重试、连续 3 次停止、对密码能读）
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
    // 多窗口（docs/17 #17）复用同一个会话管理器：留一份给最后一段的「新窗口」用例
    let window_manager = Arc::clone(&manager);
    let settings = Settings::load(AppScope::Reader, &data_root);

    let ui = ReaderWindow::new().expect("创建阅读器窗口");
    // 固定窗口尺寸：平铺排版按窗口尺寸算一屏装几页，不能依赖测试后端「按内容 preferred 尺寸开窗」
    // 的行为（图标/文案一改就会变，2026-10-01 实测：空状态里的图标让窗口宽度从 1280 掉到 760）。
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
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

    // 页面区必须铺满窗口（回归 2026-10-01：外面套了没写宽高的 HorizontalLayout 时，
    // 页面区被空状态的内容 preferred 压到 344px，漫画整页贴到左下角）——横向页的
    // 「宽或高至少一条填满视口」断言（见下面 横向 一节）就是这条的守卫。
    // ── 切单页模式（默认是双页：第 2/3 页会拼成一屏）──
    ui.invoke_set_mode(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_mode_index() == 0),
        "应切到单页模式"
    );
    // 首屏交付用真实页面区尺寸（2026-09-30 修「打开漫画先小后大」；2026-10-03 起页面区
    // 不再是整窗：窗口模式下要让开常显的顶栏与底栏）。单页竖版的显示高度应等于
    // 「窗口高度 − 顶部工具栏 − 底部 bar」，而不是渲染参数的默认 700px。
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == 1 && !ui.get_page_loading()
        }),
        "单页模式第 1 页渲染完成"
    );
    let scale = f64::from(ui.window().scale_factor()).max(1.0) as f32;
    let window_height = ui.window().size().height as f32 / scale;
    let page_area_height = window_height - ui.get_page_inset_top() - ui.get_page_inset_bottom();
    assert!(
        page_area_height < window_height,
        "窗口模式页面区应让开上下 bar：窗口 {window_height}，页面区 {page_area_height}"
    );
    assert!(
        (ui.get_page_display_height() - page_area_height).abs() <= 2.0,
        "首屏应按页面区高度交付：期望 {page_area_height}，实际 {}",
        ui.get_page_display_height()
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

    // ── 翻页过渡（docs/06 READ-01 附）：换屏请求一次淡入（tick +1）；低性能模式直接换 ──
    let fade_before = ui.get_page_fade_tick();
    ui.invoke_goto_page(1);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), move |ui| {
            ui.get_page_fade_tick() > fade_before && !ui.get_page_loading()
        }),
        "换屏应请求一次淡入（tick {} → {}）",
        fade_before,
        ui.get_page_fade_tick()
    );
    ui.invoke_toggle_low_performance();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_low_performance()),
        "应打开低性能模式"
    );
    let fade_before = ui.get_page_fade_tick();
    ui.invoke_goto_page(2);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == 2 && !ui.get_page_loading()
        }),
        "低性能模式换页也应渲染完成"
    );
    // 等这一屏的交付落定再断言「没请求」：异步回投晚到时不能误判
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        ui.get_page_fade_tick(),
        fade_before,
        "低性能模式不应请求翻页过渡"
    );
    ui.invoke_toggle_low_performance();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| !ui.get_low_performance()),
        "关掉低性能模式"
    );
    // 回到第 3 页（下面的「进度落库」阶段等的是它）
    ui.invoke_goto_page(3);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == 3 && !ui.get_page_loading()
        }),
        "回到第 3 页"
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

    // ── 宽幅跨页（READ-05 / docs/12 R11 第①步）──
    // 6 页：第 3 页是 400×200 的宽幅页，其余是 200×300 竖版。
    // 判定跑在后台：打开后应弹「检测到 1 张宽幅跨页」，且第 2 页单独成屏（显示比例不再是拼版）。
    let wide_comic = temp.path().join("宽幅 006.cbz");
    let mut sizes = vec![(200u32, 300u32); 6];
    sizes[2] = (400, 200);
    write_cbz_with_sizes(&wide_comic, &sizes);
    app.open_external_path(wide_comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 6 && ui.get_toast_text().contains("横向页")
        }),
        "打开后应探测到横向页并提示，实际 toast={}",
        ui.get_toast_text()
    );
    // 第 2 页原本会和第 3 页拼成一屏；宽页独占后它自己一屏 → 显示比例回到 2:3 的竖版
    ui.invoke_goto_page(2);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == 2 && !ui.get_page_loading()
        }),
        "跳到第 2 页并渲染完成"
    );
    let ratio = ui.get_page_display_width() / ui.get_page_display_height().max(1.0);
    assert!(
        (ratio - 2.0 / 3.0).abs() < 0.05,
        "宽页独占后第 2 页应单独成屏（比例 ≈ 0.67），实际 {ratio:.3}"
    );

    // ── 手动标记跨页（READ-05 / docs/12 R11 第②步）──
    // 第 3 页是启发式判定的宽页：取消它 → 勾选态关闭并提示；再把竖版第 4 页标成跨页 →
    // 它从「与第 5 页拼屏」变成独占一屏（宽高比 ≈ 0.67）。
    // 拼版效果要在双页模式下看（上面这段是单页模式：一屏一页，标记只影响双页拼版）。
    ui.invoke_set_mode(1);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_mode_index() == 1),
        "切到双页模式验证手动标记的拼版效果"
    );
    ui.invoke_goto_page(3);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == 3 && !ui.get_page_loading()
        }),
        "跳到宽页第 3 页"
    );
    assert!(
        ui.get_current_page_is_wide(),
        "启发式判定的横向页，菜单勾选态应为开"
    );
    ui.invoke_toggle_wide_page();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            !ui.get_current_page_is_wide() && ui.get_toast_text().contains("取消跨页")
        }),
        "取消跨页标记后勾选态关闭并提示，实际 toast={}",
        ui.get_toast_text()
    );

    ui.invoke_goto_page(4);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == 4 && !ui.get_page_loading()
        }),
        "跳到竖版第 4 页"
    );
    assert!(
        !ui.get_current_page_is_wide(),
        "竖版页默认不跨页（第 3 页的取消不影响它）"
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            !ui.get_page_loading()
                && ui.get_page_display_width() / ui.get_page_display_height().max(1.0) > 1.0
        }),
        "未标记时第 4 / 5 页拼成一屏（宽高比 > 1），实际 {:.3}",
        ui.get_page_display_width() / ui.get_page_display_height().max(1.0)
    );
    ui.invoke_toggle_wide_page();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_current_page_is_wide() && ui.get_toast_text().contains("标记为跨页")
        }),
        "标记为跨页后勾选态打开并提示，实际 toast={}",
        ui.get_toast_text()
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            !ui.get_page_loading()
                && (ui.get_page_display_width() / ui.get_page_display_height().max(1.0) - 2.0 / 3.0)
                    .abs()
                    < 0.05
        }),
        "手动标记后第 4 页应独占一屏（比例 ≈ 0.67），实际 {:.3}",
        ui.get_page_display_width() / ui.get_page_display_height().max(1.0)
    );

    // ── 双页模式的横向页（用户 2026-10-01 要求）──
    // 4 页：第 2 页是 280×200 的横向图——宽度不到竖版页（200）的 1.5 倍，旧的「跨页启发式」不会判定；
    // 现在的规则是「宽 > 高就单独一屏」，并且缩放至少有一条边填满视口（默认适应页面 = contain）。
    let landscape_comic = temp.path().join("横向 004.cbz");
    write_cbz_with_sizes(
        &landscape_comic,
        &[(200, 300), (280, 200), (200, 300), (200, 300)],
    );
    app.open_external_path(landscape_comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 4 && ui.get_toast_text().contains("横向页")
        }),
        "打开后应提示横向页，实际 toast={}",
        ui.get_toast_text()
    );
    ui.invoke_set_mode(1);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_mode_index() == 1),
        "切回双页模式"
    );
    ui.invoke_goto_page(2);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == 2 && !ui.get_page_loading()
        }),
        "跳到横向的第 2 页并渲染完成"
    );
    let ratio = ui.get_page_display_width() / ui.get_page_display_height().max(1.0);
    assert!(
        (ratio - 1.4).abs() < 0.05,
        "横向页要单独成屏（比例 ≈ 1.4；若和第 3 页拼版会是 1.6），实际 {ratio:.3}"
    );
    let scale = f64::from(ui.window().scale_factor()).max(1.0) as f32;
    let window_width = ui.window().size().width as f32 / scale;
    // 页面区（不是整窗）：窗口模式要让开常显的上下 bar（2026-10-03）
    let page_area_height = (ui.window().size().height as f32 / scale)
        - ui.get_page_inset_top()
        - ui.get_page_inset_bottom();
    let fill = (ui.get_page_display_width() / window_width)
        .max(ui.get_page_display_height() / page_area_height);
    assert!(
        (fill - 1.0).abs() <= 0.02,
        "横向页尽量占满页面区：宽或高至少有一条填满（fill={fill:.3}，宽 {}×{}，页面区 {window_width}×{page_area_height}）",
        ui.get_page_display_width(),
        ui.get_page_display_height(),
    );
    // 竖版页仍然两页拼版：第 3 页与第 4 页合成一屏，比例 ≈ (2×200)/300
    ui.invoke_goto_page(3);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == 3 && !ui.get_page_loading()
        }),
        "跳到第 3 页并渲染完成"
    );
    let pair_ratio = ui.get_page_display_width() / ui.get_page_display_height().max(1.0);
    assert!(
        pair_ratio > 1.25,
        "第 3/4 页（竖版）仍应拼成一屏（比例 ≈ 1.33），实际 {pair_ratio:.3}"
    );

    // ── 平铺模式（READ-29）：上下两条带、带内从左到右、点一页进单页模式 ──
    // 用一本 9 页的普通竖版漫画：默认视口（900×700）下每带 3 页 → 一屏 6 页
    let tile_comic = temp.path().join("平铺 009.cbz");
    write_cbz_with_sizes(&tile_comic, &[(200u32, 300u32); 9]);
    app.open_external_path(tile_comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_page_count() == 9),
        "打开 9 页那本"
    );
    ui.invoke_set_mode(3);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_mode_index() == 3 && ui.get_tile_items().row_count() > 0
        }),
        "应切到平铺模式并铺出一屏"
    );
    let wide_viewport = ui.window().size();
    let tiles = ui.get_tile_items();
    let count = tiles.row_count();
    assert!(
        count == 8,
        "9 页里前 8 页应铺满一屏（默认窗口 1280×860、让开工具栏：两条带各 4 页），实际 {count}"
    );
    let first = tiles.row_data(0).expect("第一格");
    let last = tiles.row_data(count - 1).expect("最后一格");
    assert_eq!(first.index, 1);
    // 窗口模式：页面区本身已经从工具栏下面开始（`page-inset-top` = 46），
    // 所以平铺格子自己的 y 从 0 起算——两者相加才是屏幕位置（2026-10-03 调整口径）。
    assert_eq!(
        ui.get_page_inset_top(),
        46.0,
        "窗口模式页面区要让开顶部工具栏"
    );
    assert_eq!(first.y, 0.0, "页面区内第一格贴页面区顶部");
    assert!(last.y > first.y, "最后一格落到第二条带（从上到下）");
    let first_row_last = tiles.row_data(3).expect("第一条带最后一格");
    let logical_width = ui.window().size().width as f32 / ui.window().scale_factor();
    let left_gap = first.x;
    let right_gap = logical_width - (first_row_last.x + first_row_last.width);
    assert!(
        (left_gap - right_gap).abs() < 0.5,
        "带内水平居中：左留白 {left_gap}，右留白 {right_gap}"
    );
    assert!(
        ui.get_page_hint().contains("第 1–8 页"),
        "底栏应显示这一屏的页码范围，实际 {}",
        ui.get_page_hint()
    );
    // 两条带各 4 页、整块正好铺满视口高 → 这一屏 scale = 1：页高 = 带高、页宽 = 页高 / 比例。
    // 视口高 = 2 × 带高 + 带间距（后面末屏的单页要按它判断"填满高度"）。
    let board_height = first.height * 2.0 + 8.0;
    assert!(
        (first.width - first.height / 1.5).abs() < 0.1,
        "页宽 = 页高 / 比例（40×60 的演示页 1.5）：{} vs {}",
        first.width,
        first.height
    );
    // 末屏只剩 1 页：应放大到至少占满一个方向（这里填满高度）
    ui.invoke_goto_page(9);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            let items = ui.get_tile_items();
            items.row_count() == 1 && items.row_data(0).is_some_and(|item| item.height > 500.0)
        }),
        "末屏单页应放大填满"
    );
    let only = ui.get_tile_items().row_data(0).expect("末屏那一页");
    assert!(
        only.height > first.height * 1.9 && only.height <= board_height + 4.0,
        "单页末屏应放大到填满视口高度：两带页高 {} → 单页 {}（视口高约 {board_height}）",
        first.height,
        only.height,
    );
    ui.invoke_goto_page(1);
    // 全屏（工具栏浮层 + 自动隐藏）：不再让出那 46px，内容铺满整窗（2026-09-30 用户要求）
    ui.window().set_fullscreen(true);
    ui.set_fullscreen(true);
    ui.invoke_set_mode(0);
    ui.invoke_set_mode(3);
    // 页面区在全屏时铺满整窗（inset=0），平铺格子相对页面区从 0 起算，所以第一格总是贴顶
    //（工具栏是 overlay：唤出时盖在内容上，不参与排版——docs/06 READ-14）。
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_tile_items()
                .row_data(0)
                .is_some_and(|item| item.y == 0.0)
        }),
        "全屏下第一格应贴窗口顶部（不再让开工具栏）"
    );
    let fullscreen_first = ui.get_tile_items().row_data(0).expect("全屏第一格");
    let logical_height = ui.window().size().height as f32 / ui.window().scale_factor();
    let fullscreen_last = ui
        .get_tile_items()
        .row_data(ui.get_tile_items().row_count() - 1)
        .expect("全屏最后一格");
    assert!(
        (fullscreen_last.y + fullscreen_last.height - logical_height).abs() < 2.0,
        "全屏下整块应铺满窗口高度：{} vs {logical_height}",
        fullscreen_last.y + fullscreen_last.height
    );
    assert!(fullscreen_first.y == 0.0);
    ui.window().set_fullscreen(false);
    ui.set_fullscreen(false);
    // 单击只高亮（模式不变）；双击才进单页（READ-29，2026-09-29 调整）
    ui.invoke_select_tile_page(2);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_mode_index() == 3 && ui.get_page_index() == 2
        }),
        "单击平铺格应只改高亮，不应切模式"
    );
    ui.invoke_open_tile_page(2);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_mode_index() == 0 && ui.get_page_index() == 2
        }),
        "双击平铺格应进入单页模式并停在第 2 页"
    );
    ui.invoke_set_mode(3);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_mode_index() == 3 && ui.get_tile_items().row_count() > 0
        }),
        "应能回到平铺模式继续检查重排"
    );
    // 窗口变窄 → 每带装下的页数变少，自动重排（同一屏起始页仍是第 1 页）
    ui.window()
        .set_size(slint::PhysicalSize::new(700, wide_viewport.height));
    // 无头后端不会自己重绘：催一次重绘，让平铺区拿到新尺寸（真机上是 resize 事件自动触发）
    ui.window().request_redraw();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_tile_items().row_count() < count
        }),
        "窗口变窄后应重排成更少的一屏（窗口 {:?}，实际 {} 格）",
        ui.window().size(),
        ui.get_tile_items().row_count()
    );
    // ── 自动滚动（READ-21）：连续模式里自动推进，用户操作暂停 ──
    ui.invoke_set_mode(2);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_mode_index() == 2 && ui.get_pages().row_count() == 9
        }),
        "切到连续模式并铺好 9 页"
    );
    ui.invoke_toggle_auto_scroll();
    let start_y = ui.get_continuous_scroll_y();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_continuous_scroll_y() < start_y - 20.0
        }),
        "自动滚动应把内容往下推（content-y 变小）"
    );
    ui.invoke_ui_activity();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_toast_text().contains("自动滚动已暂停")
        }),
        "用户活动应暂停自动滚动，实际 toast={}",
        ui.get_toast_text()
    );
    let paused_y = ui.get_continuous_scroll_y();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        ui.get_continuous_scroll_y(),
        paused_y,
        "暂停后 content-y 不应再变"
    );
    // 速度档位（0.5×–8×）
    ui.invoke_set_auto_scroll_speed(40);
    assert_eq!(ui.get_auto_scroll_speed(), 40);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_toast_text().contains("4.0×")
        }),
        "速度提示应显示 4.0×，实际 {}",
        ui.get_toast_text()
    );
    // 非连续模式不允许自动滚动
    ui.invoke_set_mode(0);
    assert!(wait_until_ui(&ui, Duration::from_secs(5), |ui| {
        ui.get_mode_index() == 0
    }));
    ui.invoke_toggle_auto_scroll();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_toast_text().contains("连续滚动模式")
        }),
        "单页模式点自动滚动应提示只能在连续模式用"
    );

    // 点某一页 → 切到单页模式读它
    ui.invoke_open_tile_page(2);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_mode_index() == 0 && ui.get_page_index() == 2
        }),
        "点平铺里的第 2 页应切到单页模式并停在第 2 页"
    );

    // ── 放大镜（READ-20）：专属交付是「镜片中心 → 页面矩形」的切片（docs/17 #5 第一步）──
    app.open_external_path(comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_page_count() == 3),
        "回到 3 页那本"
    );
    ui.invoke_set_mode(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_mode_index() == 0
                && !ui.get_page_loading()
                && ui.get_page_display_width() > 100.0
        }),
        "单页模式渲染完成"
    );
    ui.invoke_toggle_magnifier();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            // 切片交付 = 镜片 × 设备像素比：逻辑显示尺寸就是镜片矩形（不是主图 × 倍数）
            ui.get_show_magnifier()
                && ui.get_magnifier_ready()
                && ui.get_page_display_width() > 0.0
                && (ui.get_magnifier_image_width() - ui.get_magnifier_width()).abs() < 1.0
                && (ui.get_magnifier_image_height() - ui.get_magnifier_height()).abs() < 1.0
        }),
        "放大镜开启后应有「镜片 × 设备像素比」的切片交付（当前 {}×{}，镜片 {}×{}）",
        ui.get_magnifier_image_width(),
        ui.get_magnifier_image_height(),
        ui.get_magnifier_width(),
        ui.get_magnifier_height()
    );
    // 指针跟随：真机上的移动事件在这里用 PointerMoved 直接投递
    let click = |x: f32, y: f32| {
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(x, y),
            });
    };
    click(350.0, 400.0);
    assert!(ui.get_magnifier_visible(), "指针进窗口后镜片应显示");
    // 跟随：窗口中间时，镜片贴在光标右下方 16px（坐标以控件自己报的指针位置为准：
    // macOS 原生菜单栏不占位，测试后端会把菜单画进窗口，两者差一个固定偏移）
    let (pointer_x, pointer_y) = (ui.get_magnifier_pointer_x(), ui.get_magnifier_pointer_y());
    assert_eq!(
        ui.get_magnifier_lens_x(),
        pointer_x + 16.0,
        "镜片在光标右侧"
    );
    assert_eq!(
        ui.get_magnifier_lens_y(),
        pointer_y + 16.0,
        "镜片在光标下方"
    );
    // 靠右边缘 → 翻到光标左侧，且整片仍在窗口里
    click(690.0, pointer_y + 40.0);
    let lens_x = ui.get_magnifier_lens_x();
    assert!(
        lens_x < ui.get_magnifier_pointer_x(),
        "越界应翻转到光标左侧（lens={lens_x}）"
    );
    assert!(
        lens_x + ui.get_magnifier_width() <= ui.window().size().width as f32,
        "翻转后镜片仍应完整在窗口内"
    );
    // 靠下边缘 → 翻到光标上方。用 700 而不是窗口下缘 840：840 现在落在**底部 bar** 上
    //（2026-10-03 起页面区要让开它），而 700 在「页面区原点 86」和「原点 0」两种口径下
    // 都位于页面下部、都会触发翻转，不依赖 page-screen-y 是否已经刷新。
    click(pointer_x, 700.0);
    assert!(
        ui.get_magnifier_lens_y() < ui.get_magnifier_pointer_y(),
        "越界应翻转到光标上方"
    );
    // 倍数进一档：2.0 → 2.5（⌥] 走 magnifier-zoom-step(5)）
    ui.invoke_magnifier_zoom_step(5);
    assert_eq!(ui.get_magnifier_zoom(), 2.5);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), move |ui| {
            ui.get_magnifier_ready()
                && (ui.get_magnifier_image_width() - ui.get_magnifier_width()).abs() < 1.0
        }),
        "换倍数后应重取切片（当前图宽 {} / 镜片宽 {}）",
        ui.get_magnifier_image_width(),
        ui.get_magnifier_width()
    );
    // 尺寸进 / 退一档（220 → 260 → 120；120 是下限），高度保持 8:11
    ui.invoke_magnifier_size(40);
    assert_eq!(ui.get_magnifier_width(), 260.0);
    assert_eq!(ui.get_magnifier_height(), 189.0);
    for _ in 0..10 {
        ui.invoke_magnifier_size(-40);
    }
    assert_eq!(ui.get_magnifier_width(), 120.0, "尺寸下限 120");
    // 形状与边缘缓动（设置面板）
    ui.invoke_set_magnifier_shape(2);
    assert_eq!(ui.get_magnifier_shape(), 2);
    ui.invoke_toggle_magnifier_edge_ease();
    assert!(!ui.get_magnifier_edge_ease());
    // 双页模式（最大化合成路径）同样交付切片：逻辑尺寸还是镜片矩形。
    // 这里用 10% 的宽容差：双页最大化合成里两页之间的间隙是**固定物理像素**（8×dpr），
    // 主视图与放大镜的合成目标尺寸不同，间隙占比就不同（本 fixture 的页只有 40×60，
    // 间隙 8 已是 9% 量级）；真实页宽（≥1000 px）下这项偏差 < 1%。
    ui.invoke_set_mode(1);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_mode_index() == 1
                && ui.get_magnifier_ready()
                && (ui.get_magnifier_image_width() / ui.get_magnifier_width() - 1.0).abs() < 0.1
                && (ui.get_magnifier_image_height() / ui.get_magnifier_height() - 1.0).abs() < 0.1
        }),
        "双页模式放大镜应交付「镜片尺寸」量级的切片（当前 {}×{}，镜片 {}×{}，页面显示 {}×{}，倍数 {}）",
        ui.get_magnifier_image_width(),
        ui.get_magnifier_image_height(),
        ui.get_magnifier_width(),
        ui.get_magnifier_height(),
        ui.get_page_display_width(),
        ui.get_page_display_height(),
        ui.get_magnifier_zoom()
    );
    ui.invoke_set_mode(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| ui.get_mode_index() == 0),
        "回到单页模式"
    );
    // 关掉 → 连续模式不允许再开
    ui.invoke_toggle_magnifier();
    assert!(!ui.get_show_magnifier());
    ui.invoke_set_mode(2);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_mode_index() == 2
    }));
    ui.invoke_toggle_magnifier();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            !ui.get_show_magnifier() && ui.get_toast_text().contains("单页")
        }),
        "连续模式开放大镜应被拒绝，实际 toast={}",
        ui.get_toast_text()
    );

    // ── 末尾提示（READ-03）：最后一屏再往后翻先提示，再翻一次才进下一部 ──
    // 用自然序里排最前的《宽幅 006》（有下一部《平铺 009》）；《测试 003》在自然序里是最后一部
    app.open_external_path(wide_comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_page_count() == 6),
        "打开 6 页那本"
    );
    ui.invoke_set_mode(0);
    assert!(wait_until_ui(&ui, Duration::from_secs(20), |ui| {
        ui.get_mode_index() == 0
    }));
    ui.invoke_last_page();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_page_index() == ui.get_page_count() && !ui.get_page_loading()
        }),
        "先翻到最后一页"
    );
    assert!(ui.get_has_next_comic(), "同目录里应有下一部（队列推断）");
    ui.invoke_next_page();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_show_end_prompt() && !ui.get_next_title().is_empty()
        }),
        "最后一页再往后翻应弹出末尾提示，实际 next={}",
        ui.get_next_title()
    );
    // 关闭按钮：收起后不切下一部
    let same_page_count = ui.get_page_count();
    ui.invoke_dismiss_end_prompt();
    assert!(!ui.get_show_end_prompt());
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(ui.get_page_count(), same_page_count, "关闭提示不应换书");
    // 再翻一次 → 又出现；第二次翻 → 切到下一部
    ui.invoke_next_page();
    assert!(wait_until_ui(&ui, Duration::from_secs(5), |ui| {
        ui.get_show_end_prompt()
    }));
    ui.invoke_next_page();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), move |ui| {
            ui.get_page_count() != same_page_count && !ui.get_show_end_prompt()
        }),
        "第二次「下一页」应打开下一部（页数从 {} 变了）",
        same_page_count
    );

    // ── 导出页码范围对话框（READ-22）：范围校验 + 格式 / 滤镜开关 + Esc 关闭 ──
    ui.invoke_open_export_dialog();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_show_export() && ui.get_export_can_confirm()
        }),
        "打开导出对话框后应可直接导出（空范围 = 全部页），hint={}",
        ui.get_export_hint()
    );
    assert!(
        ui.get_export_hint().contains("全部"),
        "空范围应提示导出全部页，实际 {}",
        ui.get_export_hint()
    );
    ui.invoke_export_range_changed(slint::SharedString::from("1-2"));
    assert!(
        ui.get_export_can_confirm()
            && ui.get_export_hint().contains("2 页")
            && !ui.get_export_hint_error(),
        "1-2 应解析成 2 页，实际 {}",
        ui.get_export_hint()
    );
    ui.invoke_export_range_changed(slint::SharedString::from("abc"));
    assert!(
        !ui.get_export_can_confirm() && ui.get_export_hint_error(),
        "非法表达式应禁用导出并标红，实际 {}",
        ui.get_export_hint()
    );
    ui.invoke_export_range_changed(slint::SharedString::from("1"));
    assert!(ui.get_export_can_confirm() && !ui.get_export_hint_error());
    ui.invoke_set_export_format(2);
    assert_eq!(ui.get_export_format(), 2, "格式切到 WebP");
    ui.invoke_toggle_export_filters();
    assert!(!ui.get_export_apply_filters(), "滤镜开关应能关掉");
    ui.invoke_escape_pressed();
    assert!(!ui.get_show_export(), "Esc 应关掉导出对话框（不退出应用）");

    // ── 外部 7z / unrar 后备（docs/03 `externalArchiveFallback`）：面板开关落到 settings.json ──
    ui.invoke_toggle_external_fallback();
    assert!(
        ui.get_external_fallback(),
        "面板开关应把 external-fallback 置为开"
    );
    let settings_path = comic_core::paths::reader_settings_path(&data_root);
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).expect("读 settings.json"))
            .expect("解析 settings.json");
    assert_eq!(written["externalArchiveFallback"], serde_json::json!(true));

    // ── 书签对话框（READ-17）：三格数据 + 缩略图 + 清除 ──
    // 当前打开的是《平铺 009》（9 页）：设两格书签再看对话框
    ui.invoke_goto_page(3);
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 3
    }));
    ui.invoke_set_bookmark(1);
    ui.invoke_goto_page(5);
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 5
    }));
    ui.invoke_set_bookmark(2);
    assert_eq!(ui.get_bookmark1(), 3, "书签 1 应指向第 3 页");
    assert_eq!(ui.get_bookmark2(), 5, "书签 2 应指向第 5 页");
    ui.invoke_open_bookmarks_dialog();
    assert!(ui.get_show_bookmarks(), "书签对话框应打开");
    // 缩略图是异步渲染的：等到两格都就绪（state = 1）
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            let rows = ui.get_bookmarks();
            let ready = |index: usize| {
                rows.row_data(index)
                    .is_some_and(|item| item.state == 1 && item.image.size().width > 0)
            };
            ready(0) && ready(1)
        }),
        "两个书签的缩略图都应就绪"
    );
    let rows = ui.get_bookmarks();
    assert_eq!(rows.row_count(), 3, "固定三格书签");
    let first = rows.row_data(0).expect("第一格");
    assert_eq!((first.slot, first.page), (1, 3));
    let empty = rows.row_data(2).expect("第三格");
    assert_eq!((empty.slot, empty.state), (3, 0), "第三格应是空位");
    // 清除第一格
    ui.invoke_clear_bookmark(1);
    assert!(wait_until_ui(&ui, Duration::from_secs(5), |ui| {
        ui.get_bookmark1() == -1
            && ui
                .get_bookmarks()
                .row_data(0)
                .is_some_and(|item| item.state == 0)
    }));

    // 命名书签（READ-17 扩展）：加（页 = 当前页 5）→ 改名 → 跳转 → 删除
    assert_eq!(ui.get_page_index(), 5, "命名书签用例假定当前在第 5 页");
    ui.invoke_add_named_bookmark(SharedString::from("续读点"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            let rows = ui.get_named_bookmarks();
            rows.row_count() == 1
                && rows
                    .row_data(0)
                    .is_some_and(|item| item.page == 5 && item.name == "续读点")
        }),
        "应加出一条命名书签（第 5 页 · 续读点）"
    );
    ui.invoke_begin_named_bookmark_rename(0);
    assert_eq!(
        ui.get_named_bookmark_text(),
        SharedString::from("续读点"),
        "进入改名态后输入框应预填原名"
    );
    ui.invoke_save_named_bookmark(0, SharedString::from("改名后"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_named_bookmarks()
                .row_data(0)
                .is_some_and(|item| item.name == "改名后")
                && ui.get_named_bookmark_rename() == -1
        }),
        "改名应写回模型并退出改名态"
    );
    ui.invoke_goto_page(1);
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 1
    }));
    ui.invoke_jump_named_bookmark(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            !ui.get_show_bookmarks() && ui.get_page_index() == 5
        }),
        "命名书签跳转应关窗并跳到第 5 页，实际 page={} show={}",
        ui.get_page_index(),
        ui.get_show_bookmarks()
    );
    ui.invoke_open_bookmarks_dialog();
    assert!(wait_until_ui(&ui, Duration::from_secs(5), |ui| {
        ui.get_show_bookmarks() && ui.get_named_bookmarks().row_count() == 1
    }));
    ui.invoke_delete_named_bookmark(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui
            .get_named_bookmarks()
            .row_count()
            == 0),
        "删除后命名书签列表应为空"
    );

    // 关掉对话框；「无效书签」判定留给 unit/手工验证（需要替换文件才造得出来）
    ui.invoke_close_bookmarks_dialog();
    assert!(!ui.get_show_bookmarks());

    // ── 逐页旋转（READ-10）：R 只转当前页，「应用到全部页」清空覆盖，重开后保持 ──
    ui.invoke_goto_page(2);
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 2
    }));
    assert_eq!(ui.get_rotation(), 0, "第 2 页初始不旋转");
    ui.invoke_rotate_by(1);
    assert_eq!(ui.get_rotation(), 90, "R 应把当前页右旋 90°");
    // 别的页不受影响（逐页覆盖）
    ui.invoke_goto_page(3);
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 3
    }));
    assert_eq!(ui.get_rotation(), 0, "第 3 页不应被第 2 页的旋转影响");
    ui.invoke_rotate_by(1);
    assert_eq!(ui.get_rotation(), 90);
    // 应用到全部页：以当前页角度为准并清空逐页覆盖
    ui.invoke_apply_rotation_to_all();
    // 提示是 3 秒自动消失的浮层：整机并发跑测试时事件循环可能一次跨过这 3 秒
    // （投递与过期撞在同一帧），这里只验收持久状态；提示文案由
    // `reader::app::tests::rotation_toast_names_the_action_and_angle` 单测盯住。
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_rotation() == 90
        }),
        "应用全部页后当前页应保持 90°"
    );
    ui.invoke_goto_page(2);
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 2 && ui.get_rotation() == 90
    }));
    // 重新打开同一本：旋转从阅读状态库读回来（逐页覆盖已清空，整本默认 90°）
    ui.invoke_goto_page(7);
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_page_index() == 7
    }));
    ui.invoke_rotate_by(1);
    assert_eq!(ui.get_rotation(), 180, "第 7 页单独转到 180°");
    // 旋转是后台线程落库的：等到状态库里出现这条覆盖再重开（否则会读到旧值）
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let store = ReaderStateStore::open(&state_db).expect("状态库");
        let state = store
            .recent(20)
            .expect("最近列表")
            .into_iter()
            .find(|row| row.path.ends_with("平铺 009.cbz"))
            .and_then(|row| store.load(&row.hash).expect("读状态"));
        // 进度是 350ms 防抖写的：要等「当前页 = 7」与「逐页旋转」都落库
        let persisted = state
            .as_ref()
            .map(|state| state.page_rotation.clone())
            .unwrap_or_default();
        let page_ok = state.as_ref().is_some_and(|state| state.current_page == 7);
        if page_ok && (persisted.contains("\"7\":180") || persisted.contains("\"7\": 180")) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "第 7 页的进度与逐页旋转都应写进状态库，实际 page={:?} rotation={persisted}",
            state.as_ref().map(|state| state.current_page)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    app.open_external_path(tile_comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 9 && ui.get_page_index() == 7 && ui.get_rotation() == 180
        }),
        "重开后第 7 页应仍是 180°（逐页覆盖落库），实际 {}°",
        ui.get_rotation()
    );

    // ── 全局阅读配置（viewMode / 阅读方向 / 封面单独成页，2026-09-29）：换一本书也沿用 ──
    // wide_comic 只在默认配置下打开过；先显式改这三项落盘，再打开它，应全部沿用。
    ui.invoke_set_mode(3);
    ui.invoke_set_direction(1);
    ui.invoke_set_cover_single(false);
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_mode_index() == 3 && ui.get_direction_index() == 1 && !ui.get_cover_single()
    }));
    app.open_external_path(wide_comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 6
                && ui.get_mode_index() == 3
                && ui.get_direction_index() == 1
                && !ui.get_cover_single()
        }),
        "换一本书也应以全局配置打开（平铺 / 右到左 / 封面不单独），实际 mode={} direction={} cover_single={}",
        ui.get_mode_index(),
        ui.get_direction_index(),
        ui.get_cover_single()
    );

    // ── 「只对本书生效」（READ-29 附，docs/17 #19）：显示设置固定到 wide_comic，
    //    换书仍用全局、重开本书用固定值、取消后恢复全局 ──
    ui.invoke_set_book_pinned(true);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_book_pinned()),
        "面板开关应进入固定状态"
    );
    ui.invoke_set_direction(0);
    ui.invoke_set_cover_single(true);
    ui.invoke_toggle_crop_borders();
    ui.invoke_set_mode(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_mode_index() == 0
                && ui.get_direction_index() == 0
                && ui.get_cover_single()
                && ui.get_crop_borders()
        }),
        "固定期间的修改应立即生效，实际 mode={} direction={} cover={} crop={}",
        ui.get_mode_index(),
        ui.get_direction_index(),
        ui.get_cover_single(),
        ui.get_crop_borders()
    );

    // 换一本书（测试 003）：仍是全局配置（平铺 / RTL / 封面不单独 / 不裁边）
    app.open_external_path(comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 3
                && !ui.get_book_pinned()
                && ui.get_mode_index() == 3
                && ui.get_direction_index() == 1
                && !ui.get_cover_single()
                && !ui.get_crop_borders()
        }),
        "固定只对那一本生效：换书仍用全局配置，实际 mode={} direction={} cover={} crop={}",
        ui.get_mode_index(),
        ui.get_direction_index(),
        ui.get_cover_single(),
        ui.get_crop_borders()
    );

    // 重开 wide_comic：固定值赢过全局
    app.open_external_path(wide_comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 6
                && ui.get_book_pinned()
                && ui.get_mode_index() == 0
                && ui.get_direction_index() == 0
                && ui.get_cover_single()
                && ui.get_crop_borders()
        }),
        "重开本书应使用固定值（单页 / LTR / 封面单独 / 裁边），实际 mode={} direction={} cover={} crop={} pinned={}",
        ui.get_mode_index(),
        ui.get_direction_index(),
        ui.get_cover_single(),
        ui.get_crop_borders(),
        ui.get_book_pinned()
    );

    // 取消固定：立即回到全局（平铺 / RTL / 封面不单独 / 不裁边）
    ui.invoke_set_book_pinned(false);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            !ui.get_book_pinned()
                && ui.get_mode_index() == 3
                && ui.get_direction_index() == 1
                && !ui.get_cover_single()
                && !ui.get_crop_borders()
        }),
        "取消固定应立即恢复全局配置，实际 mode={} direction={} cover={} crop={}",
        ui.get_mode_index(),
        ui.get_direction_index(),
        ui.get_cover_single(),
        ui.get_crop_borders()
    );
    // 再重开一次：取消也落库了（仍跟随全局）
    app.open_external_path(wide_comic.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 6
                && !ui.get_book_pinned()
                && ui.get_mode_index() == 3
                && ui.get_direction_index() == 1
        }),
        "取消固定后重开也跟随全局，实际 mode={} direction={} pinned={}",
        ui.get_mode_index(),
        ui.get_direction_index(),
        ui.get_book_pinned()
    );

    // ── 全屏不显示顶部工具栏与底部 bar（用户 2026-10-01）──
    // 规则：进全屏即隐藏（顶部 + 底部一起），⌘⇧T / 菜单「显示/隐藏工具栏」可临时唤出，
    // 回窗口模式自动恢复显示。
    ui.invoke_toggle_fullscreen();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_fullscreen() && !ui.get_show_toolbar()
        }),
        "进全屏应把工具栏与底栏一起收掉，实际 fullscreen={} show_toolbar={}",
        ui.get_fullscreen(),
        ui.get_show_toolbar()
    );
    ui.invoke_toggle_toolbar();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_show_toolbar()),
        "全屏下 ⌘⇧T 应能临时唤出工具栏与底栏"
    );
    ui.invoke_toggle_toolbar();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| !ui.get_show_toolbar()),
        "再按一次重新收起"
    );
    // 鼠标出口（用户 2026-10-04）：屏幕最顶端的 4px 热区被指针碰到 → 临时唤出工具栏；
    // 已经显示时再碰到不会把它切没（与 ⌘⇧T 的「切换」语义区分开）。
    ui.invoke_hot_zone_reached();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_show_toolbar()),
        "全屏下顶部热区应能唤出工具栏"
    );
    ui.invoke_hot_zone_reached();
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        ui.get_show_toolbar(),
        "热区只负责唤出，重复触发不应把工具栏切没（fullscreen={} show={}）",
        ui.get_fullscreen(),
        ui.get_show_toolbar()
    );
    ui.invoke_toggle_fullscreen();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            !ui.get_fullscreen() && ui.get_show_toolbar()
        }),
        "回窗口模式应恢复显示这两条 bar"
    );
    // 窗口模式下热区不存在（Slint 里按 fullscreen 条件实例化）：手动收起后不该被它唤起
    ui.invoke_toggle_toolbar();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| !ui.get_show_toolbar()),
        "窗口模式手动收起工具栏"
    );
    ui.invoke_hot_zone_reached();
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        !ui.get_show_toolbar(),
        "窗口模式下热区调用应该是空操作（show={}）",
        ui.get_show_toolbar()
    );
    ui.invoke_toggle_toolbar();
    std::thread::sleep(Duration::from_millis(80));

    // ── 加密压缩包密码（docs/04 §3/§9）：ZipCrypto CBZ → 弹密码框；
    //    错密码可重试，连续 3 次停止；随后用对密码正常打开 ──
    let locked = temp.path().join("locked.cbz");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic-locked.cbz"),
        &locked,
    )
    .expect("复制加密夹具");

    app.open_external_path(locked.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| ui
            .get_show_password_dialog()),
        "打开加密 CBZ 应弹出密码弹窗"
    );
    assert!(
        ui.get_password_file_name().contains("locked.cbz"),
        "弹窗要显示文件名，实际 {}",
        ui.get_password_file_name()
    );

    // 错密码可重试：确认后弹窗留着并给出提示（连续 3 次之前的两次）
    for attempt in 1..=2 {
        ui.set_password_text(slint::SharedString::from("wrong"));
        ui.invoke_confirm_password();
        assert!(
            wait_until_ui(&ui, Duration::from_secs(20), |ui| {
                ui.get_show_password_dialog() && !ui.get_password_status().is_empty()
            }),
            "第 {attempt} 次错密码应留在弹窗并给出提示"
        );
    }
    // 第 3 次错密码：按 docs/04 §9 停止（不再弹窗，给一条提示）
    ui.set_password_text(slint::SharedString::from("wrong"));
    ui.invoke_confirm_password();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            !ui.get_show_password_dialog() && ui.get_toast_text().contains("停止")
        }),
        "连续 3 次错密码后应停止并提示，实际弹窗={} 提示={}",
        ui.get_show_password_dialog(),
        ui.get_toast_text()
    );

    // 重新打开（错误计数从头开始）：对密码正常打开
    app.open_external_path(locked.clone());
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| ui
            .get_show_password_dialog()),
        "再次打开加密 CBZ 应重新弹密码弹窗"
    );
    ui.set_password_text(slint::SharedString::from("kwcomic"));
    ui.invoke_confirm_password();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| {
            !ui.get_show_password_dialog() && ui.get_page_count() == 2
        }),
        "对密码后应打开加密 CBZ，实际 {} 页",
        ui.get_page_count()
    );

    // ── 多窗口（docs/17 #17）：新窗口打开另一本，两扇窗各自独立；关一扇不影响另一扇 ──
    let count_before = comic_suite_desktop::reader::open_window_count();
    let (second_ui, _second_app) = comic_suite_desktop::reader::open_new_window(
        &window_manager,
        &data_root,
        &cache_root,
        Some((wide_comic.clone(), None)),
    )
    .expect("应能开新窗口");
    assert_eq!(
        comic_suite_desktop::reader::open_window_count(),
        count_before + 1,
        "窗口计数应 +1"
    );
    assert!(
        wait_until_ui(&second_ui, Duration::from_secs(30), |ui| {
            ui.get_page_count() == 6
        }),
        "新窗口应打开 6 页那本，实际 {}",
        second_ui.get_page_count()
    );
    assert_eq!(
        ui.get_page_count(),
        2,
        "主窗口内容不应被新窗口影响（还是加密 CBZ 的 2 页）"
    );
    // 关掉新窗口：主窗口还在，事件循环不退（计数减一）
    second_ui.invoke_close_window();
    assert_eq!(
        comic_suite_desktop::reader::open_window_count(),
        count_before,
        "关一扇窗只减一"
    );
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(ui.get_page_count(), 2, "主窗口应保持可用");

    // ── 拖动进度条后裸键仍可用（用户 2026-10-13 反馈：拖完底部进度条快捷键全失效）──
    // 根因：Slint 的 Slider 在按下时会把键盘焦点抢进自己的 FocusScope
    // （std-widgets slider-base.slint 的 `focus-scope.focus()`），页面的 keys FocusScope
    // 收不到裸键 → 快捷键全失效。
    ui.invoke_set_mode(0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| {
            ui.get_mode_index() == 0 && !ui.get_page_loading()
        }),
        "切到单页模式准备复现"
    );
    // 先确认裸键本来就可用（焦点在页面 keys 上）
    ui.invoke_focus_keys();
    let mode_before = ui.get_mode_index();
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: SharedString::from("d"),
        });
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_mode_index() != mode_before
        }),
        "按键前应能用：d 应切换模式，实际还是 {}",
        ui.get_mode_index()
    );

    // 在底部进度条上按下 → 松开（Slint 的 Slider 会在这时把焦点抢走）
    let page_before_click = ui.get_page_index();
    // 坐标是逻辑像素：按窗口的物理尺寸 / 缩放因子换算（测试后端的缩放因子不保证是 1）
    let scale = ui.window().scale_factor().max(1.0);
    let logical = ui.window().size().to_logical(scale);
    let bar_x = logical.width / 2.0;
    let bar_y = logical.height - 23.0; // 底栏高 46，取垂直中心
    let bar_point = slint::LogicalPosition::new(bar_x, bar_y);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
            position: bar_point,
        });
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerPressed {
            position: bar_point,
            button: slint::platform::PointerEventButton::Left,
        });
    let dragged_point = slint::LogicalPosition::new(bar_x + 40.0, bar_y);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
            position: dragged_point,
        });
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position: dragged_point,
            button: slint::platform::PointerEventButton::Left,
        });
    std::thread::sleep(Duration::from_millis(120));
    assert!(ui.get_show_toolbar(), "底栏应可见（进度条才点得到）");
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), move |ui| {
            ui.get_page_index() != page_before_click
        }),
        "点击进度条中点应跳到另一页（否则事件没落在滑杆上，用例无效）：还是 {}",
        ui.get_page_index()
    );
    // 拖动之后再按一次裸键：应照常生效（用 d 切模式，断言最直接）
    let mode_before = ui.get_mode_index();
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: SharedString::from("d"),
        });
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), move |ui| {
            ui.get_mode_index() != mode_before
        }),
        "拖动进度条后裸键仍应可用：d 应切换模式，实际还是 {}",
        ui.get_mode_index()
    );
}
