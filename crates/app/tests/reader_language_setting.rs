//! 阅读器「界面语言」设置（`docs/17` #23 / `docs/07` §7）集成测试：
//! 面板三档 → 落盘 → 提示重启；非法索引回落「跟随系统」。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use comic_reader_core::{ReaderStateStore, SessionManager};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{ReaderWindow, reader::app::App};
/// 跑一小段事件循环：toast 走 `invoke_from_event_loop` 回投，属性不是同步写好的。
fn pump(millis: u64) {
    let done = Rc::new(Cell::new(false));
    let flag = Rc::clone(&done);
    slint::Timer::single_shot(Duration::from_millis(millis), move || {
        flag.set(true);
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop().expect("事件循环");
    assert!(done.get(), "等待 {millis}ms 失败");
}

#[test]
fn reader_language_setting_persists_and_prompts_restart() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    let store = ReaderStateStore::open(comic_core::paths::reader_state_db_path(&data_root))
        .expect("状态库");
    let manager = Arc::new(SessionManager::new(Arc::new(store)));
    let settings = Settings::load(AppScope::Reader, &data_root);
    let ui = ReaderWindow::new().expect("创建阅读器窗口");
    let _app = App::new(&ui, manager, data_root.clone(), cache_root, settings);
    assert_eq!(ui.get_language_mode(), 0, "默认跟随系统");

    ui.invoke_set_language(2);
    assert_eq!(ui.get_language_mode(), 2, "选 English 要即时回显");
    pump(120);
    assert_eq!(
        ui.get_toast_text(),
        "界面语言已保存，重启后生效",
        "要提示重启（Slint 翻译是全局的）"
    );
    assert_eq!(
        Settings::load(AppScope::Reader, &data_root)
            .value()
            .language,
        "en",
        "语言要落盘，下次启动 i18n::apply 才读得到"
    );

    // 非法索引回到「跟随系统」（与 Language::from_index 同一口径）
    ui.invoke_set_language(9);
    assert_eq!(ui.get_language_mode(), 0);
    assert_eq!(
        Settings::load(AppScope::Reader, &data_root)
            .value()
            .language,
        "system"
    );
}
