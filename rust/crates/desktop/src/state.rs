//! 应用状态：设置、版本信息、数据目录。

use std::path::{Path, PathBuf};

use comic_core::error::AppError;
use comic_core::settings::{SettingsSpec, SettingsStore};
use serde::{Deserialize, Serialize};

/// 阅读器与书库共用的基础设置（后续按 `docs/03` 第 7 节扩展）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub language: String,
    pub theme_mode: String,
    pub background_color: String,
    pub prefetch_pages: u8,
    pub memory_budget_mb: u32,
    /// 磁盘交付缓存上限（MB，0 = 关闭并清空；默认 1024）。
    ///
    /// 把交付过的页面落盘，第二次打开同一本书、回看旧页时直接命中（见 `docs/04` 第 7 节）。
    /// 上限用来兜住缓存总量，避免无限增长吃满磁盘。
    pub page_cache_mb: u32,
    /// 新漫画默认图像调整值（`b-10c0g20` 形式；空串 = 不调整，见 READ-19）。
    pub image_filters_default: String,
    /// 缩略图流使用软件渲染（READ-13 的降级开关，重启后保持）。
    pub thumbnail_flow_software: bool,
    /// 缩略图流预设：`stripe`（默认）或 `overlapped`。
    pub thumbnail_flow_preset: String,
    /// 连续滚动呈现方式（READ-28）：`normal`（默认）或 `webtoon`。
    pub continuous_mode: String,
    /// 快捷键覆盖（M4-9）：动作 id → 键位的 JSON 对象；空串 = 全部默认。
    pub shortcuts: String,
    /// 缩放算法（M4-12）：`nearest`（快）/ `bilinear` / `lanczos3`（默认，最佳）。
    pub image_scaling: String,
    /// 连续滚动是否用合成层渲染（M4-12 的 `image.vsync`）。
    pub image_vsync: bool,
    /// 低性能设备模式（M4-12）：交付分辨率 -30%、关闭动画、缩略图流平铺。
    pub low_performance_mode: bool,
    /// 元数据写回模式（LIB-21）：`sidecar`（默认）/ `skip`。
    pub metadata_writeback_mode: String,
    /// Comic Vine API Key（LIB-24；空串 = 未配置）。
    pub comic_vine_api_key: String,
    /// 书库背景图用当前选中封面（LIB-37，默认关闭）。
    pub library_background_from_cover: bool,
    /// 背景图不透明度（0.05–0.8；太低看不清、太高影响前景可读性）。
    pub library_background_opacity: f64,
    /// 背景图模糊半径（px，0–40）。
    pub library_background_blur: f64,
    /// 第三方阅读器命令模板（LIB-34；必须含 `{comic_file_path}`，空串 = 未配置）。
    pub third_party_reader_command: String,
    /// 关闭窗口时最小化到托盘（LIB-35，默认关闭）。
    pub close_to_tray: bool,
    /// 启动时不显示主窗口（LIB-35，默认关闭）。
    pub start_hidden: bool,
    /// 库服务器监听地址（M7-1）。
    pub server_bind: String,
    /// 库服务器端口（M7-1；0 表示用默认端口）。
    pub server_port: u16,
    /// 库服务器是否要求配对码（M7-4，默认开启）。
    pub server_pairing_required: bool,
    /// 内置后端失败时退到系统 `7z`/`unrar`（M8-3，默认关闭）。
    pub external_archive_fallback: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "system".into(),
            theme_mode: "system".into(),
            background_color: "#202020".into(),
            prefetch_pages: 2,
            memory_budget_mb: 768,
            page_cache_mb: 1024,
            image_filters_default: String::new(),
            thumbnail_flow_software: false,
            thumbnail_flow_preset: "stripe".to_string(),
            continuous_mode: "normal".to_string(),
            shortcuts: String::new(),
            image_scaling: "lanczos3".to_string(),
            image_vsync: true,
            low_performance_mode: false,
            metadata_writeback_mode: "sidecar".to_string(),
            comic_vine_api_key: String::new(),
            library_background_from_cover: false,
            library_background_opacity: 0.35,
            library_background_blur: 24.0,
            third_party_reader_command: String::new(),
            close_to_tray: false,
            start_hidden: false,
            server_bind: "127.0.0.1".to_string(),
            server_port: 8737,
            server_pairing_required: true,
            external_archive_fallback: false,
        }
    }
}

