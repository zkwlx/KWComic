//! 设置基础设施：读写同一份 `settings.json`（`docs/03` 第 7 节、`docs/12` GAP-P0-1）。
//!
//! 字段的角色（`AGENTS.md` 数据流约定）：
//! - **类型定义**：本模块的 [`AppSettings`]（JSON 是 camelCase 扁平对象，键表见 `docs/03` §7；
//!   两个应用共用同一份结构，缺字段会让另一方保存时把设置删掉）；
//! - **初始化**：首次启动由 `comic_core::settings::SettingsStore` 写入默认值（`Created`）；
//! - **唯一写入方**：本模块的 [`Settings::set`]（类型校验 → 文件级校验 → 原子落盘 → 更新内存缓存）；
//! - **消费方**：书库/阅读器的状态机在启动与设置面板回调里读 [`Settings::value`]；
//! - **暂未消费的键**：`imageVsync`（`shortcuts` 已由阅读器的快捷键模块消费，见 `docs/17` #6）
//!   仍没有消费方；它们**必须**留在结构体里：两个应用共用同一个 JSON 文件，
//!   结构体缺字段会让保存时把其它应用的设置悄悄删掉。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use comic_core::settings::{LoadStatus, SettingsSpec, SettingsStore};
use serde::{Deserialize, Serialize};

mod values;

pub use values::{
    format_filters, format_reading_direction, format_view_mode, parse_filters, parse_hex_color,
    parse_reading_direction, parse_view_mode,
};
use values::{validate_shortcuts, whole_number};

/// 设置文件属于哪个应用（两个应用各有一份，见 `docs/03` 第 7 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScope {
    Library,
    Reader,
}

impl AppScope {
    /// 设置文件路径。
    pub fn settings_path(self, data_root: &Path) -> PathBuf {
        match self {
            AppScope::Library => comic_core::paths::library_settings_path(data_root),
            AppScope::Reader => comic_core::paths::reader_settings_path(data_root),
        }
    }

    fn label(self) -> String {
        match self {
            AppScope::Library => crate::tr!("书库"),
            AppScope::Reader => crate::tr!("阅读器"),
        }
    }
}

