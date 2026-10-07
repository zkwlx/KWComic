//! 自定义主题（`docs/07` §6.2）集成测试：
//! 启动按 `theme.custom` 覆盖 token / `basedOn` 定深浅；设置对话框编辑器保存与清除。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_suite_desktop::settings::{AppScope, SettingKey, SettingValue, Settings};
use comic_suite_desktop::{AppWindow, Theme, library::app::App};
use slint::{ComponentHandle, Model};

/// 造一个带自定义主题的设置（`theme.mode = custom`）。
fn settings_with_custom_theme(data_root: &std::path::Path) -> Settings {
    let mut settings = Settings::load(AppScope::Library, data_root);
    let json = serde_json::json!({
        "schema": 1,
        "name": "测试",
        "appliesTo": "library",
        "basedOn": "light",
        "tokens": { "--cs-bg": "#123456", "--cs-accent": "#ABCDEF", "--cs-reader-bg": "#000000" }
    })
    .to_string();
    settings
        .set(SettingKey::ThemeCustom, SettingValue::Text(json))
        .expect("写 theme.custom");
    settings
        .set(SettingKey::ThemeMode, SettingValue::Text("custom".into()))
        .expect("切到 custom");
    settings
}

#[test]
fn custom_theme_applies_at_startup_and_editor_saves() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let settings = settings_with_custom_theme(&data_root);

    let ui = AppWindow::new().expect("创建书库窗口");
    let app = App::new(&ui, settings, data_root.clone());
    // 启动即可见（tests 构造的 App 走的是同一个 apply_settings 路径）
    let theme = ui.global::<Theme>();
    assert_eq!(
        theme.get_bg(),
        slint::Color::from_rgb_u8(0x12, 0x34, 0x56),
        "theme.custom 的 --cs-bg 要覆盖默认背景"
    );
    assert_eq!(
        theme.get_accent(),
        slint::Color::from_rgb_u8(0xab, 0xcd, 0xef)
    );
    assert!(!ui.get_dark_mode(), "basedOn = light 时用浅色基底");
    assert_eq!(ui.get_theme_index(), 3, "设置对话框要选中「自定义」");
    assert_eq!(
        ui.get_theme_custom_rows().row_count(),
        comic_suite_desktop::common::theme::TOKEN_KEYS.len(),
        "编辑器行模型要有全部 token"
    );

    // 编辑器：改一个 token → 保存 → 落盘（schema/name/tokens 都对得上）
    ui.invoke_edit_theme_token(0, slint::SharedString::from("#0A0B0C"));
    let row = ui.get_theme_custom_rows().row_data(0).expect("第一行");
    assert_eq!(row.swatch, slint::Color::from_rgb_u8(0x0a, 0x0b, 0x0c));
    ui.invoke_save_theme_custom();
    let saved = Settings::load(AppScope::Library, &data_root);
    let parsed =
        comic_suite_desktop::common::theme::parse(&saved.value().theme_custom).expect("解析");
    let parsed = parsed.expect("应有自定义主题");
    assert_eq!(saved.value().theme_mode, "custom");
    assert!(!parsed.based_on_dark, "编辑器保持 basedOn = light");
    assert_eq!(
        parsed.tokens[0],
        ("--cs-bg", [0x0a, 0x0b, 0x0c]),
        "第一个 token 是刚才改的背景"
    );

    // 非法颜色：保存被拒绝（设置不落盘）
    ui.invoke_edit_theme_token(1, slint::SharedString::from("#12"));
    ui.invoke_save_theme_custom();
    let after = Settings::load(AppScope::Library, &data_root);
    let parsed_after = comic_suite_desktop::common::theme::parse(&after.value().theme_custom)
        .expect("解析")
        .expect("仍有自定义主题");
    assert_eq!(
        parsed_after.tokens, parsed.tokens,
        "非法输入不该改到已保存的主题"
    );

    // 「恢复默认主题」：清空 theme.custom 并回到跟随系统
    ui.invoke_clear_theme_custom();
    let cleared = Settings::load(AppScope::Library, &data_root);
    assert_eq!(cleared.value().theme_custom, "");
    assert_eq!(cleared.value().theme_mode, "system");
    let _ = app;
}
