//! 放大镜默认值设置（`docs/17` #23「放大镜默认值」/ `docs/03` §7.1 `magnifier.*`）集成测试：
//! 启动按 settings.json 初始化会话规格 → 面板改默认值 → 落盘并同步本次会话。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use comic_reader_core::{ReaderStateStore, SessionManager};
use comic_suite_desktop::settings::{AppScope, SettingKey, SettingValue, Settings};
use comic_suite_desktop::{ReaderWindow, reader::app::App};
use slint::ComponentHandle;

/// 造一个 `pages` 页的 CBZ（每页 40×60）。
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
fn magnifier_defaults_apply_at_startup_and_persist() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let cache_root = temp.path().join("cache");
    let comic = temp.path().join("放大镜 001.cbz");
    write_cbz(&comic, 2);

    // 模拟上一次运行保存的默认值：圆环、300px、3.5×、关边缘缓动、启动即开启
    let mut settings = Settings::load(AppScope::Reader, &data_root);
    settings
        .set(SettingKey::MagnifierEnabled, SettingValue::Flag(true))
        .expect("默认开启");
    settings
        .set(
            SettingKey::MagnifierShape,
            SettingValue::Text("circle".into()),
        )
        .expect("形状");
    settings
        .set(SettingKey::MagnifierRing, SettingValue::Flag(true))
        .expect("外环");
    settings
        .set(SettingKey::MagnifierWidth, SettingValue::Number(300.0))
        .expect("尺寸");
    settings
        .set(SettingKey::MagnifierZoom, SettingValue::Number(3.5))
        .expect("倍数");
    settings
        .set(SettingKey::MagnifierEdgeEase, SettingValue::Flag(false))
        .expect("边缘缓动");

    let store = ReaderStateStore::open(comic_core::paths::reader_state_db_path(&data_root))
        .expect("状态库");
    let manager = Arc::new(SessionManager::new(Arc::new(store)));
    let ui = ReaderWindow::new().expect("创建阅读器窗口");
    ui.window().set_size(slint::PhysicalSize::new(1280, 860));
    let app = App::new(
        &ui,
        manager,
        data_root.clone(),
        cache_root.clone(),
        settings,
    );

    // 启动：会话规格与面板回显都来自设置（测试后端的事件循环跑在调用线程）
    assert!(
        ui.get_show_magnifier(),
        "magnifierEnabled=true 应让会话默认开启"
    );
    assert_eq!(ui.get_magnifier_width(), 300.0, "默认尺寸 300px");
    assert_eq!(ui.get_magnifier_height(), 218.0, "高度按 220:160 推导");
    assert_eq!(ui.get_magnifier_shape(), 2, "circle + ring = 圆环");
    assert_eq!(ui.get_magnifier_zoom(), 3.5);
    assert!(!ui.get_magnifier_edge_ease());
    assert!(ui.get_magnifier_default_enabled(), "面板回显默认开关");
    assert_eq!(ui.get_magnifier_default_width(), 300.0);
    assert_eq!(ui.get_magnifier_default_shape(), 2);
    assert_eq!(ui.get_magnifier_default_zoom(), 3.5);
    assert!(!ui.get_magnifier_default_edge_ease());

    // 打开一部漫画（单页模式）：默认值只是「初始规格」，不因打开而漂移
    app.open_external_path(comic.clone());
    ui.invoke_set_mode(0);
    assert!(ui.get_show_magnifier(), "打开漫画后放大镜仍是开着的");
    assert_eq!(ui.get_magnifier_width(), 300.0);

    // 面板改默认值：落盘 + 同步本次会话（改完立刻生效）
    ui.invoke_set_magnifier_default_shape(0);
    ui.invoke_magnifier_default_size(-40);
    ui.invoke_magnifier_default_zoom_step(5);
    ui.invoke_toggle_magnifier_default_edge_ease();
    let saved = Settings::load(AppScope::Reader, &data_root).value().clone();
    assert_eq!(saved.magnifier_shape, "rectangle", "矩形只写 shape");
    assert!(!saved.magnifier_ring, "矩形不带外环");
    assert_eq!(saved.magnifier_width, 260.0, "300 − 40");
    assert_eq!(saved.magnifier_zoom, 4.0, "3.5 + 0.5");
    assert!(saved.magnifier_edge_ease);
    assert_eq!(ui.get_magnifier_width(), 260.0, "本次会话同步缩小");
    assert_eq!(ui.get_magnifier_shape(), 0);
    assert_eq!(ui.get_magnifier_zoom(), 4.0);
    assert!(ui.get_magnifier_edge_ease());

    // 关掉「启动时默认开启」：设置落盘，本次会话的镜片同步关闭
    ui.invoke_toggle_magnifier_default_enabled();
    assert!(!ui.get_show_magnifier(), "关默认开关会同步关掉当前镜片");
    assert!(
        !Settings::load(AppScope::Reader, &data_root)
            .value()
            .magnifier_enabled
    );
}