/// 应用设置（与 `settings.json` 同形；默认值见 `docs/03` 第 7 节）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub language: String,
    pub theme_mode: String,
    /// 自定义主题（`theme.custom`，`docs/07` §6.2 的 JSON；空串 = 没有自定义）。
    pub theme_custom: String,
    pub background_color: String,
    pub prefetch_pages: u8,
    pub memory_budget_mb: u32,
    pub page_cache_mb: u32,
    /// 新漫画默认图像调整值（`b-10c0g20` 形式；空串 = 不调整，READ-19）。
    pub image_filters_default: String,
    pub thumbnail_flow_software: bool,
    /// `stripe`（默认）/ `overlapped`。
    pub thumbnail_flow_preset: String,
    /// 连续滚动呈现方式：`normal`（默认）/ `webtoon`（READ-28）。
    pub continuous_mode: String,
    pub shortcuts: String,
    /// 缩放算法：`nearest` / `bilinear` / `lanczos3`（默认）。
    pub image_scaling: String,
    /// 自动裁白边（`docs/06` READ-32）：缩放前逐页裁掉四边留白。
    pub image_crop_borders: bool,
    pub image_vsync: bool,
    pub low_performance_mode: bool,
    pub metadata_writeback_mode: String,
    pub comic_vine_api_key: String,
    /// 网络功能开关（`docs/05` LIB-24）：关闭后不出现 Comic Vine 入口、不发任何请求。
    pub network_enabled: bool,
    /// 打开库时自动增量扫描（`docs/05` LIB-03 触发表；默认开）。
    pub update_on_startup: bool,
    /// 定时扫描：`off`（默认）/ `interval` / `daily`。
    pub scan_schedule: String,
    /// `interval` 模式的间隔分钟数（5–1440，默认 60）。
    pub scan_interval_minutes: u32,
    /// `daily` 模式的本地时刻 `HH:MM`（默认 03:00）。
    pub scan_daily_time: String,
    pub library_background_from_cover: bool,
    pub library_background_opacity: f64,
    pub library_background_blur: f64,
    /// 网格缩略图的目标宽度（逻辑像素，110–260；用户 2026-10-04 的缩略图滑块）
    pub library_card_target_width: f32,
    pub third_party_reader_command: String,
    pub server_bind: String,
    pub server_port: u16,
    pub server_pairing_required: bool,
    pub external_archive_fallback: bool,
    /// 全局默认阅读模式（`view.mode`；打开任何漫画都以它为准，见 `docs/06` READ-29）。
    pub view_mode: String,
    /// 启动时恢复上次的全屏状态（`display.fullscreenOnStart`，见 `docs/06` READ-14）。
    pub fullscreen_on_start: bool,
    /// 全局阅读方向（`doublePage.readingDirection`；leftToRight / rightToLeft）。
    pub reading_direction: String,
    /// 双页模式封面单独成页（`doublePage.showCoverSingle`）。
    pub show_cover_single: bool,
    /// 放大镜默认值（`docs/03` §7.1 `magnifier.*`）：启动时作为会话初始规格；
    /// 会话内 `[` / `]` 等调整仍然只影响本次会话（不改设置）。
    pub magnifier_enabled: bool,
    /// `rectangle`（默认）/ `circle`；界面上的「圆环」= `circle` + `magnifierRing`。
    pub magnifier_shape: String,
    /// 圆形放大镜外环（`magnifier_shape = circle` 时有效）。
    pub magnifier_ring: bool,
    /// 镜片宽度（逻辑像素，120–420，默认 220；高度按 220:160 推导）。
    pub magnifier_width: f32,
    /// 放大倍数（1.5–8，默认 2.0，步进 0.5）。
    pub magnifier_zoom: f64,
    /// 指针到页面外时把放大区域夹在页面边界内（`docs/06` 的边缘缓动）。
    pub magnifier_edge_ease: bool,
    /// 单实例（`reader.singleInstance`，`docs/03` §7.1，默认开）：关掉后每次启动都新开
    /// 一个阅读器进程，不抢「打开通道」也不把路径转发给已在运行的实例（下次启动生效）。
    pub single_instance: bool,
    /// 启动时检查更新（`updates.checkOnStart`，默认开）：只查 GitHub Releases 的最新 tag
    /// 并提示，不下载、不安装（见 `crate::common::update_check`）。
    pub check_on_start: bool,
    /// 跨页拆分（`docs/06` READ-32 附）：单页模式下把横向页按左右两半显示（默认关）。
    pub image_split_wide_pages: bool,
    /// 鼠标模式（`docs/03` §7.1 `mouseMode`，`docs/06` READ-12）：
    /// `clickZones`（默认，点左右半边 / 中间条翻页与工具栏）/ `buttons`（左键只用于拖拽）。
    pub mouse_mode: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "system".into(),
            theme_mode: "system".into(),
            theme_custom: String::new(),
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
            image_crop_borders: false,
            image_vsync: true,
            low_performance_mode: false,
            metadata_writeback_mode: "sidecar".to_string(),
            comic_vine_api_key: String::new(),
            network_enabled: true,
            update_on_startup: true,
            scan_schedule: "off".to_string(),
            scan_interval_minutes: 60,
            scan_daily_time: "03:00".to_string(),
            library_background_from_cover: false,
            library_background_opacity: 0.35,
            library_background_blur: 24.0,
            library_card_target_width: 150.0,
            third_party_reader_command: String::new(),
            server_bind: "127.0.0.1".to_string(),
            server_port: 8737,
            server_pairing_required: true,
            external_archive_fallback: false,
            view_mode: "double".to_string(),
            fullscreen_on_start: false,
            reading_direction: "leftToRight".to_string(),
            show_cover_single: true,
            magnifier_enabled: false,
            magnifier_shape: "rectangle".to_string(),
            magnifier_ring: true,
            magnifier_width: 220.0,
            magnifier_zoom: 2.0,
            magnifier_edge_ease: true,
            single_instance: true,
            check_on_start: true,
            image_split_wide_pages: false,
            mouse_mode: "clickZones".to_string(),
        }
    }
}

