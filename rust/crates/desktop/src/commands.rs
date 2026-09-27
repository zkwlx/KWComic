//! IPC 命令实现（薄逻辑，便于单测）。

use comic_core::error::{AppError, IpcError};
use comic_core::settings::SettingsSpec;
use comic_ipc::{AppInfo, PingResult, PlatformInfo, SettingKey, SettingValue, SettingsSetRequest};

use crate::platform;
use crate::state::{AppSettings, AppState};

/// `app_info` 命令。
pub fn app_info(state: &AppState) -> AppInfo {
    AppInfo {
        name: state.app_name.clone(),
        version: state.version.clone(),
        build: state.build.clone(),
        platform: PlatformInfo {
            os: platform::os_name(),
            arch: platform::arch(),
            os_version: platform::os_version(),
            app_data_dir: state.data_root.display().to_string(),
        },
    }
}

/// `ping` 命令（前端启动自检）。
pub fn ping(state: &AppState) -> PingResult {
    PingResult {
        ok: true,
        version: state.version.clone(),
    }
}

/// `settings_get` 命令：返回单个设置值。
pub fn settings_get(state: &AppState, key: SettingKey) -> Result<SettingValue, IpcError> {
    let settings = state.load_settings()?;
    Ok(read_setting(&settings, key))
}

/// `settings_set` 命令：写入单个设置值并持久化。
pub fn settings_set(state: &AppState, request: SettingsSetRequest) -> Result<(), IpcError> {
    let mut settings = state.load_settings()?;
    write_setting(&mut settings, request)?;
    settings.validate().map_err(AppError::InvalidInput)?;
    state.save_settings(&settings)?;
    Ok(())
}

fn read_setting(settings: &AppSettings, key: SettingKey) -> SettingValue {
    match key {
        SettingKey::Language => SettingValue::Text(settings.language.clone()),
        SettingKey::ThemeMode => SettingValue::Text(settings.theme_mode.clone()),
        SettingKey::BackgroundColor => SettingValue::Text(settings.background_color.clone()),
        SettingKey::PrefetchPages => SettingValue::Number(f64::from(settings.prefetch_pages)),
        SettingKey::MemoryBudgetMb => SettingValue::Number(f64::from(settings.memory_budget_mb)),
        SettingKey::PageCacheMb => SettingValue::Number(f64::from(settings.page_cache_mb)),
        SettingKey::ImageFiltersDefault => {
            SettingValue::Text(settings.image_filters_default.clone())
        }
        SettingKey::ThumbnailFlowSoftware => {
            SettingValue::Boolean(settings.thumbnail_flow_software)
        }
        SettingKey::ThumbnailFlowPreset => {
            SettingValue::Text(settings.thumbnail_flow_preset.clone())
        }
        SettingKey::ContinuousMode => SettingValue::Text(settings.continuous_mode.clone()),
        SettingKey::Shortcuts => SettingValue::Text(settings.shortcuts.clone()),
        SettingKey::ImageScaling => SettingValue::Text(settings.image_scaling.clone()),
        SettingKey::ImageVsync => SettingValue::Boolean(settings.image_vsync),
        SettingKey::LowPerformanceMode => SettingValue::Boolean(settings.low_performance_mode),
        SettingKey::MetadataWritebackMode => {
            SettingValue::Text(settings.metadata_writeback_mode.clone())
        }
        SettingKey::ComicVineApiKey => SettingValue::Text(settings.comic_vine_api_key.clone()),
        SettingKey::LibraryBackgroundFromCover => {
            SettingValue::Boolean(settings.library_background_from_cover)
        }
        SettingKey::LibraryBackgroundOpacity => {
            SettingValue::Number(settings.library_background_opacity)
        }
        SettingKey::LibraryBackgroundBlur => SettingValue::Number(settings.library_background_blur),
        SettingKey::ThirdPartyReaderCommand => {
            SettingValue::Text(settings.third_party_reader_command.clone())
        }
        SettingKey::CloseToTray => SettingValue::Boolean(settings.close_to_tray),
        SettingKey::StartHidden => SettingValue::Boolean(settings.start_hidden),
        SettingKey::ServerBind => SettingValue::Text(settings.server_bind.clone()),
        SettingKey::ServerPort => SettingValue::Number(f64::from(settings.server_port)),
        SettingKey::ServerPairingRequired => {
            SettingValue::Boolean(settings.server_pairing_required)
        }
        SettingKey::ExternalArchiveFallback => {
            SettingValue::Boolean(settings.external_archive_fallback)
        }
    }
}

