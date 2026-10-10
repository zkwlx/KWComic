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

/// 逐页尺寸：`(宽, 高)`，索引 0 = 第 1 页；`None` = 该页没有尺寸（探测失败 / 来源不提供）。
pub type PageSizes = Vec<Option<(u32, u32)>>;

/// 命名书签（`docs/06` READ-17 扩展）：无限位、带名字，跟内容哈希一起落阅读状态库。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedBookmark {
    /// 1 起页码。
    pub page: u32,
    pub name: String,
    /// 加入时刻（UTC 秒；列表按加入顺序展示）。
    #[serde(default)]
    pub created_at: i64,
}

/// 逐书固定的显示设置（`docs/06` READ-29 附：「只对本书生效」）。
///
/// `pinned = false`（默认）时全部跟随全局偏好；`pinned = true` 时打开本书**不**用全局偏好
/// 覆盖版式（模式 / 方向 / 封面单页取本书自己的 `layout`），裁白边与跨页拆分取这里的值。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BookOverrides {
    /// 是否固定（`false` = 全部跟随全局偏好）。
    pub pinned: bool,
    /// 自动裁白边（`docs/06` READ-32）的逐书值。
    pub crop_borders: bool,
    /// 拆分宽页（`docs/06` READ-32 附）的逐书值。
    pub split_wide_pages: bool,
}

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
    /// 手动跨页标记覆盖（页 → 是否跨页；没出现的页按启发式判定，READ-05）。
    pub wide_page_overrides: std::collections::HashMap<u32, bool>,
    /// 逐书固定的显示设置（「只对本书生效」；READ-29 附）。
    pub book_overrides: BookOverrides,
    /// 命名书签（READ-17 扩展）：按加入顺序排列（下标 = 界面模型下标）。
    pub named_bookmarks: Vec<NamedBookmark>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            current_page: 1,
            read: false,
            bookmarks: [-1, -1, -1],
            image_filters: String::new(),
            page_rotation: std::collections::HashMap::new(),
            wide_page_overrides: std::collections::HashMap::new(),
            book_overrides: BookOverrides::default(),
            named_bookmarks: Vec::new(),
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
    pub page_sizes: PageSizes,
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
    /// 缓存的逐页尺寸（`docs/12` R11 第②步）：非空 = 上次打开探测过，
    /// 这次打开可以直接判宽页 / 算占位，不必逐页解码。
    pub page_sizes: PageSizes,
    /// 手动跨页标记（READ-05）：页 → 是否跨页；没出现的页按「宽 > 高」启发式判。
    pub wide_page_overrides: std::collections::HashMap<u32, bool>,
    /// 逐书固定的显示设置（READ-29 附「只对本书生效」）。
    pub book_overrides: BookOverrides,
    /// 命名书签（READ-17 扩展）。
    pub named_bookmarks: Vec<NamedBookmark>,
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
    /// pdfium 动态库路径（PDF 会话用；由应用层查找后注入，见 `docs/16` P0）。
    pdfium_library: Mutex<Option<PathBuf>>,
    /// 无痕阅读（READ-31）：打开漫画时跳过状态写回与「打开次数 / 最近」记账。
    /// 会话级开关，由界面在切换时同步（默认关闭）。
    incognito: std::sync::atomic::AtomicBool,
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
            pdfium_library: Mutex::new(None),
            incognito: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// 设置 pdfium 动态库路径（阅读器启动时调用；`None` = 没找到，PDF 会明确报错）。
    pub fn set_pdfium_library(&self, library: Option<PathBuf>) {
        if let Ok(mut slot) = self.pdfium_library.lock() {
            *slot = library;
        }
    }

    /// 设置「外部 7z/unrar 后备」开关（阅读器启动与设置变更时调用）。
    pub fn set_external_archive_fallback(&self, enabled: bool) {
        self.external_archive_fallback
            .store(enabled, std::sync::atomic::Ordering::SeqCst);
    }

    /// 无痕阅读开关（READ-31）：打开漫画时跳过状态写回与「打开次数」记账。
    ///
    /// 只影响**打开路径**（`store.save` / `note_opened`）；进度 / 时长 / 已读的写入由界面层
    /// 自己按同一个开关跳过（那些写入不走本模块）。
    pub fn set_incognito(&self, enabled: bool) {
        self.incognito
            .store(enabled, std::sync::atomic::Ordering::SeqCst);
        tracing::info!(enabled, "无痕阅读开关已更新");
    }

    /// 当前是否无痕（打开路径用）。
    pub fn incognito(&self) -> bool {
        self.incognito.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 打开漫画（使用系统时钟）。
    pub fn open(
        &self,
        path: impl AsRef<Path>,
        start_page: Option<u32>,
    ) -> Result<OpenedComic, ReaderError> {
        self.open_at_with_password(path, start_page, SystemClock.now_unix(), None)
    }

    /// 打开漫画并更新阅读队列（READ-03）。
    ///
    /// 队列来源优先级：显式多选顺序 → 现有队列里已包含该文件（按队列继续）→ 同目录自然序推断。
    pub fn open_with_queue(
        &self,
        path: impl AsRef<Path>,
        start_page: Option<u32>,
        explicit_queue: Option<&[PathBuf]>,
        password: Option<&str>,
    ) -> Result<OpenedComic, ReaderError> {
        let current = path.as_ref().to_path_buf();
        let opened =
            self.open_at_with_password(&current, start_page, SystemClock.now_unix(), password)?;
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

    /// 打开漫画（显式时间戳）：只在测试里用，生产路径走 [`SessionManager::open`]。
    #[cfg(test)]
    pub fn open_at(
        &self,
        path: impl AsRef<Path>,
        start_page: Option<u32>,
        now: i64,
    ) -> Result<OpenedComic, ReaderError> {
        self.open_at_with_password(path, start_page, now, None)
    }

    /// 打开漫画（显式时间戳 + 可选的 PDF 密码；`docs/16` P0 T3）。
    pub fn open_at_with_password(
        &self,
        path: impl AsRef<Path>,
        start_page: Option<u32>,
        now: i64,
        password: Option<&str>,
    ) -> Result<OpenedComic, ReaderError> {
        let path = path.as_ref().to_path_buf();
        let hash = hash_for(&path)?;
        let pdfium_library = self
            .pdfium_library
            .lock()
            .map_err(|_| ReaderError::State("pdfium 路径锁失效".to_string()))?
            .clone();
        let source: Arc<dyn PageSource> = Arc::from(open_source(
            &path,
            self.external_archive_fallback
                .load(std::sync::atomic::Ordering::SeqCst),
            pdfium_library.as_deref(),
            password,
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
            page_sizes: self
                .store
                .cached_page_sizes(&session.hash)
                .unwrap_or_default()
                .unwrap_or_default(),
            wide_page_overrides: session.state.wide_page_overrides.clone(),
            book_overrides: session.state.book_overrides,
            named_bookmarks: session.state.named_bookmarks.clone(),
        };

        // 无痕阅读（READ-31）：打开路径不写状态、不记「打开次数 / 最近」
        if self.incognito() {
            tracing::info!(path = %session.path.display(), "无痕阅读：跳过打开时的状态写回");
        } else {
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
                    wide_page_overrides: serde_json::to_string(&session.state.wide_page_overrides)
                        .unwrap_or_else(|_| "{}".to_string()),
                    book_overrides: serde_json::to_string(&session.state.book_overrides)
                        .unwrap_or_default(),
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
                },
                now,
            )?;
            // 阅读账本：每次真正打开（含队列里翻到下一部）记一次「打开次数」；
            // 阅读秒数由界面层按活动节奏累加（见 `crates/app` 的 ReadingClock）。
            self.store.note_opened(&session.hash)?;
        }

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

    /// 手动标记 / 取消某一页的跨页（`docs/06` READ-05）：
    /// `Some(true)` = 标记为跨页，`Some(false)` = 取消（即使启发式判成宽页），`None` = 恢复自动判定。
    ///
    /// 落在阅读状态库（跟内容哈希走）；书库对账时并入 `page_index`，写回 ComicInfo `<Pages>`。
    pub fn set_wide_page_override(
        &self,
        id: &str,
        page: u32,
        value: Option<bool>,
    ) -> Result<(), ReaderError> {
        let session = self.session(id)?;
        let (persisted, target) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            let page = page.clamp(1, guard.page_count.max(1));
            match value {
                Some(flag) => {
                    guard.state.wide_page_overrides.insert(page, flag);
                }
                None => {
                    guard.state.wide_page_overrides.remove(&page);
                }
            }
            (persisted_from(&guard), PersistTarget::of(&guard))
        };
        self.store.save(
            &target.hash,
            &target.path,
            &target.title,
            target.page_count,
            &persisted,
            SystemClock.now_unix(),
        )?;
        Ok(())
    }

    /// 逐书固定显示设置（「只对本书生效」，`docs/06` READ-29 附）。
    ///
    /// 版式三项（模式 / 方向 / 封面单页）本来就按书存，由 `set_layout` 写入；这里只负责
    /// 固定标记与裁白边 / 拆分宽页两个逐书开关，落阅读状态库（跟内容哈希走）。
    pub fn set_book_overrides(
        &self,
        id: &str,
        overrides: BookOverrides,
    ) -> Result<(), ReaderError> {
        let session = self.session(id)?;
        let (persisted, target) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            guard.state.book_overrides = overrides;
            (persisted_from(&guard), PersistTarget::of(&guard))
        };
        self.store.save(
            &target.hash,
            &target.path,
            &target.title,
            target.page_count,
            &persisted,
            SystemClock.now_unix(),
        )?;
        Ok(())
    }

    /// 加一条命名书签（`docs/06` READ-17 扩展）：`name` 不能为空（去空白后）。
    /// 返回更新后的完整列表（界面模型与它同序）。
    pub fn add_named_bookmark(
        &self,
        id: &str,
        page: u32,
        name: &str,
    ) -> Result<Vec<NamedBookmark>, ReaderError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ReaderError::Invalid("书签名字不能为空".to_string()));
        }
        let session = self.session(id)?;
        let (named, persisted, target) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            let page = page.clamp(1, guard.page_count.max(1));
            guard.state.named_bookmarks.push(NamedBookmark {
                page,
                name: name.to_string(),
                created_at: SystemClock.now_unix(),
            });
            (
                guard.state.named_bookmarks.clone(),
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
        Ok(named)
    }

    /// 给第 `index` 条命名书签改名（名字不能为空）；返回更新后的完整列表。
    pub fn rename_named_bookmark(
        &self,
        id: &str,
        index: usize,
        name: &str,
    ) -> Result<Vec<NamedBookmark>, ReaderError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ReaderError::Invalid("书签名字不能为空".to_string()));
        }
        let session = self.session(id)?;
        let (named, persisted, target) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            let Some(bookmark) = guard.state.named_bookmarks.get_mut(index) else {
                return Err(ReaderError::Invalid(format!("书签下标越界: {index}")));
            };
            bookmark.name = name.to_string();
            (
                guard.state.named_bookmarks.clone(),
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
        Ok(named)
    }

    /// 删掉第 `index` 条命名书签；返回更新后的完整列表。
    pub fn remove_named_bookmark(
        &self,
        id: &str,
        index: usize,
    ) -> Result<Vec<NamedBookmark>, ReaderError> {
        let session = self.session(id)?;
        let (named, persisted, target) = {
            let mut guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            if index >= guard.state.named_bookmarks.len() {
                return Err(ReaderError::Invalid(format!("书签下标越界: {index}")));
            }
            guard.state.named_bookmarks.remove(index);
            (
                guard.state.named_bookmarks.clone(),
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
        Ok(named)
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

    /// 把一条最近记录重新定位到新路径（文件被移动/重命名；进度按哈希复用）。
    pub fn relocate_recent(&self, old_path: &str, new_path: &str) -> Result<bool, ReaderError> {
        self.store.relocate_recent(old_path, new_path)
    }

    /// 从最近列表移除一条（只删展示记录，不动进度/书签；见 `ReaderStateStore::remove_recent`）。
    pub fn remove_recent(&self, hash: &str) -> Result<bool, ReaderError> {
        self.store.remove_recent(hash)
    }

    /// 目录（Outline，`docs/16` P2 / `docs/06` READ-27）：PDF 取 pdfium 书签树，其它格式空表。
    /// pdfium 读目录要重新打开文档，同样**不在会话锁里做**（`docs/16` D-PDF-3）。
    pub fn outline(&self, id: &str) -> Result<Vec<comic_archive::OutlineEntry>, ReaderError> {
        let session = self.session(id)?;
        let source = {
            let guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            Arc::clone(&guard.source)
        };
        Ok(source.outline())
    }

    /// 逐页尺寸（首次调用时探测并缓存，失败页为 `None`）。
    ///
    /// 探测要逐个读文件头，**不能在持锁时做**（2026-10-02 源码复查 P1-3）：锁内只取走
    /// `Arc<PageSource>` 与页数，锁外探测，最后回锁写缓存。否则 UI 线程任何取同一把锁的
    /// 调用（`set_progress` / `set_layout` / `session()`）会在这几百毫秒里被挡住。
    /// 并发探测同一个会话时后到的结果覆盖先到的——同一份 `PageSource`、同一页数，结果一致。
    pub fn page_sizes(&self, id: &str) -> Result<PageSizes, ReaderError> {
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
                .and_then(|bytes| comic_imaging::probe_dimensions(&bytes))
                .or_else(|| {
                    // 没有字节页的来源（PDF）用页面尺寸提示：连续滚动占位与宽幅识别都要它
                    source.page_meta(index).and_then(|meta| meta.dimension_hint)
                });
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

    /// 把逐页尺寸写进状态库（首开探测后调用；下次打开由 `OpenedComic.page_sizes` 直接带回）。
    ///
    /// 无痕 / 未打开过的会话没有 `reader_state` 行时是 no-op（不建行，符合无痕的约定）。
    pub fn save_page_sizes(&self, session_id: &str, sizes: &[Option<(u32, u32)>]) {
        if sizes.is_empty() {
            return;
        }
        let Ok(session) = self.session(session_id) else {
            return;
        };
        let hash = session
            .lock()
            .map(|guard| guard.hash.clone())
            .unwrap_or_default();
        if hash.is_empty() {
            return;
        }
        if let Err(error) = self.store.save_page_sizes(&hash, sizes) {
            tracing::warn!(%error, "逐页尺寸写回状态库失败（不影响阅读）");
        }
    }
}

mod persist;
#[cfg(test)]
mod tests;

pub use persist::*;