impl SettingsSpec for AppSettings {
    fn validate(&self) -> Result<(), String> {
        if self.prefetch_pages > 8 {
            return Err("prefetchPages 必须在 0..=8".into());
        }
        if !(128..=8192).contains(&self.memory_budget_mb) {
            return Err("memoryBudgetMb 必须在 128..=8192".into());
        }
        if self.page_cache_mb > 8192 {
            return Err("pageCacheMb 必须在 0..=8192（0 = 关闭）".into());
        }
        if !matches!(
            self.theme_mode.as_str(),
            "system" | "light" | "dark" | "custom"
        ) {
            return Err(format!("未知主题模式: {}", self.theme_mode));
        }
        crate::state::validate_filters_default(&self.image_filters_default)?;
        if !matches!(self.thumbnail_flow_preset.as_str(), "stripe" | "overlapped") {
            return Err(format!("未知缩略图流预设: {}", self.thumbnail_flow_preset));
        }
        if !matches!(self.continuous_mode.as_str(), "normal" | "webtoon") {
            return Err(format!("未知连续滚动模式: {}", self.continuous_mode));
        }
        crate::state::validate_shortcuts(&self.shortcuts)?;
        if !matches!(
            self.image_scaling.as_str(),
            "nearest" | "bilinear" | "lanczos3"
        ) {
            return Err(format!("未知缩放算法: {}", self.image_scaling));
        }
        if !matches!(self.metadata_writeback_mode.as_str(), "sidecar" | "skip") {
            return Err(format!("未知写回模式: {}", self.metadata_writeback_mode));
        }
        if !(0.05..=0.8).contains(&self.library_background_opacity) {
            return Err("libraryBackgroundOpacity 必须在 0.05..=0.8".into());
        }
        if !(0.0..=40.0).contains(&self.library_background_blur) {
            return Err("libraryBackgroundBlur 必须在 0..=40".into());
        }
        Ok(())
    }
}

pub struct AppState {
    pub app_name: String,
    pub version: String,
    pub build: String,
    pub data_root: PathBuf,
    settings_path: PathBuf,
}

impl AppState {
    pub fn new(
        app_name: &str,
        version: &str,
        build: &str,
        data_root: impl Into<PathBuf>,
        settings_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            app_name: app_name.to_string(),
            version: version.to_string(),
            build: build.to_string(),
            data_root: data_root.into(),
            settings_path: settings_path.into(),
        }
    }

    pub fn settings_store(&self) -> SettingsStore {
        SettingsStore::new(self.settings_path.clone())
    }

    pub fn settings_path(&self) -> &Path {
        &self.settings_path
    }

    pub fn load_settings(&self) -> Result<AppSettings, AppError> {
        Ok(self.settings_store().load::<AppSettings>()?.value)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), AppError> {
        self.settings_store().save(settings)
    }
}

/// 校验默认图像调整值（与 `comic://` 的 `g=` 参数同一套语法）。
pub fn validate_filters_default(raw: &str) -> Result<(), String> {
    crate::protocol::url::parse_filters_str(raw).map(|_| ())
}

