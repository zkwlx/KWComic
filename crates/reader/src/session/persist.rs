//! 会话状态的落盘映射（`crates/reader/src/session.rs` 的子模块）。
//!
//! 只做「内存会话状态 ↔ 持久化结构」的换算与几个键/路径小工具，不碰数据库：
//! 真正写库由父模块 `SessionManager` 调用 `ReaderStateStore` 完成。

use std::path::{Path, PathBuf};

use super::*;

/// 落盘时需要的会话标识信息（在锁内取出，锁外写库）。
pub(crate) struct PersistTarget {
    pub hash: String,
    pub path: PathBuf,
    pub title: String,
    pub page_count: u32,
}

impl PersistTarget {
    pub fn of(session: &ReaderSession) -> Self {
        Self {
            hash: session.hash.clone(),
            path: session.path.clone(),
            title: session.title.clone(),
            page_count: session.page_count,
        }
    }
}

/// 把会话状态转成持久化结构。
pub(crate) fn persisted_from(session: &ReaderSession) -> PersistedState {
    PersistedState {
        image_filters: session.state.image_filters.clone(),
        rotation: rotation_degrees(session.state.rotation),
        page_rotation: serde_json::to_string(&session.state.page_rotation)
            .unwrap_or_else(|_| "{}".to_string()),
        wide_page_overrides: serde_json::to_string(&session.state.wide_page_overrides)
            .unwrap_or_else(|_| "{}".to_string()),
        book_overrides: serde_json::to_string(&session.state.book_overrides).unwrap_or_default(),
        named_bookmarks: serde_json::to_string(&session.state.named_bookmarks)
            .unwrap_or_else(|_| "[]".to_string()),
        current_page: session.state.current_page,
        read: session.state.read,
        bookmark1: session.state.bookmarks[0],
        bookmark2: session.state.bookmarks[1],
        bookmark3: session.state.bookmarks[2],
        view_mode: view_mode_key(session.state.layout.mode).to_string(),
        reading_direction: direction_key(session.state.layout.direction).to_string(),
        cover_single: session.state.layout.cover_single,
        offset: session.state.layout.offset,
    }
}

/// `Rotation` → 角度。
pub(crate) fn rotation_degrees(rotation: Rotation) -> u16 {
    match rotation {
        Rotation::None => 0,
        Rotation::Cw90 => 90,
        Rotation::Cw180 => 180,
        Rotation::Cw270 => 270,
    }
}

/// 角度 → `Rotation`。
pub(crate) fn rotation_from_degrees(degrees: u16) -> Rotation {
    match degrees % 360 {
        90 => Rotation::Cw90,
        180 => Rotation::Cw180,
        270 => Rotation::Cw270,
        _ => Rotation::None,
    }
}

pub(crate) fn view_mode_key(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Single => "single",
        ViewMode::Double => "double",
        ViewMode::Continuous => "continuous",
        ViewMode::Tile => "tile",
    }
}

pub(crate) fn view_mode_from_key(key: &str) -> ViewMode {
    match key {
        "single" => ViewMode::Single,
        "continuous" => ViewMode::Continuous,
        "tile" => ViewMode::Tile,
        _ => ViewMode::Double,
    }
}

pub(crate) fn direction_key(direction: ReadingDirection) -> &'static str {
    match direction {
        ReadingDirection::LeftToRight => "leftToRight",
        ReadingDirection::RightToLeft => "rightToLeft",
    }
}

pub(crate) fn direction_from_key(key: &str) -> ReadingDirection {
    match key {
        "rightToLeft" => ReadingDirection::RightToLeft,
        _ => ReadingDirection::LeftToRight,
    }
}

