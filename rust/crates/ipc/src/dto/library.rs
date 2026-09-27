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
    /// 是否被用户取消（已入库的部分保留，重新扫描可续做）。
    pub cancelled: bool,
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
    /// 封面版本号：界面用 `cover://thumb/<id>?v=<coverStamp>` 触发缓存失效。
    pub cover_stamp: i64,
    /// 文件是否已在磁盘上消失。
    pub missing: bool,
    /// 是否收藏（系统默认列表 favorites，见 LIB-17）。
    pub favorite: bool,
    /// 文件体积（字节）。
    pub size_bytes: i64,
    /// 入库时间（UTC 秒）。
    pub added_at: i64,
    /// 类型（0 comic / 1 manga / 2 western / 3 webcomic / 4 yonkoma）。
    pub type_id: i64,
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
    Title,
    Series,
    Number,
    Volume,
    Publisher,
    Year,
    Rating,
    PageCount,
    Size,
    Added,
    LastOpened,
}

/// 排序方向（LIB-11 的升序/降序切换）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LibrarySortDirection {
    Asc,
    Desc,
}

/// 搜索请求：空 `query` 表示不过滤。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibrarySearchRequest {
    pub query: String,
    pub sort: LibrarySortKey,
    /// 排序方向（null / "asc" = 升序）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub direction: Option<LibrarySortDirection>,
    pub filter: LibraryFilter,
    /// 只看该标签（null = 不限）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label_id: Option<i64>,
    /// 只看该阅读列表（null = 不限）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub list_id: Option<i64>,
    /// 只看该目录及其子目录（null = 整库）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder_id: Option<i64>,
    /// 只看收藏（null / false = 不限）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub favorites_only: Option<bool>,
    /// 0 = 不限制（分页在 M3 后续接入）。
    pub limit: u32,
}

/// 文件夹树节点（扁平返回，前端按 parentId 组树）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FolderNodeDto {
    pub id: i64,
    /// 0 = 库根下的第一层目录。
    pub parent_id: i64,
    pub name: String,
    /// 相对库根的路径。
    pub path: String,
    /// 直属该目录的漫画数。
    pub comic_count: u32,
    /// 含所有子目录的漫画数。
    pub total_comic_count: u32,
    /// 直属子目录数。
    pub folder_count: u32,
}

/// 侧栏默认列表的计数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ViewCountsDto {
    pub all: u32,
    pub unread: u32,
    pub in_progress: u32,
    pub highly_rated: u32,
    pub recent: u32,
    pub missing: u32,
    /// 收藏数（LIB-17）。
    pub favorites: u32,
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

/// 某漫画的标签与阅读列表归属（右键“添加到…”菜单的勾选态）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicTaxonomyDto {
    pub label_ids: Vec<i64>,
    pub list_ids: Vec<i64>,
    /// 是否收藏（系统默认列表，见 LIB-17）。
    pub favorite: bool,
}

/// 重命名标签 / 阅读列表。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RenameRequest {
    pub id: i64,
    pub name: String,
}

/// 阅读列表拖拽排序：按 `comic_ids` 的顺序写 `comic_reading_list.ordering`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReadingListReorderRequest {
    pub list_id: i64,
    pub comic_ids: Vec<i64>,
}

/// 搜索语法帮助对话框里的一个字段（见 `docs/05` LIB-10 的字段表）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchFieldDto {
    /// 规范名（帮助文档与查询共用）。
    pub name: String,
    /// 展示名（保留 camelCase）。
    pub display: String,
    /// `text` / `number` / `bool` / `days` / `enum`。
    pub kind: String,
    /// 分组（常规 / 创作 / 剧情 / 出版 / 阅读与文件 / 目录 / 标签与列表）。
    pub category: String,
    /// 当前版本是否已接入；未接入的字段查询时会明确报错。
    pub supported: bool,
    pub example: String,
}

/// 库注册表（`libraries.json`）里的一条记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryEntryDto {
    pub name: String,
    pub path: String,
    pub last_opened_at: i64,
}

