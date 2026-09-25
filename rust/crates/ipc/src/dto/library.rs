use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 建库请求：选一个漫画根目录并命名。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryCreateRequest {
    pub path: String,
    pub name: String,
}

/// 库信息（网格顶部与信息面板展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryInfoDto {
    pub name: String,
    pub root_path: String,
    pub comic_count: u32,
    pub folder_count: u32,
}

/// 扫描结果汇总。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScanSummaryDto {
    pub added: u32,
    pub skipped: u32,
    pub failed: u32,
}

/// 网格里的一部漫画。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicRowDto {
    pub id: i64,
    pub file_name: String,
    pub path: String,
    pub page_count: u32,
    /// 是否有封面缩略图（决定网格显示封面还是占位）。
    pub has_cover: bool,
}
