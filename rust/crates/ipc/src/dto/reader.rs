use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 阅读模式（`docs/06` R2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ViewMode {
    Single,
    Double,
    Continuous,
}

/// 打开一部漫画的请求（书库 → 阅读器，以及阅读器本地打开）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OpenComicRequest {
    /// 绝对路径（文件或目录）
    pub path: String,
    /// 目标页码（1 起），None 表示按已有进度
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub page: Option<u32>,
    /// 所属库 uuid（书库内打开时提供）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub library_id: Option<String>,
    /// 库内漫画 id（书库内打开时提供）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub comic_id: Option<i64>,
    /// 指定阅读模式
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mode: Option<ViewMode>,
}

/// 打开结果：会话建立后的基本信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OpenComicResult {
    pub session_id: String,
    pub title: String,
    pub page_count: u32,
    pub current_page: u32,
}
