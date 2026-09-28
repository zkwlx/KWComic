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
    /// 多选打开时的队列顺序（READ-03；缺省时按同目录自然序推断）
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub queue: Option<Vec<String>>,
}

/// 阅读队列状态（READ-03 的「上一部 / 下一部」与末尾提示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderQueueDto {
    /// 当前位置（1 起；队列为空时为 0）。
    pub position: u32,
    pub total: u32,
    pub has_previous: bool,
    pub has_next: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_title: Option<String>,
}

/// 文件问题类型（READ-30）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ReaderProblemKind {
    Encrypted,
    Corrupt,
    Truncated,
    Unsupported,
    Unknown,
}

/// 一页的问题记录（`reason` 已脱敏，见 READ-30）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PageProblemDto {
    pub page: u32,
    pub kind: ReaderProblemKind,
    pub reason: String,
    /// 用户已选择跳过该页（交付占位图）。
    pub skipped: bool,
}

/// `reader_skip_problem` 请求：跳过某页损坏内容（READ-30）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderSkipProblemRequest {
    pub session_id: String,
    pub page: u32,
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

/// 输出文件命名规则（READ-22）：范围导出按前缀生成，另存为沿用用户选定的文件名。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ReaderExportNaming {
    /// `前缀 - 第N页.扩展名`（如 `星落 7 - 第5页.jpg`）。
    Pattern { prefix: String },
    /// 另存为：保存对话框返回的完整文件名（只允许单页）。
    Exact { file_name: String },
}

/// 保存当前页 / 导出页码范围（READ-22）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderExportRequest {
    pub session_id: String,
    /// 形如 `5-12` 或 `1,3,5-9`；空串表示全部页。
    pub range: String,
    /// 输出目录（另存为时为用户选定文件所在目录）。
    pub dir: String,
    /// `jpg` / `png` / `webp`（WebP 为无损编码，见 `docs/04` 第 6 节）。
    pub format: String,
    /// JPEG 质量（1..=100）。
    pub quality: u8,
    /// 是否套用当前图像调整与旋转。
    pub apply_filters: bool,
    pub naming: ReaderExportNaming,
    /// 同名文件策略：`overwrite` / `skip`。
    pub overwrite: String,
}

/// 导出结果汇总（READ-22：已完成 / 跳过 / 失败 + 取消标记）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderExportSummaryDto {
    pub written: u32,
    pub skipped: u32,
    pub failed: u32,
    pub cancelled: bool,
    /// 实际写出的页码（升序）。
    pub pages: Vec<u32>,
    pub dir: String,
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

/// 磁盘交付缓存快照（READ-31）：设置面板显示占用与是否启用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReaderPageCacheStatsDto {
    /// 已占用的字节数。
    pub bytes: u64,
    /// 当前预算（`pageCacheMb × 1MB`；0 = 已关闭）。
    pub capacity_bytes: u64,
    /// 缓存条目数（一页一个条目）。
    pub entries: u64,
    /// 缓存目录绝对路径（界面提示用）。
    pub directory: String,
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