impl SettingsSpec for AppSettings {
    /// 文件级校验：口径与历史版本一致（比它宽松会写坏同一个文件，更严会把正常文件判成损坏）。
    fn validate(&self) -> Result<(), String> {
        if self.prefetch_pages > 8 {
            return Err(crate::tr!("prefetchPages 必须在 0..=8"));
        }
        if !(128..=8192).contains(&self.memory_budget_mb) {
            return Err(crate::tr!("memoryBudgetMb 必须在 128..=8192"));
        }
        if self.page_cache_mb > 8192 {
            return Err(crate::tr!("pageCacheMb 必须在 0..=8192（0 = 关闭）"));
        }
        if !matches!(
            self.theme_mode.as_str(),
            "system" | "light" | "dark" | "custom"
        ) {
            return Err(crate::tr!("未知主题模式: {}", self.theme_mode));
        }
        crate::common::theme::parse(&self.theme_custom).map(|_| ())?;
        parse_filters(&self.image_filters_default).map(|_| ())?;
        if !matches!(self.thumbnail_flow_preset.as_str(), "stripe" | "overlapped") {
            return Err(crate::tr!(
                "未知缩略图流预设: {}",
                self.thumbnail_flow_preset
            ));
        }
        if !matches!(self.continuous_mode.as_str(), "normal" | "webtoon") {
            return Err(crate::tr!("未知连续滚动模式: {}", self.continuous_mode));
        }
        parse_view_mode(&self.view_mode).map(|_| ())?;
        parse_reading_direction(&self.reading_direction).map(|_| ())?;
        if !matches!(
            self.image_scaling.as_str(),
            "nearest" | "bilinear" | "lanczos3"
        ) {
            return Err(crate::tr!("未知缩放算法: {}", self.image_scaling));
        }
        if !matches!(self.metadata_writeback_mode.as_str(), "sidecar" | "skip") {
            return Err(crate::tr!("未知写回模式: {}", self.metadata_writeback_mode));
        }
        if !(0.05..=0.8).contains(&self.library_background_opacity) {
            return Err(crate::tr!("libraryBackgroundOpacity 必须在 0.05..=0.8"));
        }
        if !(0.0..=40.0).contains(&self.library_background_blur) {
            return Err(crate::tr!("libraryBackgroundBlur 必须在 0..=40"));
        }
        if !matches!(self.magnifier_shape.as_str(), "rectangle" | "circle") {
            return Err(crate::tr!("未知放大镜形状: {}", self.magnifier_shape));
        }
        if !(120.0..=420.0).contains(&self.magnifier_width) {
            return Err(crate::tr!("magnifierWidth 必须在 120..=420"));
        }
        if !(1.5..=8.0).contains(&self.magnifier_zoom) {
            return Err(crate::tr!("magnifierZoom 必须在 1.5..=8"));
        }
        if !matches!(self.mouse_mode.as_str(), "clickZones" | "buttons") {
            return Err(crate::tr!("未知鼠标模式: {}", self.mouse_mode));
        }
        validate_shortcuts(&self.shortcuts)?;
        Ok(())
    }
}

