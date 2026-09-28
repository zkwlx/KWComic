use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 设置键（点分命名，见 `docs/03` 第 7 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SettingKey {
    Language,
    ThemeMode,
    BackgroundColor,
    PrefetchPages,
    MemoryBudgetMb,
    /// 磁盘交付缓存上限（MB，0 = 关闭并清空；READ-31）。
    PageCacheMb,
    ImageFiltersDefault,
    ThumbnailFlowSoftware,
    ThumbnailFlowPreset,
    /// 连续滚动呈现方式（READ-28）：`normal` / `webtoon`。
    ContinuousMode,
    /// 快捷键覆盖（M4-9：动作 id → 键位的 JSON 对象，空串 = 全部默认）。
    Shortcuts,
    /// 缩放算法（M4-12）：`nearest` / `bilinear` / `lanczos3`。
    ImageScaling,
    /// 连续滚动用合成层（VSync）渲染（M4-12）。
    ImageVsync,
    /// 低性能设备模式（M4-12：降交付分辨率、关动画、缩略图流平铺）。
    LowPerformanceMode,
    /// 元数据写回模式（LIB-21）：`sidecar`（默认）/ `skip`。
    MetadataWritebackMode,
    /// Comic Vine API Key（LIB-24；空串 = 未配置）。
    ComicVineApiKey,
    /// 书库背景图用当前选中封面（LIB-37）。
    LibraryBackgroundFromCover,
    /// 背景图不透明度（0–1，LIB-37）。
    LibraryBackgroundOpacity,
    /// 背景图模糊半径（px，0–40，LIB-37）。
    LibraryBackgroundBlur,
    /// 第三方阅读器命令模板（LIB-34；空串 = 未配置）。
    ThirdPartyReaderCommand,
    /// 关闭窗口时最小化到托盘（LIB-35）。
    CloseToTray,
    /// 启动时不显示主窗口（LIB-35）。
    StartHidden,
    /// 库服务器监听地址（M7-1；默认 `127.0.0.1`，局域网访问填 `0.0.0.0`）。
    ServerBind,
    /// 库服务器端口（M7-1；默认 8737）。
    ServerPort,
    /// 库服务器是否要求配对码（M7-4；默认开启，仅本机调试可关）。
    ServerPairingRequired,
    /// 内置后端失败时退到系统 `7z`/`unrar`（M8-3；默认关闭）。
    ExternalArchiveFallback,
}

/// 设置值（未打标签的联合类型，JSON 中就是原始值）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum SettingValue {
    Boolean(bool),
    Number(f64),
    Text(String),
}

/// `settings_set` 请求。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SettingsSetRequest {
    pub key: SettingKey,
    pub value: SettingValue,
}