/// 校验快捷键覆盖（M4-9）：必须是「动作 id → 非空键位」的扁平 JSON 对象。
///
/// 键位内容由前端模型校验（含冲突检测），后端只挡住结构与体积明显异常的输入。
pub fn validate_shortcuts(raw: &str) -> Result<(), String> {
    const MAX_LENGTH: usize = 8 * 1024;
    if raw.trim().is_empty() {
        return Ok(());
    }
    if raw.len() > MAX_LENGTH {
        return Err("shortcuts 过大（应只保存与默认值不同的项）".to_string());
    }
    let parsed: serde_json::Value =
        serde_json::from_str(raw).map_err(|err| format!("shortcuts 不是合法 JSON: {err}"))?;
    let Some(object) = parsed.as_object() else {
        return Err("shortcuts 必须是 JSON 对象".to_string());
    };
    for (action_id, binding) in object {
        if action_id.trim().is_empty() {
            return Err("shortcuts 的动作 id 不能为空".to_string());
        }
        match binding.as_str() {
            Some(value) if !value.trim().is_empty() => {}
            _ => return Err(format!("shortcuts[{action_id}] 必须是非空键位字符串")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use comic_core::paths;

    #[test]
    fn background_settings_are_validated() {
        let defaults = AppSettings::default();
        assert!(!defaults.library_background_from_cover, "背景图默认关闭");
        assert!(defaults.validate().is_ok(), "默认值应通过校验");

        let too_high = AppSettings {
            library_background_opacity: 0.95,
            ..AppSettings::default()
        };
        assert!(too_high.validate().is_err(), "不透明度超上限应被拒绝");
        let too_blurry = AppSettings {
            library_background_blur: 120.0,
            ..AppSettings::default()
        };
        assert!(too_blurry.validate().is_err(), "模糊半径超上限应被拒绝");
    }

    #[test]
    fn page_cache_budget_is_validated() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.page_cache_mb, 1024, "磁盘缓存默认 1 GB");
        assert!(defaults.validate().is_ok());

        let disabled = AppSettings {
            page_cache_mb: 0,
            ..AppSettings::default()
        };
        assert!(disabled.validate().is_ok(), "0 = 关闭，必须允许");
        let too_large = AppSettings {
            page_cache_mb: 8193,
            ..AppSettings::default()
        };
        assert!(too_large.validate().is_err(), "超过 8 GB 应被拒绝");
    }

    #[test]
    fn image_filters_default_is_validated() {
        let valid = AppSettings {
            image_filters_default: "b10c-5g20".to_string(),
            ..AppSettings::default()
        };
        assert!(valid.validate().is_ok(), "合法调整串应通过校验");
        let invalid = AppSettings {
            image_filters_default: "x10".to_string(),
            ..AppSettings::default()
        };
        assert!(invalid.validate().is_err(), "非法调整串应被拒绝");
    }

    #[test]
    fn shortcuts_setting_is_validated() {
        assert!(validate_shortcuts("").is_ok(), "空串 = 全部默认");
        assert!(validate_shortcuts(r#"{"pageNext":"⌘J"}"#).is_ok());
        assert!(validate_shortcuts("not json").is_err());
        assert!(validate_shortcuts(r#"["pageNext"]"#).is_err());
        assert!(validate_shortcuts(r#"{"pageNext":""}"#).is_err());
        assert!(validate_shortcuts(r#"{"pageNext":5}"#).is_err());
        let oversized = format!(r#"{{"pageNext":"{}"}}"#, "x".repeat(9_000));
        assert!(
            validate_shortcuts(&oversized).is_err(),
            "过大的设置应被拒绝"
        );
    }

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
    fn defaults_are_valid() {
        assert!(AppSettings::default().validate().is_ok());
    }

    #[test]
    fn rejects_prefetch_pages_above_limit() {
        let settings = AppSettings {
            prefetch_pages: 9,
            ..AppSettings::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn rejects_unknown_theme_mode() {
        let settings = AppSettings {
            theme_mode: "neon".into(),
            ..AppSettings::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn load_creates_defaults_then_round_trips_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = state(dir.path());

        let defaults = state.load_settings().expect("首次加载应写默认值");
        assert_eq!(defaults, AppSettings::default());
        assert!(state.settings_path().exists());

        let changed = AppSettings {
            language: "zh-CN".into(),
            prefetch_pages: 4,
            ..defaults
        };
        state.save_settings(&changed).expect("保存失败");
        assert_eq!(state.load_settings().expect("重新加载失败"), changed);
    }

    #[test]
    fn app_state_exposes_versions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = state(dir.path());
        assert_eq!(state.app_name, "Comic Reader");
        assert_eq!(state.version, "0.1.0");
        assert_eq!(state.build, "dev");
        assert!(state.data_root.ends_with("ComicSuite"));
    }
}