/// 注册表操作请求：重命名 / 重新定位（path 为定位用键）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryRegistryRenameRequest {
    pub path: String,
    pub name: String,
}

/// 重新定位请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryRelocateRequest {
    pub old_path: String,
    pub new_path: String,
}

/// 封面缓存统计（LIB-07：信息面板显示占用，可一键清理）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CoverCacheStatsDto {
    pub files: u32,
    pub bytes: u64,
}

/// 设置漫画类型（LIB-12）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibrarySetTypeRequest {
    pub comic_id: i64,
    pub type_id: i64,
}

/// 库级设置（当前用于排序偏好，LIB-11）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryPreferenceDto {
    pub sort: LibrarySortKey,
    pub direction: LibrarySortDirection,
}

/// 扫描进度（LIB-02：可取消、有进度）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScanProgressDto {
    pub scanned: u32,
    pub total: u32,
    pub added: u32,
    pub updated: u32,
    pub skipped: u32,
    pub failed: u32,
}

/// 拖入导入请求（LIB-08：拖入文件/文件夹到当前目录）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryImportRequest {
    pub paths: Vec<String>,
    /// null = 导入到库根。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder_id: Option<i64>,
}

/// 导入结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryImportResultDto {
    pub imported: u32,
    pub skipped: Vec<String>,
    pub summary: ScanSummaryDto,
}

/// 元数据补丁（LIB-20 / M5-1）：缺省字段 = 不修改（批量编辑只写触碰过的字段）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicMetadataPatchDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub series: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub number: Option<String>,
    /// `null` = 清空该字段；缺省 = 不修改。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub count: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub volume: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub alternate_series: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub alternate_number: Option<String>,
    /// `null` = 清空该字段；缺省 = 不修改。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub alternate_count: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub writer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub penciller: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub inker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub colorist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub letterer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cover_artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub editor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub publisher: Option<String>,
    /// `null` = 清空该字段；缺省 = 不修改。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub year: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub type_id: Option<i64>,
}

/// 编辑器读取结果（LIB-20）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicMetadataDto {
    pub title: String,
    pub series: String,
    pub number: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub count: Option<i64>,
    pub volume: String,
    pub alternate_series: String,
    pub alternate_number: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub alternate_count: Option<i64>,
    pub writer: String,
    pub penciller: String,
    pub inker: String,
    pub colorist: String,
    pub letterer: String,
    pub cover_artist: String,
    pub editor: String,
    pub publisher: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub year: Option<i64>,
    pub genre: String,
    pub notes: String,
    pub summary: String,
    pub type_id: i64,
    /// 是否被用户手工编辑过（扫描不再覆盖）。
    pub edited: bool,
    /// 乐观锁时间戳（UTC 秒；从未编辑过为缺省）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_time_metadata_set: Option<i64>,
}

/// 单条元数据编辑（LIB-20）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicUpdateMetadataRequest {
    pub comic_id: i64,
    pub patch: ComicMetadataPatchDto,
    /// 乐观锁：编辑器打开时看到的 `lastTimeMetadataSet`（缺省 = 不做冲突检查）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expected_edited_at: Option<i64>,
}

/// 批量元数据编辑（LIB-20：只写触碰过的字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicUpdateMetadataBatchRequest {
    pub comic_ids: Vec<i64>,
    pub patch: ComicMetadataPatchDto,
}

/// 写回结果（LIB-21）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MetadataWritebackResultDto {
    /// 未写回（模式为 skip）时为缺省。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<String>,
    /// 文件内容变化导致哈希更新（原地写回）。
    pub hash_changed: bool,
    /// 新哈希与库里另一条记录相同 → 已合并到该记录（LIB-29）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub merged_into: Option<i64>,
}

/// 导出元数据到目录（LIB-21 的手动入口，不修改原文件）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MetadataExportRequest {
    pub comic_ids: Vec<i64>,
    pub dir: String,
}

