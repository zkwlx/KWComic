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
    /// 文件内容变化后被重新扫描的数量。
    pub updated: u32,
    pub skipped: u32,
    pub failed: u32,
    /// 磁盘上已不存在的漫画数量（已标记 missing，记录保留）。
    pub missing: u32,
}

/// 网格里的一部漫画。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicRowDto {
    pub id: i64,
    pub file_name: String,
    pub path: String,
    pub page_count: u32,
    /// 是否有封面缩略图（决定网格显示封面还是占位）。
    pub has_cover: bool,
    pub title: String,
    pub series: String,
    pub number: String,
    pub writer: String,
    pub publisher: String,
    pub year: Option<i64>,
    pub read: bool,
    pub current_page: u32,
    pub rating: f64,
    /// 当前封面页（1 起）。
    pub cover_page: u32,
    /// 文件是否已在磁盘上消失。
    pub missing: bool,
}

/// 侧栏默认列表筛选。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LibraryFilter {
    All,
    Unread,
    InProgress,
    HighlyRated,
    Recent,
}

/// 阅读进度请求。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryProgressRequest {
    pub comic_id: i64,
    pub page: u32,
    pub read: bool,
}

/// 评分请求（0–5，允许半星；0 = 未评分）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryRatingRequest {
    pub comic_id: i64,
    pub rating: f64,
}

/// 排序键（与核心层 `SortKey` 一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LibrarySortKey {
    FileName,
    Series,
    Year,
    PageCount,
    Added,
}

/// 搜索请求：空 `query` 表示不过滤。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibrarySearchRequest {
    pub query: String,
    pub sort: LibrarySortKey,
    pub filter: LibraryFilter,
    /// 只看该标签（null = 不限）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label_id: Option<i64>,
    /// 只看该阅读列表（null = 不限）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub list_id: Option<i64>,
    /// 0 = 不限制（分页在 M3 后续接入）。
    pub limit: u32,
}

/// 标签（带颜色与漫画计数）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LabelDto {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub comic_count: u32,
}

/// 阅读列表。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReadingListDto {
    pub id: i64,
    pub name: String,
    pub comic_count: u32,
}

/// 新建标签 / 阅读列表。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NameCreateRequest {
    pub name: String,
}

/// 打标签 / 加入阅读列表（assigned=false 表示取消）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaxonomyAssignRequest {
    pub comic_id: i64,
    pub target_id: i64,
    pub assigned: bool,
}
