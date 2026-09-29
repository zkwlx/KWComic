//! 阅读器会话层：打开漫画、分屏配对、渲染、进度与书签持久化。
//!
//! 分层（见 `docs/06`）：
//! - `layout`：纯逻辑的页面配对（单页/双页/封面单页/偏移/方向）；
//! - `state_store`：独立模式的状态库（SQLite），按内容哈希记忆进度与书签；
//! - `session`：会话管理（打开/关闭/查询/写回）；
//! - `render`：把 `archive` 的页字节经 `imaging` 管线渲染为可直接交付的图片。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod error;
pub mod export;
pub mod layout;
pub mod problems;
pub mod queue;
pub mod render;
pub mod session;
pub mod state_store;
#[cfg(test)]
pub(crate) mod test_fixtures;

pub use error::ReaderError;
pub use export::{
    ExportFormat, ExportJob, ExportNaming, ExportProgress, ExportRequest, ExportSummary,
    OverwritePolicy, parse_range,
};
pub use layout::{
    LayoutOptions, ReadingDirection, ViewMode, spread_index, spread_label, spreads,
    spreads_with_wide_pages,
};
pub use problems::{PageProblem, ProblemKind, error_page, problem_kind};
pub use queue::{QueueDirection, ReadingQueue, queue_title};
pub use render::{
    DecodedPage, DecodedPageCache, NoDecodedPageCache, PageDelivery, PageRenderRequest,
    RenderTarget, Rendered, decode_page_bytes, decode_page_image, decoded_page_cached,
    plan_page_delivery, render_page, render_page_cached, render_page_from_image, render_page_on,
    render_spread, render_spread_cached, render_spread_from_images, render_spread_on, render_tile,
    render_tile_from_image,
};
pub use session::{
    OpenedComic, ReaderSession, SessionManager, SessionState, hash_from_key, session_key,
};
pub use state_store::{PersistedState, ReaderStateStore, RecentEntry};