/// 封面批量导出（LIB-23）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CoverExportRequest {
    pub comic_ids: Vec<i64>,
    pub dir: String,
    /// `jpg`（默认 q92）/ `png` / `original`（原图或自定义封面缓存文件）。
    pub format: String,
    /// 最长边像素上限；0 = 不缩放（原图）。
    pub max_size: u32,
}

/// 封面导出结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CoverExportSummaryDto {
    pub written: u32,
    pub skipped: u32,
    pub dir: String,
}

/// Comic Vine 卷（LIB-24）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicVineVolumeDto {
    pub id: i64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub start_year: Option<i64>,
    pub publisher: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub count_of_issues: Option<i64>,
    pub description: String,
    pub cover_url: String,
}

/// Comic Vine 期号（LIB-24）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicVineIssueDto {
    pub id: i64,
    pub issue_number: String,
    pub title: String,
    pub cover_date: String,
    pub store_date: String,
    pub description: String,
    pub writers: Vec<String>,
    pub pencillers: Vec<String>,
    pub characters: Vec<String>,
    pub teams: Vec<String>,
    pub locations: Vec<String>,
    pub story_arcs: Vec<String>,
    pub cover_url: String,
}

/// 应用 Comic Vine 结果的请求（LIB-24：默认只填空字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComicVineApplyRequest {
    pub comic_id: i64,
    pub volume: ComicVineVolumeDto,
    pub issue: ComicVineIssueDto,
    /// true = 覆盖已有值（界面需明确警告）。
    pub overwrite: bool,
    /// 是否把封面写入自定义封面（不修改原文件）。
    pub download_cover: bool,
}

/// 重命名预览的一行（LIB-26）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OrganizeRenameRowDto {
    pub comic_id: i64,
    pub current_name: String,
    pub target_name: String,
    /// `will_rename` / `unchanged` / `conflict` / `missing` / `no_metadata` / `manual_change`。
    pub status: String,
    /// 目标相对库根路径（应用时原样回传）。
    pub target_path: String,
    pub detail: String,
}

/// 重命名预览请求（只读计算）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OrganizePreviewRequest {
    pub comic_ids: Vec<i64>,
    pub template: String,
}

/// 重命名应用请求：回传（可能被手工改过的）预览行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OrganizeApplyRequest {
    pub rows: Vec<OrganizeRenameRowDto>,
    pub template: String,
}

/// 应用结果（N 已重命名 / M 跳过 / K 失败 + 失败明细）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OrganizeApplyResultDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub run_id: Option<i64>,
    pub renamed: u32,
    pub skipped: u32,
    pub failed: u32,
    pub failures: Vec<String>,
}

/// 撤销请求（整批）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OrganizeUndoRequest {
    pub run_id: i64,
}

/// 撤销结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OrganizeUndoResultDto {
    pub restored: u32,
    pub failed: u32,
    pub failures: Vec<String>,
}

/// 未完成的整理批次（LIB-26/27：崩溃后提示继续或撤销）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnfinishedOrganizeDto {
    pub run_id: i64,
    /// `rename` / `organize_folder`。
    pub kind: String,
    pub started_at: i64,
}

/// 分配期号参数（LIB-28 对话框：起始编号、步长、是否只处理未编号项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersOptionsDto {
    pub start: i64,
    pub step: i64,
    pub only_empty: bool,
}

/// 分配期号预览的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumberRowDto {
    pub comic_id: i64,
    /// `comic_info.id`（同哈希副本共用；冲突判定与旧值快照按它比较）。
    pub comic_info_id: i64,
    pub file_name: String,
    pub series: String,
    pub old_number: String,
    pub new_number: String,
    /// `will_change` / `unchanged` / `skipped` / `conflict` / `missing`。
    pub status: String,
    pub detail: String,
}

