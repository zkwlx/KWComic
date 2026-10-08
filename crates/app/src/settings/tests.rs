// 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! 设置模块单元测试：`settings.json` 的兼容性契约（字段名/默认值与历史版本逐字段一致）。

use std::fs;

use comic_imaging::Filters;

use super::{AppScope, AppSettings, SettingKey, SettingValue, Settings, parse_filters};

/// 历史版本（已退役）的默认 `settings.json` 快照（逐字段核对过，保持兼容性期望）。
const LEGACY_DEFAULT_JSON: &str = r##"{
  "language": "system",
  "themeMode": "system",
  "backgroundColor": "#202020",
  "prefetchPages": 2,
  "memoryBudgetMb": 768,
  "pageCacheMb": 1024,
  "imageFiltersDefault": "",
  "thumbnailFlowSoftware": false,
  "thumbnailFlowPreset": "stripe",
  "continuousMode": "normal",
  "shortcuts": "",
  "imageScaling": "lanczos3",
  "imageVsync": true,
  "lowPerformanceMode": false,
  "metadataWritebackMode": "sidecar",
  "comicVineApiKey": "",
  "libraryBackgroundFromCover": false,
  "libraryBackgroundOpacity": 0.35,
  "libraryBackgroundBlur": 24.0,
  "thirdPartyReaderCommand": "",
  "serverBind": "127.0.0.1",
  "serverPort": 8737,
  "serverPairingRequired": true,
  "externalArchiveFallback": false
}"##;

fn reader_settings(data_root: &std::path::Path) -> Settings {
    Settings::load(AppScope::Reader, data_root)
}

#[test]
fn defaults_keep_legacy_keys_and_add_view_prefs() {
    let legacy: serde_json::Value = serde_json::from_str(LEGACY_DEFAULT_JSON).expect("快照 JSON");
    let ours = serde_json::to_value(AppSettings::default()).expect("序列化默认值");
    let legacy_keys = legacy.as_object().expect("快照是对象");
    let our_keys = ours.as_object().expect("默认值是对象");
    for (key, value) in legacy_keys {
        assert_eq!(
            our_keys.get(key),
            Some(value),
            "历史键 {key} 必须保留且默认值不变"
        );
    }
    // 2026-09-29 起按 docs/03 §7.1 增加阅读偏好键；2026-10-04 增加 libraryCardTargetWidth
    // （缩略图大小滑块）；2026-10-06 增加 networkEnabled（Comic Vine 网络功能开关）；
    // 2026-10-07 增加 imageCropBorders（READ-32 自动裁白边）与 6 个放大镜默认值键
    // （magnifier*，`docs/03` §7.1）。除这几个之外不允许再漂移。
    assert_eq!(
        our_keys.len(),
        legacy_keys.len() + 22,
        "新增键只能是这四个阅读偏好 + libraryCardTargetWidth + networkEnabled + 四个扫描键 + imageCropBorders + imageSplitWidePages + 六个 magnifier 默认值 + singleInstance + mouseMode + themeCustom + checkOnStart"
    );
    assert_eq!(
        our_keys.get("imageCropBorders"),
        Some(&serde_json::Value::Bool(false)),
        "自动裁白边默认关闭"
    );
    assert_eq!(
        our_keys.get("networkEnabled"),
        Some(&serde_json::Value::Bool(true)),
        "网络功能默认开启"
    );
    assert_eq!(
        our_keys.get("updateOnStartup"),
        Some(&serde_json::Value::Bool(true)),
        "启动时更新默认开启"
    );
    assert_eq!(
        our_keys
            .get("scanSchedule")
            .and_then(|value| value.as_str()),
        Some("off"),
        "定时扫描默认关闭"
    );
    assert_eq!(
        our_keys
            .get("libraryCardTargetWidth")
            .and_then(|value| value.as_f64()),
        Some(150.0)
    );
    assert_eq!(
        our_keys.get("viewMode").and_then(|value| value.as_str()),
        Some("double")
    );
    assert_eq!(
        our_keys.get("fullscreenOnStart"),
        Some(&serde_json::Value::Bool(false))
    );
    assert_eq!(
        our_keys
            .get("readingDirection")
            .and_then(|value| value.as_str()),
        Some("leftToRight")
    );
    assert_eq!(
        our_keys.get("showCoverSingle"),
        Some(&serde_json::Value::Bool(true))
    );
}

