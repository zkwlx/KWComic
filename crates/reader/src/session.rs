//! 会话管理：打开漫画、读取/写回状态、维护最近列表。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use comic_archive::{PageSource, content_hash};
use comic_core::clock::{Clock, SystemClock};
use comic_imaging::{Filters, Rotation};
use serde::{Deserialize, Serialize};

use crate::error::ReaderError;
use crate::layout::{LayoutOptions, ReadingDirection, ViewMode, spreads};
use crate::queue::{QueueDirection, ReadingQueue};
use crate::state_store::{PersistedState, ReaderStateStore, RecentEntry};

/// 会话内的可变状态。
#[derive(Debug, Clone, PartialEq)]
pub struct SessionState {
    pub current_page: u32,
    pub read: bool,
    pub bookmarks: [i32; 3],
    pub filters: Filters,
    pub rotation: Rotation,
    pub layout: LayoutOptions,
    /// 图像调整（`b-10c0g20`；空串 = 不调整，见 READ-19）。
    pub image_filters: String,
    /// 逐页旋转覆盖（页 → 角度；未命中时用 `rotation`，见 READ-10）。
    pub page_rotation: std::collections::HashMap<u32, u16>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            current_page: 1,
            read: false,
            bookmarks: [-1, -1, -1],
            image_filters: String::new(),
            page_rotation: std::collections::HashMap::new(),
            filters: Filters::NONE,
            rotation: Rotation::None,
            layout: LayoutOptions::default(),
        }
    }
}

/// 打开的漫画会话。
pub struct ReaderSession {
    pub id: String,
    pub path: PathBuf,
    pub hash: String,
    pub title: String,
    pub page_count: u32,
    /// 页来源用 `Arc` 持有：渲染可以在**不持有会话锁**的情况下进行，
    /// 否则快速翻页要排队等预取渲染完（2026-09-27 性能修复）。
    pub source: Arc<dyn PageSource>,
    pub state: SessionState,
    /// 逐页尺寸缓存（连续滚动占位用；惰性填充）。
    pub page_sizes: Vec<Option<(u32, u32)>>,
    /// 阅读中出现的问题页（READ-30：损坏/加密/截断的汇总）。
    pub problems: Vec<crate::problems::PageProblem>,
}

impl std::fmt::Debug for ReaderSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReaderSession")
            .field("id", &self.id)
            .field("path", &self.path)
            .field("page_count", &self.page_count)
            .finish()
    }
}

/// `open` 的返回：供前端初始化视图。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedComic {
    pub session_id: String,
    /// 全部页旋转角度（0/90/180/270）。
    pub rotation: u16,
    /// 逐页旋转覆盖（页 → 角度；未命中时用 `rotation`，见 READ-10）。
    pub page_rotation: std::collections::HashMap<u32, u16>,
    /// 图像调整（`b-10c0g20`；空串 = 不调整，见 READ-19）。
    pub image_filters: String,
    /// 会话键（独立文件为 `f:<hash>`；Slint 版用它做磁盘交付缓存的内容标识）。
    pub key: String,
    pub title: String,
    pub page_count: u32,
    pub current_page: u32,
    pub read: bool,
    pub bookmarks: [i32; 3],
    pub layout: LayoutOptions,
    pub spreads: Vec<Vec<u32>>,
}

/// 会话摘要（供 UI 查询）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub session_id: String,
    /// 全部页旋转角度（0/90/180/270）。
    pub rotation: u16,
    /// 逐页旋转覆盖（页 → 角度）。
    pub page_rotation: std::collections::HashMap<u32, u16>,
    pub key: String,
    pub title: String,
    pub page_count: u32,
    pub current_page: u32,
    pub read: bool,
    pub bookmarks: [i32; 3],
    pub layout: LayoutOptions,
    /// 图像调整（`b-10c0g20`；空串 = 不调整）。
    pub image_filters: String,
}

pub struct SessionManager {
    store: Arc<ReaderStateStore>,
    sessions: Mutex<HashMap<String, Arc<Mutex<ReaderSession>>>>,
    /// 阅读队列（READ-03）：多选顺序或同目录邻居，索引由 `retarget` 维护。
    queue: Mutex<ReadingQueue>,
    /// 内置后端失败时是否退到系统 `7z`/`unrar`（M8-3；默认关闭，由设置开启）。
    external_archive_fallback: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for SessionManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionManager").finish()
    }
}