fn write_setting(settings: &mut AppSettings, request: SettingsSetRequest) -> Result<(), AppError> {
    match (request.key, request.value) {
        (SettingKey::Language, SettingValue::Text(value)) => settings.language = value,
        (SettingKey::ThemeMode, SettingValue::Text(value)) => settings.theme_mode = value,
        (SettingKey::ThumbnailFlowSoftware, SettingValue::Boolean(value)) => {
            settings.thumbnail_flow_software = value;
        }
        (SettingKey::ThumbnailFlowPreset, SettingValue::Text(value)) => {
            if !matches!(value.as_str(), "stripe" | "overlapped") {
                return Err(AppError::InvalidInput(format!("未知缩略图流预设: {value}")));
            }
            settings.thumbnail_flow_preset = value;
        }
        (SettingKey::ContinuousMode, SettingValue::Text(value)) => {
            if !matches!(value.as_str(), "normal" | "webtoon") {
                return Err(AppError::InvalidInput(format!("未知连续滚动模式: {value}")));
            }
            settings.continuous_mode = value;
        }
        (SettingKey::Shortcuts, SettingValue::Text(value)) => {
            crate::state::validate_shortcuts(&value).map_err(AppError::InvalidInput)?;
            settings.shortcuts = value;
        }
        (SettingKey::ImageScaling, SettingValue::Text(value)) => {
            if !matches!(value.as_str(), "nearest" | "bilinear" | "lanczos3") {
                return Err(AppError::InvalidInput(format!("未知缩放算法: {value}")));
            }
            settings.image_scaling = value;
        }
        (SettingKey::ImageVsync, SettingValue::Boolean(value)) => {
            settings.image_vsync = value;
        }
        (SettingKey::LowPerformanceMode, SettingValue::Boolean(value)) => {
            settings.low_performance_mode = value;
        }
        (SettingKey::ComicVineApiKey, SettingValue::Text(value)) => {
            settings.comic_vine_api_key = value.trim().to_string();
        }
        (SettingKey::LibraryBackgroundFromCover, SettingValue::Boolean(value)) => {
            settings.library_background_from_cover = value;
        }
        (SettingKey::LibraryBackgroundOpacity, SettingValue::Number(value)) => {
            settings.library_background_opacity = value;
        }
        (SettingKey::LibraryBackgroundBlur, SettingValue::Number(value)) => {
            settings.library_background_blur = value;
        }
        (SettingKey::ThirdPartyReaderCommand, SettingValue::Text(value)) => {
            settings.third_party_reader_command = value.trim().to_string();
        }
        (SettingKey::CloseToTray, SettingValue::Boolean(value)) => {
            settings.close_to_tray = value;
        }
        (SettingKey::StartHidden, SettingValue::Boolean(value)) => {
            settings.start_hidden = value;
        }
        (SettingKey::ServerBind, SettingValue::Text(value)) => {
            settings.server_bind = value.trim().to_string();
        }
        (SettingKey::ServerPort, SettingValue::Number(value)) => {
            let port = value as i64;
            if !(0..=65535).contains(&port) {
                return Err(AppError::InvalidInput(format!(
                    "端口必须在 0..=65535：{port}"
                )));
            }
            settings.server_port = port as u16;
        }
        (SettingKey::ServerPairingRequired, SettingValue::Boolean(value)) => {
            settings.server_pairing_required = value;
        }
        (SettingKey::ExternalArchiveFallback, SettingValue::Boolean(value)) => {
            settings.external_archive_fallback = value;
        }
        (SettingKey::MetadataWritebackMode, SettingValue::Text(value)) => {
            if !matches!(value.as_str(), "sidecar" | "skip") {
                return Err(AppError::InvalidInput(format!("未知写回模式: {value}")));
            }
            settings.metadata_writeback_mode = value;
        }
        (SettingKey::ImageFiltersDefault, SettingValue::Text(value)) => {
            crate::state::validate_filters_default(&value).map_err(AppError::InvalidInput)?;
            settings.image_filters_default = value;
        }
        (SettingKey::BackgroundColor, SettingValue::Text(value)) => {
            settings.background_color = value
        }
        (SettingKey::PrefetchPages, SettingValue::Number(value)) => {
            settings.prefetch_pages = as_u8(value, "prefetchPages")?;
        }
        (SettingKey::MemoryBudgetMb, SettingValue::Number(value)) => {
            settings.memory_budget_mb = as_u32(value, "memoryBudgetMb")?;
        }
        (SettingKey::PageCacheMb, SettingValue::Number(value)) => {
            settings.page_cache_mb = as_u32(value, "pageCacheMb")?;
        }
        (key, _) => {
            return Err(AppError::InvalidInput(format!(
                "设置 {key:?} 的值类型不匹配"
            )));
        }
    }
    Ok(())
}