/// 一个冲突项：新期号已被同系列、且不在本批内的漫画占用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersConflictDto {
    pub comic_id: i64,
    pub series: String,
    pub number: String,
    pub occupied_by: Vec<String>,
}

/// 分配期号预览（行 + 冲突清单）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersPreviewDto {
    pub rows: Vec<AssignNumberRowDto>,
    pub conflicts: Vec<AssignNumbersConflictDto>,
}

/// 预览请求：当前视图顺序 + 参数（只读计算）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersPreviewRequest {
    pub comic_ids: Vec<i64>,
    pub options: AssignNumbersOptionsDto,
}

/// 应用请求：回传（可能被前端筛掉的）预览行与同一组参数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersApplyRequest {
    pub rows: Vec<AssignNumberRowDto>,
    pub options: AssignNumbersOptionsDto,
}

/// 应用结果（N 已编号 / M 跳过 / K 失败 + 批次 id）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersApplyResultDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub run_id: Option<i64>,
    pub assigned: u32,
    pub skipped: u32,
    pub failed: u32,
    pub failures: Vec<String>,
}

/// 撤销请求（整批）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersUndoRequest {
    pub run_id: i64,
}

/// 撤销结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersUndoResultDto {
    pub restored: u32,
    pub failed: u32,
    pub failures: Vec<String>,
}

/// 最近一次可撤销的编号批次（「撤销上一次批量编号」入口）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssignNumbersLastRunDto {
    pub run_id: i64,
    pub assigned: u32,
    pub started_at: i64,
}

/// 重复检测请求（LIB-29）：最少几份算一组 + 是否连同已忽略的组一起返回。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicatesRequest {
    pub min_copies: u32,
    pub include_ignored: bool,
}

/// 组内一份副本。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicateCopyDto {
    pub comic_id: i64,
    pub file_name: String,
    /// 相对库根的路径。
    pub path: String,
    pub size_bytes: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub num_pages: Option<u32>,
    pub mtime: i64,
    pub read: bool,
    pub current_page: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_time_opened: Option<i64>,
    pub missing: bool,
    /// 默认保留项（最近打开优先，其次路径最短）。
    pub suggested_keeper: bool,
}

/// 一组重复副本。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicateGroupDto {
    pub hash: String,
    pub comic_info_id: i64,
    pub title: String,
    pub series: String,
    pub number: String,
    pub copies: Vec<DuplicateCopyDto>,
    /// 除保留项外可释放的字节数。
    pub wasted_bytes: i64,
    /// 同组副本的差异摘要（页数 / 体积 / 修改时间）。
    pub differences: Vec<String>,
    pub ignored: bool,
}

/// 重复检测报告。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicatesReportDto {
    pub groups: Vec<DuplicateGroupDto>,
    pub total_wasted_bytes: i64,
    /// 被忽略而未包含在 `groups` 里的分组数。
    pub ignored_group_count: u32,
}

/// 忽略 / 取消忽略一组（按哈希）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicateIgnoreRequest {
    pub hash: String,
    pub ignored: bool,
}

/// 删除一组的其它副本（保留项必须与待删项同哈希）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicatesDeleteRequest {
    pub keep_comic_id: i64,
    pub delete_comic_ids: Vec<i64>,
}

/// 删除结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicatesDeleteResultDto {
    pub deleted: u32,
    pub failures: Vec<String>,
}

/// 导出 CSV 报告（目标目录由用户选择）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicatesExportRequest {
    pub dir: String,
    pub include_ignored: bool,
}

/// 备份历史里的一条（LIB-30）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupEntryDto {
    pub id: i64,
    pub file_path: String,
    /// `auto` / `manual` / `pre_migration`。
    pub kind: String,
    pub size_bytes: i64,
    pub created_at: i64,
    /// 文件是否仍在磁盘上。
    pub exists: bool,
}

/// 新建备份（`kind` = `auto` / `manual` / `pre_migration`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MaintenanceBackupRequest {
    pub kind: String,
}