impl SessionManager {
    pub fn new(store: Arc<ReaderStateStore>) -> Self {
        Self {
            store,
            sessions: Mutex::new(HashMap::new()),
            queue: Mutex::new(ReadingQueue::default()),
            external_archive_fallback: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// 设置「外部 7z/unrar 后备」开关（阅读器启动与设置变更时调用）。
    pub fn set_external_archive_fallback(&self, enabled: bool) {
        self.external_archive_fallback
            .store(enabled, std::sync::atomic::Ordering::SeqCst);
    }

    /// 打开漫画（使用系统时钟）。
    pub fn open(
        &self,
        path: impl AsRef<Path>,
        start_page: Option<u32>,
    ) -> Result<OpenedComic, ReaderError> {
        self.open_at(path, start_page, SystemClock.now_unix())
    }

    /// 打开漫画并更新阅读队列（READ-03）。
    ///
    /// 队列来源优先级：显式多选顺序 → 现有队列里已包含该文件（按队列继续）→ 同目录自然序推断。
    pub fn open_with_queue(
        &self,
        path: impl AsRef<Path>,
        start_page: Option<u32>,
        explicit_queue: Option<&[PathBuf]>,
    ) -> Result<OpenedComic, ReaderError> {
        let current = path.as_ref().to_path_buf();
        let opened = self.open(&current, start_page)?;
        let mut queue = self
            .queue
            .lock()
            .map_err(|_| ReaderError::State("队列锁失效".to_string()))?;
        let mut next = match explicit_queue {
            Some(paths) if !paths.is_empty() => ReadingQueue::from_paths(paths, &current),
            _ => {
                if queue.retarget(&current) {
                    return Ok(opened);
                }
                ReadingQueue::from_directory(&current)
            }
        };
        if next.is_empty() && explicit_queue.is_none() {
            // 推断不出邻居时至少保留当前文件，避免队列在两端之间来回跳
            next = ReadingQueue::from_paths(std::slice::from_ref(&current), &current);
        }
        *queue = next;
        Ok(opened)
    }

    /// 当前会话所属队列（未登记时按目录推断，不改写已存队列）。
    pub fn queue_for_session(&self, session_id: &str) -> Result<ReadingQueue, ReaderError> {
        let session = self.session(session_id)?;
        let path = {
            let guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            guard.path.clone()
        };
        let queue = self
            .queue
            .lock()
            .map_err(|_| ReaderError::State("队列锁失效".to_string()))?;
        if queue.contains(&path) {
            return Ok(queue.clone());
        }
        let inferred = ReadingQueue::from_directory(&path);
        if inferred.is_empty() {
            return Ok(ReadingQueue::from_paths(std::slice::from_ref(&path), &path));
        }
        Ok(inferred)
    }

    /// 相邻一部漫画的路径（只窥视，不移动索引；打开失败时当前漫画不受影响）。
    pub fn adjacent_path(
        &self,
        session_id: &str,
        direction: QueueDirection,
    ) -> Result<Option<PathBuf>, ReaderError> {
        Ok(self
            .queue_for_session(session_id)?
            .peek(direction)
            .map(Path::to_path_buf))
    }

    /// 打开漫画（显式时间戳，便于测试）。
    pub fn open_at(
        &self,
        path: impl AsRef<Path>,
        start_page: Option<u32>,
        now: i64,
    ) -> Result<OpenedComic, ReaderError> {
        let path = path.as_ref().to_path_buf();
        let hash = hash_for(&path)?;
        let source: Arc<dyn PageSource> = Arc::from(open_source(
            &path,
            self.external_archive_fallback
                .load(std::sync::atomic::Ordering::SeqCst),
        )?);
        let page_count = source.page_count() as u32;
        let title = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("未命名")
            .to_string();

        let mut state = match self.store.load(&hash)? {
            Some(persisted) => session_state_from_persisted(&persisted),
            None => SessionState::default(),
        };
        state.current_page = start_page
            .unwrap_or(state.current_page)
            .clamp(1, page_count.max(1));

        let id = format!("sess-{}", nanoid::nanoid!(10));
        let session = ReaderSession {
            id: id.clone(),
            path,
            hash,
            title,
            page_count,
            source,
            state,
            page_sizes: Vec::new(),
            problems: Vec::new(),
        };

        let opened = OpenedComic {
            rotation: rotation_degrees(session.state.rotation),
            page_rotation: session.state.page_rotation.clone(),
            image_filters: session.state.image_filters.clone(),
            session_id: id.clone(),
            key: session_key(&session.hash),
            title: session.title.clone(),
            page_count,
            current_page: session.state.current_page,
            read: session.state.read,
            bookmarks: session.state.bookmarks,
            layout: session.state.layout,
            spreads: page_spreads(&session),
        };

        self.store.save(
            &session.hash,
            &session.path,
            &session.title,
            session.page_count,
            &PersistedState {
                image_filters: session.state.image_filters.clone(),
                rotation: rotation_degrees(session.state.rotation),
                page_rotation: serde_json::to_string(&session.state.page_rotation)
                    .unwrap_or_else(|_| "{}".to_string()),
                current_page: session.state.current_page,
                read: session.state.read,
                bookmark1: session.state.bookmarks[0],
                bookmark2: session.state.bookmarks[1],
                bookmark3: session.state.bookmarks[2],
                view_mode: view_mode_key(session.state.layout.mode).to_string(),
                reading_direction: direction_key(session.state.layout.direction).to_string(),
                cover_single: session.state.layout.cover_single,
                offset: session.state.layout.offset,
            },
            now,
        )?;
        // 阅读账本：每次真正打开（含队列里翻到下一部）记一次「打开次数」；
        // 阅读秒数由界面层按活动节奏累加（见 `crates/app` 的 ReadingClock）。
        self.store.note_opened(&session.hash)?;

        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| ReaderError::State("会话表锁失效".to_string()))?;
        // 回收上一个会话（2026-10-02）：应用只使用「当前会话」，旧会话却一直攥着
        // `Arc<dyn PageSource>`（zip 文件句柄；外部 7z 后备时是解压出的临时目录）——
        // 用队列连读几十卷就是几十个句柄/临时目录留到退出。在途渲染各自持有 `Arc`，
        // 这里把表项丢掉只回收「表里的那一份引用」，不会打断正在跑的渲染。
        sessions.clear();
        sessions.insert(id, Arc::new(Mutex::new(session)));
        Ok(opened)
    }

    /// 取会话句柄。
    pub fn session(&self, id: &str) -> Result<Arc<Mutex<ReaderSession>>, ReaderError> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| ReaderError::State("会话表锁失效".to_string()))?;
        sessions
            .get(id)
            .cloned()
            .ok_or_else(|| ReaderError::SessionNotFound(id.to_string()))
    }

    /// 当前会话的屏划分。
    pub fn spreads(&self, id: &str) -> Result<Vec<Vec<u32>>, ReaderError> {
        let session = self.session(id)?;
        let guard = session
            .lock()
            .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
        Ok(page_spreads(&guard))
    }

    pub fn summary(&self, id: &str) -> Result<SessionSummary, ReaderError> {
        let session = self.session(id)?;
        let guard = session
            .lock()
            .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
        Ok(state_to_summary(&guard))
    }

    /// 设置旋转：`page = None` 应用到全部页，`Some(page)` 只覆盖该页（READ-10）。
    pub fn set_rotation(
        &self,
        id: &str,
        page: Option<u32>,
        degrees: u16,
    ) -> Result<SessionSummary, ReaderError> {
        let session = self.session(id)?;
        let (summary, target, state) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            let normalized = degrees % 360;
            match page {
                None => {
                    guard.state.rotation = rotation_from_degrees(normalized);
                    guard.state.page_rotation.clear();
                }
                Some(page) => {
                    if normalized == rotation_degrees(guard.state.rotation) {
                        guard.state.page_rotation.remove(&page);
                    } else {
                        guard.state.page_rotation.insert(page, normalized);
                    }
                }
            }
            (
                state_to_summary(&guard),
                PersistTarget::of(&guard),
                persisted_from(&guard),
            )
        };
        self.store.save(
            &target.hash,
            &target.path,
            &target.title,
            target.page_count,
            &state,
            SystemClock.now_unix(),
        )?;
        Ok(summary)
    }

    /// 设置图像调整并持久化（READ-19）；返回最新会话摘要。
    pub fn set_filters(&self, id: &str, filters: &str) -> Result<SessionSummary, ReaderError> {
        let session = self.session(id)?;
        let (summary, target, state) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            guard.state.image_filters = filters.to_string();
            (
                state_to_summary(&guard),
                PersistTarget::of(&guard),
                persisted_from(&guard),
            )
        };
        self.store.save(
            &target.hash,
            &target.path,
            &target.title,
            target.page_count,
            &state,
            SystemClock.now_unix(),
        )?;
        Ok(summary)
    }

    /// 按会话键查找会话（`f:<hash>` 或 `l:<uuid>:<id>:<hash>`）。
    pub fn session_by_key(&self, key: &str) -> Result<Arc<Mutex<ReaderSession>>, ReaderError> {
        let hash =
            hash_from_key(key).ok_or_else(|| ReaderError::SessionNotFound(key.to_string()))?;
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| ReaderError::State("会话表锁失效".to_string()))?;
        sessions
            .values()
            .find(|session| {
                session
                    .lock()
                    .map(|guard| guard.hash == hash)
                    .unwrap_or(false)
            })
            .cloned()
            .ok_or_else(|| ReaderError::SessionNotFound(key.to_string()))
    }

    /// 更新阅读进度并持久化；`page` 会被钳制到有效范围。
    pub fn set_progress(
        &self,
        id: &str,
        page: u32,
        read: bool,
    ) -> Result<SessionSummary, ReaderError> {
        let session = self.session(id)?;
        let (summary, persisted, target) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            guard.state.current_page = page.clamp(1, guard.page_count.max(1));
            // 读到最后一页自动标记已读（见 docs/06 READ-16）
            guard.state.read =
                read || (guard.page_count > 0 && guard.state.current_page == guard.page_count);
            (
                state_to_summary(&guard),
                persisted_from(&guard),
                PersistTarget::of(&guard),
            )
        };
        self.store.save(
            &target.hash,
            &target.path,
            &target.title,
            target.page_count,
            &persisted,
            SystemClock.now_unix(),
        )?;
        Ok(summary)
    }

    /// 设置/清除书签（`page = None` 表示清除）。
    pub fn set_bookmark(
        &self,
        id: &str,
        slot: usize,
        page: Option<u32>,
    ) -> Result<SessionSummary, ReaderError> {
        let session = self.session(id)?;
        let (summary, persisted, target) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            if slot > 2 {
                return Err(ReaderError::InvalidBookmarkSlot(slot));
            }
            guard.state.bookmarks[slot] = match page {
                Some(page) => page.clamp(1, guard.page_count.max(1)) as i32,
                None => -1,
            };
            (
                state_to_summary(&guard),
                persisted_from(&guard),
                PersistTarget::of(&guard),
            )
        };
        self.store.save(
            &target.hash,
            &target.path,
            &target.title,
            target.page_count,
            &persisted,
            SystemClock.now_unix(),
        )?;
        Ok(summary)
    }

    /// 更新版式（单页/双页/连续、方向、封面单页、偏移）。
    pub fn set_layout(
        &self,
        id: &str,
        layout: LayoutOptions,
    ) -> Result<SessionSummary, ReaderError> {
        let session = self.session(id)?;
        let (summary, persisted, target) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            guard.state.layout = layout;
            (
                state_to_summary(&guard),
                persisted_from(&guard),
                PersistTarget::of(&guard),
            )
        };
        self.store.save(
            &target.hash,
            &target.path,
            &target.title,
            target.page_count,
            &persisted,
            SystemClock.now_unix(),
        )?;
        Ok(summary)
    }

    /// 更新图像调整参数（滤镜/旋转）。
    pub fn set_image_options(
        &self,
        id: &str,
        filters: Filters,
        rotation: Rotation,
    ) -> Result<SessionSummary, ReaderError> {
        let session = self.session(id)?;
        let mut guard = session
            .lock()
            .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
        // 注意：图像调整目前仅会话内有效；持久化在 M4（READ-19）接入
        guard.state.filters = filters;
        guard.state.rotation = rotation;
        Ok(state_to_summary(&guard))
    }

    pub fn close(&self, id: &str) -> bool {
        self.sessions
            .lock()
            .map(|mut map| map.remove(id).is_some())
            .unwrap_or(false)
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<RecentEntry>, ReaderError> {
        self.store.recent(limit)
    }

    /// 累加某部漫画的阅读时长（秒；阅读器界面层的账本按 hash 记账）。
    pub fn add_reading_seconds(&self, hash: &str, seconds: i64) -> Result<(), ReaderError> {
        self.store.add_reading_seconds(hash, seconds)
    }

    pub fn clear_recent(&self) -> Result<(), ReaderError> {
        self.store.clear_recent()
    }

    /// 逐页尺寸（首次调用时探测并缓存，失败页为 `None`）。
    ///
    /// 探测要逐个读文件头，**不能在持锁时做**（2026-10-02 源码复查 P1-3）：锁内只取走
    /// `Arc<PageSource>` 与页数，锁外探测，最后回锁写缓存。否则 UI 线程任何取同一把锁的
    /// 调用（`set_progress` / `set_layout` / `session()`）会在这几百毫秒里被挡住。
    /// 并发探测同一个会话时后到的结果覆盖先到的——同一份 `PageSource`、同一页数，结果一致。
    pub fn page_sizes(&self, id: &str) -> Result<Vec<Option<(u32, u32)>>, ReaderError> {
        let session = self.session(id)?;
        let (page_count, source, cached) = {
            let guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            (
                guard.page_count,
                Arc::clone(&guard.source),
                guard.page_sizes.clone(),
            )
        };
        if cached.len() == page_count as usize {
            return Ok(cached);
        }
        let mut sizes = Vec::with_capacity(page_count as usize);
        for index in 0..page_count as usize {
            let size = source
                .read_page(index)
                .ok()
                .and_then(|bytes| comic_imaging::probe_dimensions(&bytes));
            sizes.push(size);
        }
        if let Ok(mut guard) = session.lock() {
            // 只在缓存还没写满时落库：并发探测的值一致，先写进去的那份就是答案
            if guard.page_sizes.len() != page_count as usize {
                guard.page_sizes = sizes.clone();
            }
        }
        Ok(sizes)
    }
}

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
pub(crate) fn open_source(
    path: &Path,
    external_fallback: bool,
) -> Result<Box<dyn PageSource>, ReaderError> {
    // PDF 不走页面流：由应用层用 pdfium 渲染（`docs/12` §5 R1）或交给系统程序打开。
    // 这里明确拒绝，避免把「页数 0 的空会话」当成正常会话传下去。
    if is_pdf_path(path) {
        return Err(ReaderError::Archive(
            comic_archive::ArchiveError::Unsupported(
                "PDF 需要由应用用 pdfium 渲染（见 docs/12 §5 R1）".to_string(),
            ),
        ));
    }
    // M8-3：设置开启时，内置后端失败会退到系统 7z/unrar（解到临时目录后按目录读）
    Ok(comic_archive::open_path_with_fallback(
        path,
        external_fallback,
    )?)
}

