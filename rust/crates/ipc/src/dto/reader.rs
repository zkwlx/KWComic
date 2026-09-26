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
    /// 纯原始字节会话（PDF：由 WebView 原生查看器渲染，页数未知）。
    pub raw_only: bool,
    pub session_id: String,
    pub title: String,
    pub page_count: u32,
    pub current_page: u32,
}

/// 阅读方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ReadingDirection {
    LeftToRight,
    RightToLeft,
}

/// 版式（与 Rust 侧 `comic_reader_core::LayoutOptions` 对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LayoutDto {
    pub mode: ViewMode,
    pub direction: ReadingDirection,
    pub cover_single: bool,
    pub offset: u8,
}

/// 阅读器当前状态（打开后与每次变更后返回）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderStateDto {
    /// 纯原始字节会话（PDF：由 WebView 原生查看器渲染，页数未知）。
    pub raw_only: bool,
    pub session_id: String,
    /// `comic://` 使用的会话键（独立文件为 `f:<hash>`）。
    pub key: String,
    pub title: String,
    pub page_count: u32,
    pub current_page: u32,
    pub read: bool,
    pub bookmarks: [i32; 3],
    pub layout: LayoutDto,
    /// 屏划分（每屏 1–2 页，读数顺序）。
    pub spreads: Vec<Vec<u32>>,
    /// 图像调整（`b-10c0g20`；空串 = 不调整，见 READ-19）。
    pub image_filters: String,
    /// 全部页旋转角度（0/90/180/270，见 READ-10）。
    pub rotation: u16,
    /// 逐页旋转覆盖（页 → 角度）。
    pub page_rotations: std::collections::HashMap<u32, u16>,
}

/// 设置图像调整（READ-19）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderFiltersRequest {
    pub session_id: String,
    /// `b-10c0g20` 形式；空串表示重置。
    pub filters: String,
}

/// 最近打开的一条记录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RecentComicDto {
    pub hash: String,
    pub path: String,
    pub title: String,
    pub page_count: u32,
    pub current_page: u32,
    pub opened_at: i64,
}

/// `reader_set_layout` 请求。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SetLayoutRequest {
    pub mode: ViewMode,
    pub direction: ReadingDirection,
    pub cover_single: bool,
    pub offset: u8,
}

/// 单页尺寸。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PageSize {
    pub width: u32,
    pub height: u32,
}

/// 页尺寸清单（连续滚动的占位比例；未知页为 null）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PageInfoDto {
    pub page_count: u32,
    pub sizes: Vec<Option<PageSize>>,
}

/// 阅读器内存快照（M2-15：交付缓存占用 / 预算 / 降级状态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderMemoryDto {
    pub cache_bytes: u64,
    pub capacity_bytes: u64,
    pub entries: u32,
    /// 占用 ≥ 80% 预算：界面提示并暂停预取。
    pub degraded: bool,
}

/// 设置旋转（READ-10）：`page = null` 应用到全部页，否则只覆盖该页。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderRotationRequest {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub page: Option<u32>,
    /// 0 / 90 / 180 / 270。
    pub degrees: u16,
}