/// 恢复结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MaintenanceRestoreRequest {
    pub backup_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RestoreOutcomeDto {
    pub source: String,
    /// 恢复前把当前库另存的路径（不存在时为缺省）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recovery_copy: Option<String>,
    pub version_before: i64,
    pub version_after: i64,
}

/// 修复请求（`deep = true` 时额外跑 `integrity_check`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MaintenanceRepairRequest {
    pub deep: bool,
}

/// 修复报告。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepairReportDto {
    pub ok: bool,
    pub quick_check: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub integrity_check: Option<String>,
    pub actions: Vec<String>,
    pub problems: Vec<String>,
}

/// 重建报告。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RebuildReportDto {
    pub exported_state: String,
    pub comics: u32,
    pub labels_relinked: u32,
    pub lists_relinked: u32,
    pub favorites_relinked: u32,
}

/// 库体检结果（启动时的「库受损」向导与维护面板共用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryDiagnosisDto {
    pub path: String,
    pub db_exists: bool,
    pub ok: bool,
    pub quick_check: String,
    pub problems: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub comics: Option<u32>,
    pub backups: Vec<BackupEntryDto>,
}

/// 导出漫画信息包（LIB-31）：`comic_ids` 为要导出的记录（当前选择或当前视图）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct YdbExportRequest {
    pub path: String,
    pub comic_ids: Vec<i64>,
}

/// 导出结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct YdbExportResultDto {
    pub path: String,
    pub exported: u32,
    pub labels: u32,
    pub lists: u32,
}

/// 导入预览的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct YdbPreviewEntryDto {
    pub hash: String,
    pub title: String,
    pub series: String,
    pub number: String,
    /// `matched`（库内有同哈希文件）/ `unmatched`。
    pub status: String,
}

/// 导入预览（按哈希匹配 N 条 / 未匹配 M 条）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct YdbPreviewDto {
    pub total: u32,
    pub matched: u32,
    pub unmatched: u32,
    pub entries: Vec<YdbPreviewEntryDto>,
}

/// 导入请求（`overwrite = true` 才覆盖已有元数据；用户状态始终取并集）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct YdbImportRequest {
    pub path: String,
    pub overwrite: bool,
}

/// 导入结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct YdbImportResultDto {
    pub matched: u32,
    pub unmatched: u32,
    pub labels_added: u32,
    pub lists_added: u32,
}

/// 导航栈持久化（LIB-38）：内容由前端定义（JSON 字符串），后端只管按键存库。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryNavigationStateDto {
    pub state: String,
}

/// 第三方阅读器模板状态（LIB-34）：界面用它决定菜单是否出现、以及填错时提示什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ThirdPartyStatusDto {
    /// 模板非空。
    pub configured: bool,
    /// 解析出来的可执行程序（未配置或模板非法时为缺省）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub program: Option<String>,
    /// 程序在磁盘上存在。
    pub exists: bool,
    /// 模板校验失败的原因（合法时为缺省）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// 统计分桶（LIB-43）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StatsBucketDto {
    pub label: String,
    pub count: u32,
    pub size_bytes: i64,
}

/// 体积最大的一部。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LargestComicDto {
    pub comic_id: i64,
    pub file_name: String,
    pub size_bytes: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub page_count: Option<u32>,
}

/// 库统计（LIB-43：`sampled` 为真时界面标注「近似统计」）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryStatsDto {
    pub comics: u32,
    pub folders: u32,
    pub size_bytes: i64,
    pub pages: i64,
    pub read: u32,
    pub unread: u32,
    pub in_progress: u32,
    pub favorite: u32,
    pub by_rating: Vec<StatsBucketDto>,
    pub by_type: Vec<StatsBucketDto>,
    pub by_publisher: Vec<StatsBucketDto>,
    pub by_decade: Vec<StatsBucketDto>,
    pub recent_days: Vec<StatsBucketDto>,
    pub largest: Vec<LargestComicDto>,
    pub sampled: bool,
    pub sample_step: i64,
}