#[test]
fn view_mode_and_fullscreen_persist() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    settings
        .set(SettingKey::ViewMode, SettingValue::Text("tile".into()))
        .expect("写入 viewMode");
    settings
        .set(SettingKey::FullscreenOnStart, SettingValue::Flag(true))
        .expect("写入 fullscreenOnStart");

    let reloaded = reader_settings(dir.path());
    assert_eq!(reloaded.value().view_mode, "tile");
    assert!(reloaded.value().fullscreen_on_start, "全屏状态应落盘");
}

/// 放大镜默认值（`docs/17` #23：「放大镜默认值」设置入口）：默认值 / 落盘 / 越界拒绝。
#[test]
fn magnifier_defaults_persist_and_validate() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    {
        let value = settings.value();
        assert!(!value.magnifier_enabled, "默认不在启动时开启");
        assert_eq!(value.magnifier_shape, "rectangle");
        assert!(value.magnifier_ring);
        assert_eq!(value.magnifier_width, 220.0);
        assert_eq!(value.magnifier_zoom, 2.0);
        assert!(value.magnifier_edge_ease);
    }

    settings
        .set(SettingKey::MagnifierEnabled, SettingValue::Flag(true))
        .expect("默认开关");
    settings
        .set(
            SettingKey::MagnifierShape,
            SettingValue::Text("circle".into()),
        )
        .expect("默认形状");
    settings
        .set(SettingKey::MagnifierRing, SettingValue::Flag(true))
        .expect("外环");
    settings
        .set(SettingKey::MagnifierWidth, SettingValue::Number(300.0))
        .expect("默认尺寸");
    settings
        .set(SettingKey::MagnifierZoom, SettingValue::Number(3.5))
        .expect("默认倍数");
    settings
        .set(SettingKey::MagnifierEdgeEase, SettingValue::Flag(false))
        .expect("边缘缓动");

    let reloaded = reader_settings(dir.path());
    let value = reloaded.value();
    assert!(value.magnifier_enabled);
    assert_eq!(value.magnifier_shape, "circle");
    assert!(value.magnifier_ring);
    assert_eq!(value.magnifier_width, 300.0);
    assert_eq!(value.magnifier_zoom, 3.5);
    assert!(!value.magnifier_edge_ease, "边缘缓动应落盘");

    // 未知形状 / 越界尺寸与倍数：拒绝且内存值不变
    assert!(
        settings
            .set(
                SettingKey::MagnifierShape,
                SettingValue::Text("star".into())
            )
            .is_err(),
        "未知形状应被拒绝"
    );
    for bad in [60.0, 500.0, 260.5] {
        assert!(
            settings
                .set(SettingKey::MagnifierWidth, SettingValue::Number(bad))
                .is_err(),
            "尺寸 {bad} 应被拒绝（120–420 的整数）"
        );
    }
    for bad in [1.0, 9.0] {
        assert!(
            settings
                .set(SettingKey::MagnifierZoom, SettingValue::Number(bad))
                .is_err(),
            "倍数 {bad} 应被拒绝（1.5–8）"
        );
    }
    assert_eq!(settings.value().magnifier_width, 300.0);
    assert_eq!(settings.value().magnifier_zoom, 3.5);
}

#[test]
fn mouse_mode_defaults_to_click_zones_and_validates() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    assert_eq!(
        settings.value().mouse_mode,
        "clickZones",
        "默认点左右半边翻页（docs/03 §7.1）"
    );
    settings
        .set(SettingKey::MouseMode, SettingValue::Text("buttons".into()))
        .expect("切到 buttons");
    assert_eq!(
        reader_settings(dir.path()).value().mouse_mode,
        "buttons",
        "鼠标模式应落盘"
    );
    assert!(
        settings
            .set(SettingKey::MouseMode, SettingValue::Text("gesture".into()))
            .is_err(),
        "未知模式应被拒绝"
    );
    assert_eq!(settings.value().mouse_mode, "buttons", "拒绝后内存值不变");
}

#[test]
fn check_on_start_defaults_on_and_persists_the_switch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    assert!(
        settings.value().check_on_start,
        "启动检查更新默认开（docs/03 §7.1 updates.checkOnStart）"
    );
    settings
        .set(SettingKey::CheckOnStart, SettingValue::Flag(false))
        .expect("关掉启动检查更新");
    assert!(
        !reader_settings(dir.path()).value().check_on_start,
        "开关应落盘（启动路径读它决定要不要查 GitHub Releases）"
    );
}

#[test]
fn single_instance_defaults_on_and_persists_the_switch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    assert!(
        settings.value().single_instance,
        "单实例默认开（docs/03 §7.1）"
    );
    settings
        .set(SettingKey::SingleInstance, SettingValue::Flag(false))
        .expect("关掉单实例");
    assert!(
        !reader_settings(dir.path()).value().single_instance,
        "开关应落盘（下次启动读它决定是否抢打开通道）"
    );
}

