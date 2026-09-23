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
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "system".into(),
            theme_mode: "system".into(),
            background_color: "#202020".into(),
            prefetch_pages: 2,
            memory_budget_mb: 768,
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
        if !matches!(
            self.theme_mode.as_str(),
            "system" | "light" | "dark" | "custom"
        ) {
            return Err(format!("未知主题模式: {}", self.theme_mode));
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

#[cfg(test)]
mod tests {
    use super::*;
    use comic_core::paths;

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