/// 是否为 PDF（应用层自渲染格式，见 [`open_source`]）。
fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _dir: tempfile::TempDir,
        store: Arc<ReaderStateStore>,
        manager: SessionManager,
        opened: OpenedComic,
        path: PathBuf,
    }

    fn fixture(pages: u32) -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = crate::test_fixtures::write_cbz(dir.path(), "book.cbz", pages, 120, 180);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = SessionManager::new(store.clone());
        let opened = manager
            .open_at(&path, None, 1_700_000_000)
            .expect("打开失败");
        Fixture {
            _dir: dir,
            store,
            manager,
            opened,
            path,
        }
    }

    #[test]
    fn open_reports_default_left_to_right_double_page_layout() {
        let fixture = fixture(6);
        let opened = &fixture.opened;
        assert_eq!(opened.title, "book.cbz");
        assert_eq!(opened.page_count, 6);
        assert_eq!(opened.current_page, 1);
        assert!(!opened.read);
        assert_eq!(opened.layout.mode, ViewMode::Double);
        assert_eq!(opened.layout.direction, ReadingDirection::LeftToRight);
        assert!(
            opened.key.starts_with("f:"),
            "key 应为 f:<hash> 形式: {}",
            opened.key
        );
        assert_eq!(
            opened.spreads,
            vec![vec![1], vec![2, 3], vec![4, 5], vec![6]],
            "默认应为封面单页的双页排布"
        );
    }

    #[test]
    fn progress_is_clamped_and_persisted_across_sessions() {
        let fixture = fixture(6);
        let id = fixture.opened.session_id.clone();

        let summary = fixture
            .manager
            .set_progress(&id, 99, false)
            .expect("设置进度");
        assert_eq!(summary.current_page, 6, "页码应被钳制到最后一页");
        assert!(summary.read, "读到最后一页应自动标记已读");

        // 新 manager 复用同一个状态库，模拟重新打开应用
        let reopened_manager = SessionManager::new(fixture.store.clone());
        let reopened = reopened_manager
            .open_at(&fixture.path, None, 1_700_000_100)
            .expect("重新打开");
        assert_eq!(reopened.current_page, 6);
        assert!(reopened.read);
    }

    #[test]
    fn start_page_overrides_persisted_progress() {
        let fixture = fixture(6);
        fixture
            .manager
            .set_progress(&fixture.opened.session_id, 4, false)
            .expect("进度");

        let reopened_manager = SessionManager::new(fixture.store.clone());
        let reopened = reopened_manager
            .open_at(&fixture.path, Some(2), 1_700_000_200)
            .expect("重新打开");
        assert_eq!(reopened.current_page, 2, "显式页码应覆盖已保存进度");
    }

    #[test]
    fn bookmarks_persist_and_can_be_cleared() {
        let fixture = fixture(6);
        let id = fixture.opened.session_id.clone();

        fixture
            .manager
            .set_bookmark(&id, 0, Some(4))
            .expect("设置书签");
        let summary = fixture
            .manager
            .set_bookmark(&id, 1, Some(2))
            .expect("设置书签");
        assert_eq!(summary.bookmarks, [4, 2, -1]);

        let reopened_manager = SessionManager::new(fixture.store.clone());
        let reopened = reopened_manager
            .open_at(&fixture.path, None, 1_700_000_300)
            .expect("重新打开");
        assert_eq!(reopened.bookmarks, [4, 2, -1], "书签应持久化");

        let cleared = fixture
            .manager
            .set_bookmark(&id, 0, None)
            .expect("清除书签");
        assert_eq!(cleared.bookmarks[0], -1);
        assert!(matches!(
            fixture.manager.set_bookmark(&id, 5, Some(1)),
            Err(ReaderError::InvalidBookmarkSlot(5))
        ));
    }

    #[test]
    fn layout_changes_persist() {
        let fixture = fixture(6);
        let id = fixture.opened.session_id.clone();
        let layout = LayoutOptions {
            mode: ViewMode::Single,
            direction: ReadingDirection::RightToLeft,
            cover_single: false,
            offset: 1,
        };
        fixture.manager.set_layout(&id, layout).expect("设置版式");

        let reopened_manager = SessionManager::new(fixture.store.clone());
        let reopened = reopened_manager
            .open_at(&fixture.path, None, 1_700_000_400)
            .expect("重新打开");
        assert_eq!(reopened.layout, layout);
        assert_eq!(reopened.spreads.len(), 6, "单页模式每页一屏");
    }

    #[test]
    fn persists_image_filters_per_comic() {
        let fixture = fixture(4);
        let updated = fixture
            .manager
            .set_filters(&fixture.opened.session_id, "b10c-5g20")
            .expect("设置调整");
        assert_eq!(updated.image_filters, "b10c-5g20");

        // 重开同一文件：调整值随内容哈希持久化
        let reopened = fixture
            .manager
            .open_at(&fixture.path, None, 1_700_000_500)
            .expect("重开");
        assert_eq!(reopened.image_filters, "b10c-5g20");
    }

    #[test]
    fn persists_per_page_and_all_page_rotation() {
        let fixture = fixture(4);
        let updated = fixture
            .manager
            .set_rotation(&fixture.opened.session_id, Some(3), 90)
            .expect("逐页旋转");
        assert_eq!(updated.page_rotation.get(&3), Some(&90));
        assert_eq!(updated.rotation, 0, "逐页旋转不影响全局");

        let all = fixture
            .manager
            .set_rotation(&fixture.opened.session_id, None, 270)
            .expect("全部页旋转");
        assert_eq!(all.rotation, 270);
        assert!(all.page_rotation.is_empty(), "应用全部页后清空逐页覆盖");

        let reopened = fixture
            .manager
            .open_at(&fixture.path, None, 1_700_000_600)
            .expect("重开");
        assert_eq!(reopened.rotation, 270, "旋转应持久化");
    }

    #[test]
    fn opening_pdf_reports_unsupported_with_pdfium_hint() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sample.pdf");
        std::fs::write(&path, b"%PDF-1.4\n1 0 obj<</Type/Catalog>>endobj\n%%EOF").expect("写 PDF");
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = SessionManager::new(store);

        let error = manager.open(&path, None).expect_err("PDF 应明确报不支持");
        assert!(
            error.to_string().contains("pdfium"),
            "错误里应指向 pdfium 方案：{error}"
        );
    }

    #[test]
    fn unknown_session_reports_not_found() {
        let fixture = fixture(2);
        let err = fixture.manager.summary("sess-missing").expect_err("应报错");
        assert!(matches!(err, ReaderError::SessionNotFound(_)), "{err:?}");
        assert!(fixture.manager.spreads("sess-missing").is_err());
        assert!(matches!(
            fixture.manager.session_by_key("f:nonexistent"),
            Err(ReaderError::SessionNotFound(_))
        ));
    }

    #[test]
    fn session_can_be_resolved_by_comic_key() {
        let fixture = fixture(4);
        let key = fixture.opened.key.clone();
        let session = fixture.manager.session_by_key(&key).expect("按键查找");
        let guard = session.lock().expect("锁");
        assert_eq!(guard.page_count, 4);
        assert_eq!(guard.hash, key.trim_start_matches("f:"));
    }

    #[test]
    fn parses_hash_from_both_key_flavours() {
        assert_eq!(hash_from_key("f:abc:4096").as_deref(), Some("abc:4096"));
        assert_eq!(hash_from_key("f:abc").as_deref(), Some("abc"));
        assert_eq!(
            hash_from_key("l:lib-uuid:34:abc:4096").as_deref(),
            Some("abc:4096")
        );
        assert_eq!(hash_from_key("f:"), None);
        assert_eq!(hash_from_key("l:lib-uuid:34"), None);
        assert_eq!(hash_from_key("nope"), None);
    }

    #[test]
    fn recent_list_reflects_opened_comics() {
        let fixture = fixture(3);
        let recent = fixture.manager.recent(5).expect("最近列表");
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].title, "book.cbz");
        assert_eq!(recent[0].page_count, 3);

        assert!(fixture.manager.close(&fixture.opened.session_id));
        assert!(!fixture.manager.close(&fixture.opened.session_id));
    }

    #[test]
    fn multi_select_queue_keeps_selection_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let volumes: Vec<PathBuf> = ["第10卷.cbz", "第2卷.cbz", "第1卷.cbz"]
            .iter()
            .map(|name| crate::test_fixtures::write_cbz(dir.path(), name, 2, 60, 80))
            .collect();
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = SessionManager::new(store);
        let opened = manager
            .open_with_queue(&volumes[0], None, Some(&volumes))
            .expect("打开失败");

        let queue = manager.queue_for_session(&opened.session_id).expect("队列");
        assert_eq!(queue.paths(), volumes.as_slice(), "顺序应与选择顺序一致");
        assert_eq!(queue.position(), 1);
        assert_eq!(
            manager
                .adjacent_path(&opened.session_id, QueueDirection::Previous)
                .expect("上一部"),
            None
        );
        assert_eq!(
            manager
                .adjacent_path(&opened.session_id, QueueDirection::Next)
                .expect("下一部"),
            Some(volumes[1].clone())
        );
    }

    #[test]
    fn opening_the_next_volume_moves_the_queue_index() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = crate::test_fixtures::write_cbz(dir.path(), "第1卷.cbz", 2, 60, 80);
        let second = crate::test_fixtures::write_cbz(dir.path(), "第2卷.cbz", 2, 60, 80);
        let third = crate::test_fixtures::write_cbz(dir.path(), "第10卷.cbz", 2, 60, 80);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = SessionManager::new(store);
        manager.open(&first, None).expect("打开第一卷");

        // 无显式队列时按同目录自然序推断（1 < 2 < 10）
        let opened_first = manager
            .open_with_queue(&first, None, None)
            .expect("打开第一卷");
        let queue = manager
            .queue_for_session(&opened_first.session_id)
            .expect("队列");
        assert_eq!(
            queue.paths(),
            &[first.clone(), second.clone(), third.clone()]
        );
        assert_eq!(queue.position(), 1);

        let next = manager
            .adjacent_path(&opened_first.session_id, QueueDirection::Next)
            .expect("下一部")
            .expect("存在下一部");
        assert_eq!(next, second);
        let opened_second = manager
            .open_with_queue(&next, None, None)
            .expect("打开下一部");
        let moved = manager
            .queue_for_session(&opened_second.session_id)
            .expect("队列");
        assert_eq!(moved.position(), 2, "打开后索引应移动");
        assert_eq!(moved.paths(), queue.paths(), "队列内容不应被重建");

        // 队列两端：第三部之后没有下一部
        let opened_third = manager
            .open_with_queue(&third, None, None)
            .expect("打开第三部");
        assert_eq!(
            manager
                .adjacent_path(&opened_third.session_id, QueueDirection::Next)
                .expect("下一部"),
            None
        );
    }

    #[test]
    fn queue_falls_back_to_the_current_file_when_alone() {
        let fixture = fixture(3);
        let queue = fixture
            .manager
            .queue_for_session(&fixture.opened.session_id)
            .expect("队列");
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.position(), 1);
        assert!(!queue.contains(Path::new("/nope.cbz")));
    }

    /// 打开新会话会回收旧会话：旧会话的句柄不该陪跑一整场阅读（2026-10-02）。
    #[test]
    fn opening_a_comic_releases_the_previous_session() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = crate::test_fixtures::write_cbz(dir.path(), "第1卷.cbz", 2, 60, 80);
        let second = crate::test_fixtures::write_cbz(dir.path(), "第2卷.cbz", 2, 60, 80);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = SessionManager::new(store);

        let opened_first = manager.open(&first, None).expect("打开第一卷");
        let opened_second = manager.open(&second, None).expect("打开第二卷");

        assert!(
            manager.session(&opened_second.session_id).is_ok(),
            "当前会话应在"
        );
        assert!(
            matches!(
                manager.session(&opened_first.session_id),
                Err(ReaderError::SessionNotFound(_))
            ),
            "上一个会话应已回收（句柄 / 临时目录不再挂着）"
        );
    }

    /// 尺寸探测不持锁（2026-10-02 P1-3）：并发探测 + 同时写进度不应互相卡住，
    /// 且缓存写回后两次探测结果一致。
    #[test]
    fn page_sizes_probes_without_holding_the_session_lock() {
        let fixture = fixture(6);
        let id = fixture.opened.session_id.clone();
        let manager = Arc::new(fixture.manager);
        let mut handles = Vec::new();
        for _ in 0..3 {
            let manager = Arc::clone(&manager);
            let id = id.clone();
            handles.push(std::thread::spawn(move || {
                manager.page_sizes(&id).expect("探测尺寸")
            }));
        }
        // 探测在跑的同时写进度：拿得到锁就说明探测没把锁攥在自己手里
        manager.set_progress(&id, 3, false).expect("写进度");
        let probed = handles.pop().expect("句柄").join().expect("线程");
        for handle in handles {
            handle.join().expect("线程");
        }
        assert_eq!(probed.len(), 6, "六页都要有探测结果");
        assert_eq!(
            manager.page_sizes(&id).expect("再探测"),
            probed,
            "命中缓存后结果一致"
        );
    }
}
