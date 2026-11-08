//! 重复文件管理（LIB-29，2026-10-16 重做）的交互回归：
//! - 独立窗口 + 行内封面；
//! - 只有「删除」一种勾选，每组至少留一份（保护位勾选框禁用，直接调用也拦住）；
//! - 批量策略（全不选 / 按推荐）；
//! - 「删除选中的 N 部…」的二次确认（只验证确认流程，不真的删文件）。
//!
//! 为什么单独一个测试文件：Slint 测试后端每个进程只能初始化一次（装全局 platform），
//! 文件级隔离 = 进程级隔离。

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

/// 写一个只有一页的 CBZ（内容随 `tag` 变化，用来制造 / 避开重复）。
fn write_cbz(path: &Path, tag: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(64, 96, image::Rgba([tag, 90, 40, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

#[test]
fn duplicates_window_single_checkbox_and_confirmed_delete() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    // 同一份内容的三份副本（一次扫描入库）+ 一本无关的书
    write_cbz(&library_root.join("样书 001.cbz"), 10);
    write_cbz(&library_root.join("样书 001 - 副本 A.cbz"), 10);
    write_cbz(&library_root.join("样书 001 - 副本 B.cbz"), 10);
    write_cbz(&library_root.join("别的书.cbz"), 200);
    {
        let store = LibraryStore::create(&library_root, "重复测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 4, "首扫应入库 4 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let app = App::new(&ui, settings, data_root.clone());
    // 主窗口保持显示：测试后端在"零可见窗口"时 run_event_loop 会直接返回
    ui.show().expect("显示主窗口");
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until(Duration::from_secs(15), {
            let ui = ui.as_weak();
            move || ui.upgrade().is_some_and(|ui| ui.get_total_count() == 4)
        }),
        "打开库后应有 4 部漫画"
    );

    // ① 打开独立窗口：1 个组头 + 3 份副本，副本行封面异步补齐
    ui.invoke_open_duplicates();
    assert!(
        wait_until(Duration::from_secs(20), {
            let app = app.clone();
            move || app.duplicates_window().is_some()
        }),
        "「重复」应打开独立窗口"
    );
    let window = app.duplicates_window().expect("重复文件管理窗口");
    assert!(
        wait_until(Duration::from_secs(20), {
            let window = window.as_weak();
            move || {
                window.upgrade().is_some_and(|window| {
                    let rows = window.get_duplicates_rows();
                    rows.row_count() == 4
                        && (0..rows.row_count())
                            .filter_map(|index| rows.row_data(index))
                            .any(|row| !row.first && row.cover.size().width > 0)
                })
            }
        }),
        "重复窗口应有 1 个组头 + 3 份副本，并补上封面"
    );
    // 默认勾选：保留建议项，其余 2 份标为待删
    assert_eq!(
        window.get_duplicates_pending_count(),
        2,
        "默认应勾选 2 份待删，实际 {}",
        window.get_duplicates_pending_count()
    );
    let copy_ids: Vec<i32> = (0..window.get_duplicates_rows().row_count())
        .filter_map(|index| window.get_duplicates_rows().row_data(index))
        .filter(|row| !row.first)
        .map(|row| row.comic_id)
        .collect();
    let keeper_id = (0..window.get_duplicates_rows().row_count())
        .filter_map(|index| window.get_duplicates_rows().row_data(index))
        .find(|row| !row.first && row.last_keep)
        .expect("应有一份保留位")
        .comic_id;

    // ② 勾选保护位会被拦住（每组至少留一份），勾选数不变
    window.invoke_toggle_remove(keeper_id);
    assert_eq!(
        window.get_duplicates_pending_count(),
        2,
        "勾选最后一份保留位应被拦住"
    );
    assert!(
        window.get_duplicates_status().contains("至少保留一份"),
        "应提示每组至少保留一份，实际「{}」",
        window.get_duplicates_status()
    );

    // ③ 取消一份勾选 → 待删变 1；批量「全不选」→ 0；「按推荐勾选」→ 回到 2
    let checked_id = copy_ids
        .iter()
        .copied()
        .find(|id| *id != keeper_id)
        .expect("应有可勾选的副本");
    // 勾选变化只能原位更新 VecModel；替换模型会让 ListView 丢失滚动位置。
    let model_before_toggle = window.get_duplicates_rows();
    window.invoke_toggle_remove(checked_id);
    assert_eq!(window.get_duplicates_pending_count(), 1);
    assert_eq!(
        window.get_duplicates_rows(),
        model_before_toggle,
        "手动勾选不得替换行模型（否则列表会跳位）"
    );
    window.invoke_apply_strategy(3);
    assert_eq!(
        window.get_duplicates_pending_count(),
        0,
        "「全不选」后不应再勾选任何副本"
    );
    window.invoke_apply_strategy(0);
    assert_eq!(
        window.get_duplicates_rows(),
        model_before_toggle,
        "批量策略也应原位更新行模型"
    );
    assert_eq!(
        window.get_duplicates_pending_count(),
        2,
        "「按推荐勾选」应恢复默认勾选"
    );

    // ③b 点击另一份副本行：它直接成为唯一保留项，其它副本自动勾选删除。
    let model_before_keep = window.get_duplicates_rows();
    let new_keeper = copy_ids
        .iter()
        .copied()
        .find(|id| *id != keeper_id)
        .expect("应有另一份副本");
    window.invoke_keep_copy(new_keeper);
    assert_eq!(window.get_duplicates_pending_count(), 2);
    assert_eq!(
        window.get_duplicates_rows(),
        model_before_keep,
        "点行设为保留也不能替换模型"
    );
    let rows = window.get_duplicates_rows();
    let new_keeper_row = (0..rows.row_count())
        .filter_map(|index| rows.row_data(index))
        .find(|row| !row.first && row.comic_id == new_keeper)
        .expect("新保留项");
    assert!(new_keeper_row.last_keep && !new_keeper_row.remove);
    window.invoke_apply_strategy(0);

    // ④ 删除要二次确认：确认文案给出份数 / 组数；取消后什么都不发生
    window.invoke_request_delete_selected();
    assert!(window.get_duplicates_confirm_visible(), "应弹出二次确认");
    let confirm_text = window.get_duplicates_confirm_text();
    assert!(
        confirm_text.contains("2 份") && confirm_text.contains("1 组"),
        "确认文案应给出份数与组数，实际「{confirm_text}」"
    );
    window.invoke_cancel_delete_selected();
    assert!(
        !window.get_duplicates_confirm_visible(),
        "取消后确认框应关闭"
    );
    for name in [
        "样书 001.cbz",
        "样书 001 - 副本 A.cbz",
        "样书 001 - 副本 B.cbz",
    ] {
        assert!(
            library_root.join(name).is_file(),
            "只走到确认/取消，不真的删文件：{name} 应该还在"
        );
    }

    // ⑤ 关闭只隐藏窗口；再打开复用同一窗口句柄
    window.invoke_close_window();
    ui.invoke_open_duplicates();
    assert!(
        wait_until(Duration::from_secs(20), {
            let window = window.as_weak();
            move || {
                window
                    .upgrade()
                    .is_some_and(|window| window.get_duplicates_rows().row_count() == 4)
            }
        }),
        "重新打开应复用同一窗口并重新列出重复组"
    );
}