/// POC 当前能改的设置键（每条都有消费者；其余键见模块头注释）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKey {
    ThemeMode,
    /// 自定义主题 JSON（`theme.custom`；空串 = 清除）
    ThemeCustom,
    BackgroundColor,
    ImageScaling,
    /// 自动裁白边（READ-32）
    ImageCropBorders,
    PrefetchPages,
    MemoryBudgetMb,
    /// 磁盘交付缓存上限（MB，0 = 关闭并清空；GAP-P0-4）。
    PageCacheMb,
    ImageFiltersDefault,
    LowPerformanceMode,
    ContinuousMode,
    ThumbnailFlowPreset,
    ThumbnailFlowSoftware,
    /// 界面语言：`system` / `zh-CN` / `en`（docs/07 §7；重启后生效）
    Language,
    /// 第三方阅读器命令模板（LIB-34；含 `{comic_file_path}` 等占位符）
    ThirdPartyReaderCommand,
    /// 网格缩略图目标宽度（110–260 逻辑像素）
    LibraryCardTargetWidth,
    /// 外部 7z / unrar 后备（`externalArchiveFallback`；内置解压失败时用系统工具）
    ExternalArchiveFallback,
    /// 全局默认阅读模式（`view.mode`；单页/双页/连续/平铺）
    ViewMode,
    /// 启动时恢复上次的全屏状态（`display.fullscreenOnStart`）
    FullscreenOnStart,
    /// 全局阅读方向（`doublePage.readingDirection`）
    ReadingDirection,
    /// 封面单独成页（`doublePage.showCoverSingle`）
    ShowCoverSingle,
    /// 封面背景层（LIB-37）：用当前选中漫画的封面做窗口背景
    LibraryBackgroundFromCover,
    /// 背景不透明度（0.05–0.8）
    LibraryBackgroundOpacity,
    /// 背景模糊（0–40，越大交付分辨率越低）
    LibraryBackgroundBlur,
    /// Comic Vine API Key（LIB-24；存设置文件，Keychain 仍待补）
    ComicVineApiKey,
    /// 网络功能开关（默认开；关闭后 Comic Vine 抓取入口不出现、也不会发请求）
    NetworkEnabled,
    /// 打开库时自动增量扫描（`scan.updateOnStartup`）
    UpdateOnStartup,
    /// 定时扫描：`off` / `interval` / `daily`（`scan.schedule`）
    ScanSchedule,
    /// `interval` 模式的间隔分钟数（5–1440）
    ScanIntervalMinutes,
    /// `daily` 模式的本地时刻 `HH:MM`
    ScanDailyTime,
    /// 快捷键自定义（`docs/17` #6 / `docs/07` §5）：JSON 对象，动作 id → 键名；
    /// 只保存与默认值不同的项（空串 = 全默认）。
    Shortcuts,
    /// 放大镜默认值（`docs/03` §7.1 `magnifier.*`；启动时套用）
    MagnifierEnabled,
    MagnifierShape,
    MagnifierRing,
    MagnifierWidth,
    MagnifierZoom,
    MagnifierEdgeEase,
    /// 单实例开关（`reader.singleInstance`；下次启动生效）
    SingleInstance,
    /// 启动时检查更新（`updates.checkOnStart`）
    CheckOnStart,
    /// 跨页拆分（`imageSplitWidePages`）
    ImageSplitWidePages,
    /// 鼠标模式（`mouseMode`；`clickZones` / `buttons`）
    MouseMode,
}

/// 设置值（与 `settings.json` 的 JSON 表示同形）。
#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    Text(String),
    Number(f64),
    Flag(bool),
}

/// 单个应用的设置句柄：读走 [`Settings::value`]，写只走 [`Settings::set`]。
pub struct Settings {
    scope: AppScope,
    store: SettingsStore,
    value: AppSettings,
}

impl Settings {
    /// 读取设置；文件缺失时写入默认值，损坏时备份并回退默认值（由 `SettingsStore` 负责）。
    pub fn load(scope: AppScope, data_root: &Path) -> Self {
        let store = SettingsStore::new(scope.settings_path(data_root));
        let value = match store.load::<AppSettings>() {
            Ok(outcome) => {
                match &outcome.status {
                    LoadStatus::Created => {
                        tracing::info!(scope = scope.label(), path = %store.path().display(), "已写入默认设置");
                    }
                    LoadStatus::Loaded => {
                        tracing::debug!(scope = scope.label(), path = %store.path().display(), "设置已加载");
                    }
                    LoadStatus::Recovered { backup_path } => {
                        tracing::warn!(
                            scope = scope.label(),
                            backup = %backup_path.display(),
                            "设置文件损坏或非法，已备份并回退默认值"
                        );
                    }
                }
                outcome.value
            }
            Err(error) => {
                tracing::warn!(scope = scope.label(), %error, "读取设置失败，本次使用默认值");
                AppSettings::default()
            }
        };
        Self {
            scope,
            store,
            value,
        }
    }

    pub fn path(&self) -> &Path {
        self.store.path()
    }

    pub fn value(&self) -> &AppSettings {
        &self.value
    }

    /// 写入一个设置项：校验失败时不落盘、内存值也不变。
    pub fn set(&mut self, key: SettingKey, value: SettingValue) -> Result<(), String> {
        let mut candidate = self.value.clone();
        apply_setting(&mut candidate, key, value)?;
        candidate.validate()?;
        self.store
            .save(&candidate)
            .map_err(|error| crate::tr!("保存设置失败：{}", error))?;
        self.value = candidate;
        tracing::info!(scope = self.scope.label(), ?key, "设置已更新");
        Ok(())
    }
}