/// 从持久化状态还原会话状态。
pub(crate) fn session_state_from_persisted(state: &PersistedState) -> SessionState {
    SessionState {
        current_page: state.current_page.max(1),
        read: state.read,
        bookmarks: [state.bookmark1, state.bookmark2, state.bookmark3],
        image_filters: state.image_filters.clone(),
        page_rotation: serde_json::from_str(&state.page_rotation).unwrap_or_default(),
        wide_page_overrides: serde_json::from_str(&state.wide_page_overrides).unwrap_or_default(),
        book_overrides: serde_json::from_str(&state.book_overrides).unwrap_or_default(),
        named_bookmarks: serde_json::from_str(&state.named_bookmarks).unwrap_or_default(),
        filters: Filters::NONE,
        rotation: rotation_from_degrees(state.rotation),
        layout: LayoutOptions {
            mode: view_mode_from_key(&state.view_mode),
            direction: direction_from_key(&state.reading_direction),
            cover_single: state.cover_single,
            offset: state.offset,
        },
    }
}

pub(crate) fn state_to_summary(session: &ReaderSession) -> SessionSummary {
    SessionSummary {
        rotation: rotation_degrees(session.state.rotation),
        page_rotation: session.state.page_rotation.clone(),
        image_filters: session.state.image_filters.clone(),
        session_id: session.id.clone(),
        key: session_key(&session.hash),
        title: session.title.clone(),
        page_count: session.page_count,
        current_page: session.state.current_page,
        read: session.state.read,
        bookmarks: session.state.bookmarks,
        layout: session.state.layout,
    }
}

/// 独立文件的会话键（见 `docs/02` 第 5.1 节）。
pub fn session_key(hash: &str) -> String {
    format!("f:{hash}")
}

/// 从会话键解析内容哈希（见 `docs/02` 第 5.1 节）。
///
/// - `f:<sha1>:<size>` → `<sha1>:<size>`
/// - `l:<uuid>:<comicId>:<hash>` → `<hash>`
pub fn hash_from_key(key: &str) -> Option<String> {
    if let Some(rest) = key.strip_prefix("f:") {
        return (!rest.is_empty()).then(|| rest.to_string());
    }
    if let Some(rest) = key.strip_prefix("l:") {
        let mut parts = rest.splitn(3, ':');
        parts.next()?;
        parts.next()?;
        return parts
            .next()
            .filter(|hash| !hash.is_empty())
            .map(str::to_string);
    }
    None
}

pub(crate) fn page_spreads(session: &ReaderSession) -> Vec<Vec<u32>> {
    spreads(session.page_count, &session.state.layout)
}

/// 计算文件的内容哈希（不存在时返回错误）。
pub(crate) fn hash_for(path: &Path) -> Result<String, ReaderError> {
    Ok(content_hash(path)?)
}

/// 打开底层页面来源。
///
/// `pdfium_library` 由应用层查找后注入（核心层不读环境变量，AGENTS §4）：
/// 没配 → PDF 明确报「需要 pdfium」；配了 → 交给 [`comic_archive::PdfPageSource`] 直接渲染
/// （`docs/16` P0 / D-PDF-2）。`password` 用于加密文件（PDF / ZIP / RAR / 7Z，`docs/04` §3/§9）：
/// `None` = 未加密或还没要到密码；密码只在内存，不落盘、不写日志。
pub(crate) fn open_source(
    path: &Path,
    external_fallback: bool,
    pdfium_library: Option<&Path>,
    password: Option<&str>,
) -> Result<Box<dyn PageSource>, ReaderError> {
    // PDF 没有字节页：页数 / 尺寸来自 pdfium，渲染走 `PageSource::render_page`（docs/16 D-PDF-2）
    if comic_archive::filter::is_pdf_path(path) {
        return Ok(comic_archive::open_source_with_pdfium(
            path,
            pdfium_library,
            password,
        )?);
    }
    // M8-3：设置开启时，内置后端失败会退到系统 7z/unrar（解到临时目录后按目录读）
    Ok(comic_archive::open_path_with_fallback_and_password(
        path,
        external_fallback,
        password,
    )?)
}