fn as_u8(value: f64, field: &str) -> Result<u8, AppError> {
    if !(0.0..=255.0).contains(&value) || value.fract() != 0.0 {
        return Err(AppError::InvalidInput(format!(
            "{field} 必须是不大于 255 的整数"
        )));
    }
    Ok(value as u8)
}

fn as_u32(value: f64, field: &str) -> Result<u32, AppError> {
    if !(0.0..=f64::from(u32::MAX)).contains(&value) || value.fract() != 0.0 {
        return Err(AppError::InvalidInput(format!("{field} 必须是非负整数")));
    }
    Ok(value as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use comic_core::paths;
    use std::path::Path;

    fn state(dir: &Path) -> AppState {
        let data_root = paths::app_data_root(dir);
        AppState::new(
            "Comic Reader",
            "0.1.0",
            "dev",
            &data_root,
            paths::reader_settings_path(&data_root),
        )
    }

    #[test]
    fn app_info_reports_versions_and_platform() {
        let dir = tempfile::tempdir().expect("tempdir");
        let info = app_info(&state(dir.path()));
        assert_eq!(info.name, "Comic Reader");
        assert_eq!(info.version, "0.1.0");
        assert_eq!(info.build, "dev");
        assert_eq!(info.platform.os, std::env::consts::OS);
        assert!(info.platform.app_data_dir.ends_with("ComicSuite"));
    }

    #[test]
    fn ping_reports_ok() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            ping(&state(dir.path())),
            PingResult {
                ok: true,
                version: "0.1.0".into()
            }
        );
    }

    #[test]
    fn settings_round_trip_through_commands() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = state(dir.path());

        settings_set(
            &state,
            SettingsSetRequest {
                key: SettingKey::Language,
                value: SettingValue::Text("zh-CN".into()),
            },
        )
        .expect("写入失败");

        assert_eq!(
            settings_get(&state, SettingKey::Language).expect("读取失败"),
            SettingValue::Text("zh-CN".into())
        );
        assert_eq!(
            settings_get(&state, SettingKey::PrefetchPages).expect("读取失败"),
            SettingValue::Number(2.0)
        );
    }

    #[test]
    fn settings_set_rejects_wrong_value_type() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = state(dir.path());
        let err = settings_set(
            &state,
            SettingsSetRequest {
                key: SettingKey::Language,
                value: SettingValue::Number(1.0),
            },
        )
        .expect_err("类型不匹配应报错");
        assert_eq!(err.code, comic_core::error::ErrorCode::InvalidInput);
        assert_eq!(err.message_key, "errors.common.invalid_input");
    }

    #[test]
    fn settings_set_rejects_out_of_range_prefetch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = state(dir.path());
        let err = settings_set(
            &state,
            SettingsSetRequest {
                key: SettingKey::PrefetchPages,
                value: SettingValue::Number(99.0),
            },
        )
        .expect_err("越界应报错");
        assert_eq!(err.code, comic_core::error::ErrorCode::InvalidInput);
    }
}