/// 把单个键写进设置结构（含类型与取值校验）。
fn apply_setting(
    settings: &mut AppSettings,
    key: SettingKey,
    value: SettingValue,
) -> Result<(), String> {
    match (key, value) {
        (SettingKey::ThemeMode, SettingValue::Text(text)) => settings.theme_mode = text,
        (SettingKey::ThemeCustom, SettingValue::Text(text)) => {
            crate::common::theme::parse(&text)?;
            settings.theme_custom = text;
        }
        (SettingKey::BackgroundColor, SettingValue::Text(text)) => {
            parse_hex_color(&text)?;
            settings.background_color = text;
        }
        (SettingKey::ImageScaling, SettingValue::Text(text)) => settings.image_scaling = text,
        (SettingKey::ImageCropBorders, SettingValue::Flag(flag)) => {
            settings.image_crop_borders = flag;
        }
        (SettingKey::PrefetchPages, SettingValue::Number(number)) => {
            settings.prefetch_pages = whole_number(number, 0.0, 8.0, "prefetchPages")? as u8;
        }
        (SettingKey::MemoryBudgetMb, SettingValue::Number(number)) => {
            settings.memory_budget_mb =
                whole_number(number, 128.0, 8192.0, "memoryBudgetMb")? as u32;
        }
        (SettingKey::PageCacheMb, SettingValue::Number(number)) => {
            settings.page_cache_mb = whole_number(number, 0.0, 8192.0, "pageCacheMb")? as u32;
        }
        (SettingKey::ImageFiltersDefault, SettingValue::Text(text)) => {
            parse_filters(&text)?;
            settings.image_filters_default = text;
        }
        (SettingKey::LowPerformanceMode, SettingValue::Flag(flag)) => {
            settings.low_performance_mode = flag;
        }
        (SettingKey::ContinuousMode, SettingValue::Text(text)) => settings.continuous_mode = text,
        (SettingKey::ThumbnailFlowPreset, SettingValue::Text(text)) => {
            settings.thumbnail_flow_preset = text;
        }
        (SettingKey::ThumbnailFlowSoftware, SettingValue::Flag(flag)) => {
            settings.thumbnail_flow_software = flag;
        }
        (SettingKey::Language, SettingValue::Text(text)) => {
            if !matches!(text.as_str(), "system" | "zh-CN" | "en") {
                return Err(crate::tr!("language 只能是 system / zh-CN / en：{}", text));
            }
            settings.language = text;
        }
        (SettingKey::ThirdPartyReaderCommand, SettingValue::Text(text)) => {
            let trimmed = text.trim().to_string();
            if !trimmed.is_empty() {
                comic_library_core::validate_third_party_template(&trimmed)
                    .map_err(|error| error.to_string())?;
            }
            settings.third_party_reader_command = trimmed;
        }
        (SettingKey::ExternalArchiveFallback, SettingValue::Flag(flag)) => {
            settings.external_archive_fallback = flag;
        }
        (SettingKey::LibraryCardTargetWidth, SettingValue::Number(value)) => {
            settings.library_card_target_width = value as f32;
        }
        (SettingKey::ViewMode, SettingValue::Text(text)) => {
            parse_view_mode(&text)?;
            settings.view_mode = text;
        }
        (SettingKey::FullscreenOnStart, SettingValue::Flag(flag)) => {
            settings.fullscreen_on_start = flag;
        }
        (SettingKey::ReadingDirection, SettingValue::Text(text)) => {
            parse_reading_direction(&text)?;
            settings.reading_direction = text;
        }
        (SettingKey::ShowCoverSingle, SettingValue::Flag(flag)) => {
            settings.show_cover_single = flag;
        }
        (SettingKey::LibraryBackgroundFromCover, SettingValue::Flag(flag)) => {
            settings.library_background_from_cover = flag;
        }
        (SettingKey::LibraryBackgroundOpacity, SettingValue::Number(number)) => {
            if !number.is_finite() || !(0.05..=0.8).contains(&number) {
                return Err(crate::tr!(
                    "libraryBackgroundOpacity 必须在 0.05..=0.8：{}",
                    number
                ));
            }
            settings.library_background_opacity = number;
        }
        (SettingKey::LibraryBackgroundBlur, SettingValue::Number(number)) => {
            if !number.is_finite() || !(0.0..=40.0).contains(&number) {
                return Err(crate::tr!(
                    "libraryBackgroundBlur 必须在 0..=40：{}",
                    number
                ));
            }
            settings.library_background_blur = number;
        }
        (SettingKey::ComicVineApiKey, SettingValue::Text(text)) => {
            settings.comic_vine_api_key = text.trim().to_string();
        }
        (SettingKey::NetworkEnabled, SettingValue::Flag(flag)) => {
            settings.network_enabled = flag;
        }
        (SettingKey::UpdateOnStartup, SettingValue::Flag(flag)) => {
            settings.update_on_startup = flag;
        }
        (SettingKey::ScanSchedule, SettingValue::Text(text)) => {
            if !matches!(text.as_str(), "off" | "interval" | "daily") {
                return Err(crate::tr!(
                    "scanSchedule 只能是 off / interval / daily：{}",
                    text
                ));
            }
            settings.scan_schedule = text;
        }
        (SettingKey::ScanIntervalMinutes, SettingValue::Number(number)) => {
            settings.scan_interval_minutes =
                whole_number(number, 5.0, 1440.0, "scanIntervalMinutes")? as u32;
        }
        (SettingKey::ScanDailyTime, SettingValue::Text(text)) => {
            if !is_valid_daily_time(&text) {
                return Err(crate::tr!("scanDailyTime 必须是 HH:MM：{}", text));
            }
            settings.scan_daily_time = text;
        }
        (SettingKey::Shortcuts, SettingValue::Text(text)) => {
            validate_shortcuts(&text)?;
            settings.shortcuts = text;
        }
        (SettingKey::MagnifierEnabled, SettingValue::Flag(flag)) => {
            settings.magnifier_enabled = flag;
        }
        (SettingKey::MagnifierShape, SettingValue::Text(text)) => {
            if !matches!(text.as_str(), "rectangle" | "circle") {
                return Err(crate::tr!(
                    "magnifierShape 只能是 rectangle / circle：{}",
                    text
                ));
            }
            settings.magnifier_shape = text;
        }
        (SettingKey::MagnifierRing, SettingValue::Flag(flag)) => {
            settings.magnifier_ring = flag;
        }
        (SettingKey::MagnifierWidth, SettingValue::Number(number)) => {
            settings.magnifier_width = whole_number(number, 120.0, 420.0, "magnifierWidth")? as f32;
        }
        (SettingKey::MagnifierZoom, SettingValue::Number(number)) => {
            if !number.is_finite() || !(1.5..=8.0).contains(&number) {
                return Err(crate::tr!("magnifierZoom 必须在 1.5..=8：{}", number));
            }
            settings.magnifier_zoom = number;
        }
        (SettingKey::MagnifierEdgeEase, SettingValue::Flag(flag)) => {
            settings.magnifier_edge_ease = flag;
        }
        (SettingKey::SingleInstance, SettingValue::Flag(flag)) => {
            settings.single_instance = flag;
        }
        (SettingKey::CheckOnStart, SettingValue::Flag(flag)) => {
            settings.check_on_start = flag;
        }
        (SettingKey::ImageSplitWidePages, SettingValue::Flag(flag)) => {
            settings.image_split_wide_pages = flag;
        }
        (SettingKey::MouseMode, SettingValue::Text(text)) => {
            if !matches!(text.as_str(), "clickZones" | "buttons") {
                return Err(crate::tr!(
                    "mouseMode 只能是 clickZones / buttons：{}",
                    text
                ));
            }
            settings.mouse_mode = text;
        }
        (key, value) => {
            return Err(format!(
                "{} {key:?} / {value:?}",
                crate::tr!("设置项不接受")
            ));
        }
    }
    Ok(())
}

/// `HH:MM`（00:00–23:59）校验；`docs/05` LIB-03 的每日定时用。
fn is_valid_daily_time(text: &str) -> bool {
    let Some((hour, minute)) = text.split_once(':') else {
        return false;
    };
    if hour.len() != 2 || minute.len() != 2 {
        return false;
    }
    match (hour.parse::<u32>(), minute.parse::<u32>()) {
        (Ok(hour), Ok(minute)) => hour <= 23 && minute <= 59,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