#[test]
fn scan_settings_validate_range_and_shape() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = Settings::load(AppScope::Library, dir.path());
    assert!(settings.value().update_on_startup, "启动时更新默认开");
    assert_eq!(settings.value().scan_schedule, "off");

    settings
        .set(
            SettingKey::ScanSchedule,
            SettingValue::Text("interval".into()),
        )
        .expect("interval");
    assert!(
        settings
            .set(
                SettingKey::ScanSchedule,
                SettingValue::Text("hourly".into())
            )
            .is_err(),
        "非法计划应被拒"
    );
    assert!(
        settings
            .set(SettingKey::ScanIntervalMinutes, SettingValue::Number(1.0))
            .is_err(),
        "过小的间隔应被拒"
    );
    settings
        .set(SettingKey::ScanIntervalMinutes, SettingValue::Number(120.0))
        .expect("120 分钟");
    assert!(
        settings
            .set(
                SettingKey::ScanDailyTime,
                SettingValue::Text("25:00".into())
            )
            .is_err(),
        "非法时刻应被拒"
    );
    settings
        .set(
            SettingKey::ScanDailyTime,
            SettingValue::Text("04:30".into()),
        )
        .expect("04:30");
    let reloaded = Settings::load(AppScope::Library, dir.path());
    assert_eq!(reloaded.value().scan_interval_minutes, 120);
    assert_eq!(reloaded.value().scan_daily_time, "04:30");
}

#[test]
fn view_mode_rejects_unknown_value() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    assert!(
        settings
            .set(SettingKey::ViewMode, SettingValue::Text("grid".into()))
            .is_err(),
        "书库的 grid 不是阅读模式"
    );
    assert_eq!(settings.value().view_mode, "double", "非法值不得污染内存");
}

#[test]
fn direction_and_cover_single_persist() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    settings
        .set(
            SettingKey::ReadingDirection,
            SettingValue::Text("rightToLeft".into()),
        )
        .expect("写入 readingDirection");
    settings
        .set(SettingKey::ShowCoverSingle, SettingValue::Flag(false))
        .expect("写入 showCoverSingle");

    let reloaded = reader_settings(dir.path());
    assert_eq!(reloaded.value().reading_direction, "rightToLeft");
    assert!(!reloaded.value().show_cover_single);
}

#[test]
fn reading_direction_rejects_unknown_value() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    assert!(
        settings
            .set(
                SettingKey::ReadingDirection,
                SettingValue::Text("upToDown".into())
            )
            .is_err()
    );
    assert_eq!(settings.value().reading_direction, "leftToRight");
}

#[test]
fn load_creates_default_file_when_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = reader_settings(dir.path());
    assert_eq!(settings.value().theme_mode, "system");
    let path = dir.path().join("reader/settings.json");
    assert!(path.is_file(), "首次加载应写入默认设置文件");
    let text = fs::read_to_string(&path).expect("读取");
    assert!(text.ends_with('\n'), "格式化输出便于用户手改");
}

#[test]
fn load_reads_file_and_save_preserves_untouched_keys() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("reader")).expect("建目录");
    let path = dir.path().join("reader/settings.json");
    // 混入 POC 暂时没有功能、但必须原样保留的键（pageCacheMb / serverPort / language）
    let mut value: serde_json::Value = serde_json::from_str(LEGACY_DEFAULT_JSON).expect("快照");
    value["themeMode"] = serde_json::json!("dark");
    value["pageCacheMb"] = serde_json::json!(2048);
    value["serverPort"] = serde_json::json!(9999);
    value["language"] = serde_json::json!("en");
    fs::write(&path, serde_json::to_string_pretty(&value).expect("序列化")).expect("写入");

    let mut settings = reader_settings(dir.path());
    assert_eq!(settings.value().theme_mode, "dark");
    assert_eq!(settings.value().page_cache_mb, 2048);

    settings
        .set(SettingKey::ThemeMode, SettingValue::Text("light".into()))
        .expect("写入主题");

    let written: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("读取")).expect("解析");
    assert_eq!(written["themeMode"], serde_json::json!("light"));
    assert_eq!(written["pageCacheMb"], serde_json::json!(2048));
    assert_eq!(written["serverPort"], serde_json::json!(9999));
    assert_eq!(written["language"], serde_json::json!("en"));
}

#[test]
fn set_persists_and_reloads() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    settings
        .set(
            SettingKey::ImageScaling,
            SettingValue::Text("bilinear".into()),
        )
        .expect("写入缩放算法");
    settings
        .set(SettingKey::PrefetchPages, SettingValue::Number(4.0))
        .expect("写入预取页数");

    let reloaded = reader_settings(dir.path());
    assert_eq!(reloaded.value().image_scaling, "bilinear");
    assert_eq!(reloaded.value().prefetch_pages, 4);
}

