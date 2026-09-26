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
    ImageFiltersDefault,
    ThumbnailFlowSoftware,
    ThumbnailFlowPreset,
    /// 连续滚动呈现方式（READ-28）：`normal` / `webtoon`。
    ContinuousMode,
    /// 快捷键覆盖（M4-9：动作 id → 键位的 JSON 对象，空串 = 全部默认）。
    Shortcuts,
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
