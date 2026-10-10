//! 阅读器会话层：打开漫画、分屏配对、页解码、进度与书签持久化。
//!
//! 分层（见 `docs/06`）：
//! - `layout`：纯逻辑的页面配对（单页/双页/封面单页/偏移/方向）；
//! - `state_store`：独立模式的状态库（SQLite），按内容哈希记忆进度与书签；
//! - `session`：会话管理（打开/关闭/查询/写回）；
//! - `decode`：页字节 → 像素（解码 + EXIF 定向），滤镜/旋转/缩放/合成由应用层管线完成。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod decode;
pub mod error;
pub mod export;
pub mod layout;
pub mod problems;
pub mod queue;
pub mod session;
pub mod state_store;
#[cfg(test)]
pub(crate) mod test_fixtures;

pub use decode::decode_page_bytes;
pub use error::ReaderError;
pub use export::{
    ExportFormat, ExportJob, ExportNaming, ExportProgress, ExportRequest, ExportSummary,
    OverwritePolicy, parse_range,
};
pub use layout::{
    LayoutOptions, ReadingDirection, ViewMode, spread_index, spread_label, spreads,
    spreads_with_wide_pages,
};
pub use problems::{PageProblem, ProblemKind, problem_kind};
pub use queue::{QueueDirection, ReadingQueue, queue_title};
pub use session::{
    BookOverrides, NamedBookmark, OpenedComic, PageSizes, ReaderSession, SessionManager,
    SessionState, hash_from_key, session_key,
};
pub use state_store::{PersistedState, ReaderStateStore, RecentEntry};