#[test]
fn external_archive_fallback_persists() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    assert!(!settings.value().external_archive_fallback, "默认关闭");
    settings
        .set(
            SettingKey::ExternalArchiveFallback,
            SettingValue::Flag(true),
        )
        .expect("写入 externalArchiveFallback");
    let written: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(dir.path().join("reader/settings.json")).expect("读取"),
    )
    .expect("解析");
    assert_eq!(written["externalArchiveFallback"], serde_json::json!(true));
    let reloaded = reader_settings(dir.path());
    assert!(reloaded.value().external_archive_fallback);
}

#[test]
fn set_rejects_invalid_values_and_keeps_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    let path = dir.path().join("reader/settings.json");
    let before = fs::read_to_string(&path).expect("读取");

    let cases: [(SettingKey, SettingValue); 6] = [
        (SettingKey::ThemeMode, SettingValue::Text("rainbow".into())),
        (
            SettingKey::ImageScaling,
            SettingValue::Text("bicubic".into()),
        ),
        (SettingKey::PrefetchPages, SettingValue::Number(9.0)),
        (SettingKey::MemoryBudgetMb, SettingValue::Number(64.0)),
        (SettingKey::PageCacheMb, SettingValue::Number(9000.0)),
        (
            SettingKey::ContinuousMode,
            SettingValue::Text("webtoon2".into()),
        ),
    ];
    for (key, value) in cases {
        assert!(
            settings.set(key, value.clone()).is_err(),
            "{key:?} = {value:?} 应被拒绝"
        );
    }
    assert_eq!(
        fs::read_to_string(&path).expect("读取"),
        before,
        "非法值不落盘"
    );
    assert_eq!(settings.value().prefetch_pages, 2, "内存里的值也不应被污染");
}

#[test]
fn set_rejects_wrong_value_kind() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    assert!(
        settings
            .set(SettingKey::PrefetchPages, SettingValue::Text("many".into()))
            .is_err()
    );
    assert!(
        settings
            .set(SettingKey::BackgroundColor, SettingValue::Number(1.0))
            .is_err()
    );
}

#[test]
fn library_and_reader_use_separate_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let reader = Settings::load(AppScope::Reader, dir.path());
    let library = Settings::load(AppScope::Library, dir.path());
    assert!(reader.path().ends_with("reader/settings.json"));
    assert!(library.path().ends_with("library/settings.json"));
}

#[test]
fn corrupt_file_is_backed_up_and_recovered() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("reader")).expect("建目录");
    fs::write(dir.path().join("reader/settings.json"), b"{not json").expect("写入损坏文件");
    let settings = reader_settings(dir.path());
    assert_eq!(settings.value().theme_mode, "system");
    let backups: Vec<String> = fs::read_dir(dir.path().join("reader"))
        .expect("列目录")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| name.contains(".corrupt-"))
        .collect();
    assert_eq!(backups.len(), 1, "损坏文件应被备份：{backups:?}");
}

#[test]
fn filters_setting_round_trips() {
    assert_eq!(parse_filters("").expect("空串合法"), Filters::NONE);
    assert_eq!(parse_filters("b0c0g0").expect("零值合法"), Filters::NONE);
    let filters = parse_filters("b-10c0g20").expect("合法");
    assert_eq!(filters.brightness, -10);
    assert_eq!(filters.contrast, 0);
    assert_eq!(filters.gamma, 20);

    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    settings
        .set(
            SettingKey::ImageFiltersDefault,
            SettingValue::Text("b-10c0g20".into()),
        )
        .expect("默认滤镜应可写入");
    for bad in ["x10", "b101", "b10b20", "b", "b-", "b1.5"] {
        assert!(
            settings
                .set(
                    SettingKey::ImageFiltersDefault,
                    SettingValue::Text(bad.into())
                )
                .is_err(),
            "{bad} 应被拒绝"
        );
    }
}

#[test]
fn background_color_must_be_hex() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut settings = reader_settings(dir.path());
    settings
        .set(
            SettingKey::BackgroundColor,
            SettingValue::Text("#f2f0eb".into()),
        )
        .expect("合法颜色");
    for bad in ["f2f0eb", "#12345", "#gggggg", "rgb(1,2,3)"] {
        assert!(
            settings
                .set(SettingKey::BackgroundColor, SettingValue::Text(bad.into()))
                .is_err(),
            "{bad} 应被拒绝"
        );
    }
}
