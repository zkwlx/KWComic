//! 书库应用状态机：把 `comic-library-core` 的数据接到 Slint 模型上（docs/11 第 3.4 节）。
//!
//! 线程规则：SQLite 查询、扫描、封面解码都在后台线程；UI 线程只做
//! 「模型写入 + 图片句柄创建」。`slint::Image` 不是 Send，所以图片缓存留在 UI 线程的
//! thread-local 里（后台线程只传 RGBA 字节）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use comic_library_core::{
    ComicRow, FolderNode, Label, LibraryFilter, LibraryInfo, LibraryRegistry, LibraryStore,
    METADATA_DIR, ScanOptions, SearchQuery, SortDirection, SortKey, ViewCounts,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, SharedString, VecModel};

use crate::common as util;
use crate::library::covers::{CoverReady, CoverService};
use crate::{AppWindow, ComicCardData, ComicDetail, SidebarItem};

/// 排序下拉的顺序（与 types.slint 的 `Consts.sort-options` 一一对应）。
const SORT_KEYS: [SortKey; 12] = [
    SortKey::FileName,
    SortKey::Title,
    SortKey::Series,
    SortKey::Number,
    SortKey::Volume,
    SortKey::Publisher,
    SortKey::Year,
    SortKey::Rating,
    SortKey::PageCount,
    SortKey::Size,
    SortKey::Added,
    SortKey::LastOpened,
];

/// 封面工作线程数（docs/11 第 3.2 节的「图像渲染线程池」）。
const COVER_WORKERS: usize = 4;
/// 封面上限（LRU）：150 张 × ~400KB ≈ 60 MB。
const COVER_CACHE_LIMIT: usize = 150;
const SIDEBAR_WIDTH: f32 = 236.0;
const INSPECTOR_WIDTH: f32 = 320.0;

thread_local! {
    /// 已解码的封面（`slint::Image` 只能在 UI 线程持有）。
    static COVER_CACHE: RefCell<CoverCache> = RefCell::new(CoverCache::default());
}

#[derive(Default)]
struct CoverCache {
    map: HashMap<i64, Image>,
    order: VecDeque<i64>,
}

impl CoverCache {
    fn get(&self, comic_id: i64) -> Option<Image> {
        self.map.get(&comic_id).cloned()
    }

    fn insert(&mut self, comic_id: i64, image: Image) {
        if self.map.insert(comic_id, image).is_none() {
            self.order.push_back(comic_id);
        }
        while self.map.len() > COVER_CACHE_LIMIT {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.map.remove(&oldest);
        }
    }
}

fn cached_cover(comic_id: i64) -> Option<Image> {
    COVER_CACHE.with(|cache| cache.borrow().get(comic_id))
}

fn store_cover(comic_id: i64, image: Image) {
    COVER_CACHE.with(|cache| cache.borrow_mut().insert(comic_id, image));
}

/// 透明色（`Color` 没有公开的 TRANSPARENT 常量，这里统一转过一次）。
fn transparent_color() -> slint::Color {
    slint::Color::from_argb_u8(0, 0, 0, 0)
}

/// 当前查询条件（关键词 + 排序 + 侧栏范围）。
#[derive(Clone, Debug)]
struct QueryState {
    keyword: String,
    sort: SortKey,
    direction: SortDirection,
    filter: LibraryFilter,
    favorites_only: bool,
    label_id: Option<i64>,
    folder_id: Option<i64>,
    view_key: String,
    view_title: String,
}

impl Default for QueryState {
    fn default() -> Self {
        Self {
            keyword: String::new(),
            sort: SortKey::FileName,
            direction: SortDirection::Asc,
            filter: LibraryFilter::All,
            favorites_only: false,
            label_id: None,
            folder_id: None,
            view_key: "view:all".to_string(),
            view_title: "全部漫画".to_string(),
        }
    }
}

impl QueryState {
    fn to_search(&self) -> SearchQuery {
        SearchQuery {
            keyword: self.keyword.clone(),
            sort: self.sort,
            filter: self.filter,
            label_id: self.label_id,
            list_id: None,
            folder_id: self.folder_id,
            favorites_only: self.favorites_only,
            direction: self.direction,
            limit: 0,
        }
    }
}

/// 跨线程共享状态（全部字段 Send + Sync；图片缓存不在这里）。
struct Inner {
    registry: Mutex<LibraryRegistry>,
    store: Mutex<Option<Arc<LibraryStore>>>,
    library: Mutex<Option<LibraryInfo>>,
    query: Mutex<QueryState>,
    results: Mutex<Vec<ComicRow>>,
    counts: Mutex<Option<ViewCounts>>,
    folders: Mutex<Vec<FolderNode>>,
    labels: Mutex<Vec<Label>>,
    expanded: Mutex<HashSet<i64>>,
    card_index: Mutex<HashMap<i64, usize>>,
    pending_covers: Mutex<HashSet<i64>>,
    covers: CoverService,
    scan_cancel: Mutex<Option<Arc<AtomicBool>>>,
    search_generation: AtomicU64,
    selected: AtomicI64,
}

impl Inner {
    fn store(&self) -> Option<Arc<LibraryStore>> {
        self.store.lock().ok().and_then(|slot| slot.clone())
    }
}

/// 信息面板数据（不含图片，便于后台线程构造）。
struct DetailData {
    id: i64,
    title: String,
    subtitle: String,
    series: String,
    number: String,
    volume: String,
    writer: String,
    publisher: String,
    year: String,
    genre: String,
    summary: String,
    file_name: String,
    path: String,
    page_count: u32,
    current_page: u32,
    size_bytes: i64,
    added_at: i64,
    has_metadata: bool,
    rating: f64,
    read: bool,
    favorite: bool,
    missing: bool,
}

/// 应用句柄（UI 线程持有；后台线程只拿 `Arc<Inner>` 与 `Weak<AppWindow>`）。
pub struct App {
    ui: slint::Weak<AppWindow>,
    inner: Arc<Inner>,
}

impl App {
    pub fn new(ui: &AppWindow) -> Rc<Self> {
        let data_root = comic_core::paths::default_app_data_root()
            .unwrap_or_else(|| PathBuf::from(".comic-suite"));
        let registry_file = comic_core::paths::libraries_registry_path(&data_root);
        let registry = LibraryRegistry::load(&registry_file);

        // 封面回调需要 `Arc<Inner>`，而 Inner 又要持有 CoverService —— 用 OnceLock 打破这个环。
        let inner_slot: Arc<std::sync::OnceLock<Arc<Inner>>> = Arc::new(std::sync::OnceLock::new());
        let covers = CoverService::new(COVER_WORKERS, {
            let weak = ui.as_weak();
            let slot = Arc::clone(&inner_slot);
            Arc::new(move |ready: CoverReady| {
                if let Some(inner) = slot.get() {
                    apply_cover(Arc::clone(inner), weak.clone(), ready);
                }
            })
        });

        let inner = Arc::new(Inner {
            registry: Mutex::new(registry),
            store: Mutex::new(None),
            library: Mutex::new(None),
            query: Mutex::new(QueryState::default()),
            results: Mutex::new(Vec::new()),
            counts: Mutex::new(None),
            folders: Mutex::new(Vec::new()),
            labels: Mutex::new(Vec::new()),
            expanded: Mutex::new(HashSet::new()),
            card_index: Mutex::new(HashMap::new()),
            pending_covers: Mutex::new(HashSet::new()),
            covers,
            scan_cancel: Mutex::new(None),
            search_generation: AtomicU64::new(0),
            selected: AtomicI64::new(-1),
        });
        let _ = inner_slot.set(Arc::clone(&inner));

        let app = Rc::new(Self {
            ui: ui.as_weak(),
            inner,
        });
        app.wire(ui);
        app
    }

    /// 监听阅读器的进度通知（docs/08 M3-14）：收到就同步进库并刷新界面。
    pub fn start_progress_listener(self: &Rc<Self>) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        let data_root = util::data_root();
        std::thread::spawn(move || {
            let socket_path = comic_core::open_channel::library_progress_socket_path(&data_root);
            let listener = match comic_core::open_channel::bind_open_listener(&socket_path) {
                Ok(listener) => listener,
                Err(error) => {
                    tracing::warn!(path = %socket_path.display(), %error, "进度通知通道未启动");
                    return;
                }
            };
            tracing::info!(path = %socket_path.display(), "进度通知通道已监听");
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let Ok(hash) = comic_core::open_channel::read_progress_notice(stream) else {
                    continue;
                };
                let Some(store) = inner.store() else { continue };
                let state_db = comic_core::paths::reader_state_db_path(&data_root);
                match store.sync_from_reader_state(&state_db) {
                    Ok(count) => tracing::info!(hash, count, "已同步阅读器进度"),
                    Err(error) => tracing::warn!(%error, "同步阅读器进度失败"),
                }
                refresh_rows_async(Arc::clone(&inner), weak.clone());
            }
        });
    }

    /// 启动：命令行给了目录就打开/建库，否则恢复最近打开的库。
    pub fn start(self: &Rc<Self>) {
        let argument = std::env::args()
            .skip(1)
            .find(|argument| !argument.starts_with('-'));
        if let Some(argument) = argument {
            let path = PathBuf::from(argument);
            if path.is_dir() {
                let is_library = path.join(METADATA_DIR).join("library.db").is_file();
                tracing::info!(path = %path.display(), create = !is_library, "从命令行打开库");
                self.open_library_at(path, !is_library);
                return;
            }
        }
        let recent = self
            .inner
            .registry
            .lock()
            .ok()
            .and_then(|registry| registry.list().into_iter().next());
        match recent {
            Some(entry) => {
                let path = PathBuf::from(&entry.path);
                if path.is_dir() {
                    tracing::info!(path = %entry.path, "恢复最近打开的库");
                    self.open_library_at(path, false);
                } else {
                    set_toast(
                        &self.ui,
                        format!("上次的库已不在：{}（请重新选择）", entry.path),
                    );
                }
            }
            None => set_status(&self.ui, "还没有漫画库：点「打开库」或「新建库」"),
        }
    }

    fn wire(self: &Rc<Self>, ui: &AppWindow) {
        let this = Rc::clone(self);
        ui.on_open_library(move || this.pick_folder(false));

        let this = Rc::clone(self);
        ui.on_create_library(move || this.pick_folder(true));

        let this = Rc::clone(self);
        ui.on_scan_library(move || {
            let inner = Arc::clone(&this.inner);
            let weak = this.ui.clone();
            scan_async(inner, weak);
        });

        let this = Rc::clone(self);
        ui.on_cancel_scan(move || {
            if let Ok(slot) = this.inner.scan_cancel.lock()
                && let Some(flag) = slot.as_ref()
            {
                flag.store(true, Ordering::SeqCst);
            }
        });

        let this = Rc::clone(self);
        ui.on_search_changed(move |text| this.search_changed(text.to_string()));

        let this = Rc::clone(self);
        ui.on_sort_changed(move |index| this.sort_changed(index));

        let this = Rc::clone(self);
        ui.on_toggle_sort_direction(move || {
            let direction = {
                let Ok(mut query) = this.inner.query.lock() else {
                    return;
                };
                query.direction = match query.direction {
                    SortDirection::Asc => SortDirection::Desc,
                    SortDirection::Desc => SortDirection::Asc,
                };
                query.direction
            };
            if let Some(ui) = this.ui.upgrade() {
                ui.set_sort_ascending(matches!(direction, SortDirection::Asc));
            }
            refresh_rows_async(Arc::clone(&this.inner), this.ui.clone());
        });

        let this = Rc::clone(self);
        ui.on_select_item(move |key| this.select_item(key.to_string()));

        let this = Rc::clone(self);
        ui.on_toggle_folder(move |folder_id| {
            if let Ok(mut expanded) = this.inner.expanded.lock() {
                if !expanded.insert(folder_id as i64) {
                    expanded.remove(&(folder_id as i64));
                }
            }
            if let Some(ui) = this.ui.upgrade() {
                push_sidebar(&ui, &this.inner);
            }
        });

        let this = Rc::clone(self);
        ui.on_select_comic(move |comic_id| this.select_comic(comic_id));

        let this = Rc::clone(self);
        ui.on_request_cover(move |comic_id| this.request_cover(comic_id));

        let this = Rc::clone(self);
        ui.on_toggle_favorite(move |comic_id| this.toggle_favorite(comic_id));

        let this = Rc::clone(self);
        ui.on_set_rating(move |comic_id, rating| this.set_rating(comic_id, rating));

        let this = Rc::clone(self);
        ui.on_toggle_read(move |comic_id| this.toggle_read(comic_id));

        let this = Rc::clone(self);
        ui.on_open_comic(move |comic_id| this.open_comic(comic_id));

        let this = Rc::clone(self);
        ui.on_reveal_comic(move |comic_id| this.reveal_comic(comic_id));

        let this = Rc::clone(self);
        ui.on_layout_changed(move |width| this.layout_changed(width));

        let this = Rc::clone(self);
        ui.on_dismiss_toast(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_toast_text(SharedString::default());
            }
        });
    }

    fn pick_folder(self: &Rc<Self>, create: bool) {
        let dialog = rfd::FileDialog::new().set_title(if create {
            "选择要变成漫画库的目录"
        } else {
            "选择漫画库目录（含 .comiclibrarian）"
        });
        if let Some(directory) = dialog.pick_folder() {
            self.open_library_at(directory, create);
        }
    }

    fn open_library_at(self: &Rc<Self>, path: PathBuf, create: bool) {
        // 注册表里存绝对路径：相对路径换个工作目录启动就失效了
        let path = path.canonicalize().unwrap_or(path);
        set_status(
            &self.ui,
            if create {
                "正在建库…"
            } else {
                "正在打开库…"
            },
        );
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "漫画库".to_string());
            let opened = if create {
                LibraryStore::create(&path, &name)
            } else {
                LibraryStore::open(&path)
            };
            let store = match opened {
                Ok(store) => Arc::new(store),
                Err(error) => {
                    toast_async(
                        &weak,
                        format!(
                            "{}：{error}",
                            if create {
                                "建库失败"
                            } else {
                                "打开库失败"
                            }
                        ),
                    );
                    return;
                }
            };

            if let Ok(info) = store.info()
                && let Ok(mut registry) = inner.registry.lock()
            {
                let _ = registry.upsert(store.root(), &info.name, util::now_unix());
            }
            if let Ok(mut slot) = inner.store.lock() {
                *slot = Some(Arc::clone(&store));
            }
            if let Ok(mut slot) = inner.results.lock() {
                slot.clear();
            }
            if let Ok(mut slot) = inner.expanded.lock() {
                slot.clear();
            }
            if let Ok(mut slot) = inner.query.lock() {
                *slot = QueryState::default();
            }

            let reset_weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = reset_weak.upgrade() {
                    ui.set_search_text(SharedString::default());
                    ui.set_sort_index(0);
                    ui.set_sort_ascending(true);
                    ui.set_view_title(SharedString::from("全部漫画"));
                    ui.set_selected_id(-1);
                    ui.set_has_selection(false);
                }
            });

            tracing::info!(path = %store.root().display(), "库已打开");
            refresh_all_async(Arc::clone(&inner), weak.clone());
            if create {
                // 新建库后直接开扫（LIB-02 的首扫）
                scan_async(inner, weak);
            }
        });
    }

    fn search_changed(self: &Rc<Self>, text: String) {
        if let Ok(mut query) = self.inner.query.lock() {
            query.keyword = text.clone();
        }
        let generation = self.inner.search_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            // 输入防抖：220ms 内又敲了键就放弃这次
            if !text.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(220));
                if inner.search_generation.load(Ordering::SeqCst) != generation {
                    return;
                }
            }
            refresh_rows_async(inner, weak);
        });
    }

    fn sort_changed(self: &Rc<Self>, index: i32) {
        let key = SORT_KEYS
            .get(index.max(0) as usize)
            .copied()
            .unwrap_or(SortKey::FileName);
        if let Ok(mut query) = self.inner.query.lock() {
            query.sort = key;
        }
        refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
    }

    fn select_item(self: &Rc<Self>, key: String) {
        let folders = self
            .inner
            .folders
            .lock()
            .map(|folders| folders.clone())
            .unwrap_or_default();
        let labels = self
            .inner
            .labels
            .lock()
            .map(|labels| labels.clone())
            .unwrap_or_default();
        {
            let Ok(mut query) = self.inner.query.lock() else {
                return;
            };
            // 每次切换都先清掉范围，再按 key 设置
            query.label_id = None;
            query.favorites_only = false;
            let mut title = "全部漫画".to_string();
            match key.as_str() {
                "view:all" => {
                    query.filter = LibraryFilter::All;
                    query.folder_id = None;
                }
                "view:favorites" => {
                    query.filter = LibraryFilter::All;
                    query.favorites_only = true;
                    query.folder_id = None;
                }
                "view:unread" => {
                    query.filter = LibraryFilter::Unread;
                    query.folder_id = None;
                    title = "未读".to_string();
                }
                "view:in-progress" => {
                    query.filter = LibraryFilter::InProgress;
                    query.folder_id = None;
                    title = "在读".to_string();
                }
                "view:highly-rated" => {
                    query.filter = LibraryFilter::HighlyRated;
                    query.folder_id = None;
                    title = "高评分".to_string();
                }
                "view:recent" => {
                    query.filter = LibraryFilter::Recent;
                    query.folder_id = None;
                    title = "最近添加".to_string();
                }
                "folder:all" => {
                    query.filter = LibraryFilter::All;
                    query.folder_id = None;
                }
                other => {
                    if let Some(id) = other.strip_prefix("folder:").and_then(|id| id.parse().ok()) {
                        query.filter = LibraryFilter::All;
                        query.folder_id = Some(id);
                        title = folders
                            .iter()
                            .find(|folder| folder.id == id)
                            .map(|folder| folder.name.clone())
                            .unwrap_or_else(|| "目录".to_string());
                    } else if let Some(id) =
                        other.strip_prefix("label:").and_then(|id| id.parse().ok())
                    {
                        query.filter = LibraryFilter::All;
                        query.folder_id = None;
                        query.label_id = Some(id);
                        title = labels
                            .iter()
                            .find(|label| label.id == id)
                            .map(|label| label.name.clone())
                            .unwrap_or_else(|| "标签".to_string());
                    }
                }
            }
            query.view_key = key;
            query.view_title = title.clone();
            if let Some(ui) = self.ui.upgrade() {
                ui.set_view_title(SharedString::from(title));
            }
        }
        if let Some(ui) = self.ui.upgrade() {
            push_sidebar(&ui, &self.inner);
        }
        refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
    }

    fn select_comic(self: &Rc<Self>, comic_id: i32) {
        if comic_id <= 0 {
            return;
        }
        self.inner.selected.store(comic_id as i64, Ordering::SeqCst);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_selected_id(comic_id);
        }
        self.request_cover(comic_id);
        refresh_detail_async(Arc::clone(&self.inner), self.ui.clone(), comic_id as i64);
    }

    fn request_cover(self: &Rc<Self>, comic_id: i32) {
        if comic_id <= 0 {
            return;
        }
        let id = comic_id as i64;
        if COVER_CACHE.with(|cache| cache.borrow().get(id).is_some()) {
            return;
        }
        {
            let Ok(mut pending) = self.inner.pending_covers.lock() else {
                return;
            };
            if !pending.insert(id) {
                return;
            }
        }
        match self.inner.store() {
            Some(store) => self.inner.covers.request(store, id),
            None => {
                if let Ok(mut pending) = self.inner.pending_covers.lock() {
                    pending.remove(&id);
                }
            }
        }
    }

    fn toggle_favorite(self: &Rc<Self>, comic_id: i32) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let Some(store) = inner.store() else { return };
            let current = inner
                .results
                .lock()
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row.id == comic_id as i64)
                        .map(|row| row.favorite)
                })
                .unwrap_or(false);
            if let Err(error) = store.set_comic_favorite(comic_id as i64, !current) {
                toast_async(&weak, format!("收藏操作失败：{error}"));
                return;
            }
            after_action(inner, weak, comic_id);
        });
    }

    fn set_rating(self: &Rc<Self>, comic_id: i32, rating: f32) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let Some(store) = inner.store() else { return };
            // 点同一颗星 = 取消评分（与旧版行为一致）
            let current = inner
                .results
                .lock()
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row.id == comic_id as i64)
                        .map(|row| row.rating as f32)
                })
                .unwrap_or(0.0);
            let next = if (current - rating).abs() < 0.01 {
                0.0
            } else {
                rating
            };
            if let Err(error) = store.set_rating(comic_id as i64, f64::from(next)) {
                toast_async(&weak, format!("评分失败：{error}"));
                return;
            }
            after_action(inner, weak, comic_id);
        });
    }

    fn toggle_read(self: &Rc<Self>, comic_id: i32) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let Some(store) = inner.store() else { return };
            let current = inner
                .results
                .lock()
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row.id == comic_id as i64)
                        .map(|row| row.read)
                })
                .unwrap_or(false);
            if let Err(error) = store.set_read(comic_id as i64, !current) {
                toast_async(&weak, format!("标记失败：{error}"));
                return;
            }
            after_action(inner, weak, comic_id);
        });
    }

    fn open_comic(self: &Rc<Self>, comic_id: i32) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Ok(path) = store.comic_absolute_path(comic_id as i64) else {
            return;
        };
        let weak = self.ui.clone();
        std::thread::spawn(move || match util::open_in_reader(&path) {
            Ok(()) => set_status(&weak, format!("已用阅读器打开：{}", path.display())),
            Err(error) => {
                util::reveal_in_finder(&path);
                toast_async(&weak, format!("{error}；已在访达中显示该文件"));
            }
        });
    }

    fn reveal_comic(self: &Rc<Self>, comic_id: i32) {
        let Some(store) = self.inner.store() else {
            return;
        };
        if let Ok(path) = store.comic_absolute_path(comic_id as i64) {
            util::reveal_in_finder(&path);
        }
    }

    fn layout_changed(self: &Rc<Self>, width: f32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let sidebar = if ui.get_show_sidebar() {
            SIDEBAR_WIDTH
        } else {
            0.0
        };
        let inspector = if ui.get_show_inspector() {
            INSPECTOR_WIDTH
        } else {
            0.0
        };
        // 减去 14px：ListViews 的垂直滚动条会占掉一部分视口宽度，
        // 不预留的话行宽会超出视口 → 出现横向滚动、首列被推偏。
        let content = (width - sidebar - inspector - 14.0).max(420.0);
        let gap = 14.0f32;
        let padding = 32.0f32;
        let columns = (((content - padding + gap) / (150.0 + gap)).floor() as i32).clamp(3, 10);
        let card_width =
            ((content - padding - gap * (columns - 1) as f32) / columns as f32).max(120.0);
        ui.set_columns(columns);
        ui.set_card_width(card_width);
        rebuild_rows(&ui);
    }
}

/// 一次操作（收藏/评分/已读）之后：刷新网格与信息面板。
fn after_action(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, comic_id: i32) {
    refresh_rows_async(Arc::clone(&inner), weak.clone());
    refresh_detail_async(inner, weak, comic_id as i64);
}

/// 重新查询网格（关键词 / 排序 / 范围变化）。
fn refresh_rows_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    std::thread::spawn(move || {
        let Some(store) = inner.store() else {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    push_rows(&ui, &inner, Vec::new());
                }
            });
            return;
        };
        let query = match inner.query.lock() {
            Ok(query) => query.clone(),
            Err(_) => return,
        };
        let outcome = store.search(&query.to_search());
        let counts = store.view_counts().ok();
        if let Ok(mut slot) = inner.counts.lock() {
            *slot = counts;
        }
        match outcome {
            Ok(rows) => {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        push_rows(&ui, &inner, rows);
                        push_sidebar(&ui, &inner);
                        ui.set_status_text(SharedString::from(status_line(&inner)));
                    }
                });
            }
            Err(error) => toast_async(&weak, format!("查询失败：{error}")),
        }
    });
}

/// 重新读取库信息 / 目录树 / 标签 / 视图计数。
fn refresh_all_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    refresh_rows_async(Arc::clone(&inner), weak.clone());
    std::thread::spawn(move || {
        let Some(store) = inner.store() else { return };
        let info = store.info().ok();
        if let Ok(mut slot) = inner.library.lock() {
            *slot = info.clone();
        }
        if let Ok(mut slot) = inner.folders.lock() {
            *slot = store.list_folders().unwrap_or_default();
        }
        if let Ok(mut slot) = inner.labels.lock() {
            *slot = store.list_labels().unwrap_or_default();
        }
        // 首次加载：默认展开顶层目录
        if let Ok(mut expanded) = inner.expanded.lock()
            && expanded.is_empty()
            && let Ok(folders) = inner.folders.lock()
        {
            for folder in folders.iter().filter(|folder| folder.parent_id == 0) {
                expanded.insert(folder.id);
            }
        }
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                if let Some(info) = inner.library.lock().ok().and_then(|slot| slot.clone()) {
                    ui.set_has_library(true);
                    ui.set_library_name(SharedString::from(info.name.clone()));
                    ui.set_library_path(SharedString::from(info.root_path.clone()));
                    ui.set_library_summary(SharedString::from(format!(
                        "{} 部 · {} 个目录",
                        info.comic_count, info.folder_count
                    )));
                }
                push_sidebar(&ui, &inner);
                ui.set_status_text(SharedString::from(status_line(&inner)));
            }
        });
    });
}

/// 扫描（LIB-02/LIB-03）：后台线程 + 进度回调（节流 100ms）。
fn scan_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    let Some(store) = inner.store() else {
        toast_async(&weak, "请先打开漫画库".to_string());
        return;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Ok(mut slot) = inner.scan_cancel.lock() else {
            return;
        };
        if slot.is_some() {
            toast_async(&weak, "扫描已经在进行中".to_string());
            return;
        }
        *slot = Some(Arc::clone(&cancel));
    }
    if let Some(ui) = weak.upgrade() {
        ui.set_scanning(true);
        ui.set_scan_progress(0.0);
        ui.set_scan_text(SharedString::from("正在枚举文件…"));
    }
    std::thread::spawn(move || {
        let last = Arc::new(AtomicU64::new(0));
        let progress_weak = weak.clone();
        let options = ScanOptions {
            extract_covers: true,
            max_files: 0,
            cancel: Some(Arc::clone(&cancel)),
            on_progress: Some(Box::new(move |progress| {
                let now = now_millis();
                let previous = last.load(Ordering::Relaxed);
                let finished = progress.total > 0 && progress.scanned >= progress.total;
                if !finished && now.saturating_sub(previous) < 100 {
                    return;
                }
                last.store(now, Ordering::Relaxed);
                let fraction = if progress.total == 0 {
                    0.0
                } else {
                    progress.scanned as f32 / progress.total as f32
                };
                let text = format!(
                    "{}/{} · 新增 {} · 更新 {} · 跳过 {} · 失败 {}",
                    progress.scanned,
                    progress.total,
                    progress.added,
                    progress.updated,
                    progress.skipped,
                    progress.failed
                );
                let weak = progress_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_scan_progress(fraction);
                        ui.set_scan_text(SharedString::from(text));
                    }
                });
            })),
        };
        let summary = comic_library_core::scan_library(&store, options);
        if let Ok(mut slot) = inner.scan_cancel.lock() {
            *slot = None;
        }
        let message = match summary {
            Ok(summary) => format!(
                "扫描完成：新增 {} · 更新 {} · 跳过 {} · 失败 {} · 缺失 {}{}",
                summary.added,
                summary.updated,
                summary.skipped,
                summary.failed,
                summary.missing,
                if summary.cancelled {
                    "（已取消）"
                } else {
                    ""
                }
            ),
            Err(error) => format!("扫描失败：{error}"),
        };
        tracing::info!("{message}");
        let finish_weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = finish_weak.upgrade() {
                ui.set_scanning(false);
                ui.set_scan_progress(0.0);
                ui.set_scan_text(SharedString::default());
                ui.set_toast_text(SharedString::from(message));
            }
        });
        refresh_all_async(inner, weak);
    });
}

/// 封面像素 → slint 图片 → 写进模型（必须在 UI 线程执行）。
fn apply_cover(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, ready: CoverReady) {
    if let Ok(mut pending) = inner.pending_covers.lock() {
        pending.remove(&ready.comic_id);
    }
    let _ = slint::invoke_from_event_loop(move || {
        let image = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
            &ready.pixels,
            ready.width,
            ready.height,
        ));
        store_cover(ready.comic_id, image.clone());
        let Some(ui) = weak.upgrade() else { return };
        let index = inner
            .card_index
            .lock()
            .ok()
            .and_then(|index| index.get(&ready.comic_id).copied());
        if let Some(index) = index {
            let model = ui.get_comics();
            if let Some(mut data) = model.row_data(index)
                && data.id == ready.comic_id as i32
            {
                data.cover = image.clone();
                data.has_cover = true;
                model.set_row_data(index, data);
            }
        }
        if ui.get_has_selection() && ui.get_detail().id == ready.comic_id as i32 {
            let mut detail = ui.get_detail();
            detail.cover = image;
            detail.has_cover = true;
            ui.set_detail(detail);
        }
    });
}

/// 读取一部漫画的详细信息（含 ComicInfo.xml）。
fn refresh_detail_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, comic_id: i64) {
    std::thread::spawn(move || {
        let Some(data) = build_detail(&inner, comic_id) else {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_has_selection(false);
                }
            });
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                let cover = cached_cover(data.id);
                let has_cover = cover.is_some();
                ui.set_detail(ComicDetail {
                    id: data.id as i32,
                    title: SharedString::from(data.title),
                    subtitle: SharedString::from(data.subtitle),
                    series: SharedString::from(data.series),
                    number: SharedString::from(data.number),
                    volume: SharedString::from(data.volume),
                    writer: SharedString::from(data.writer),
                    publisher: SharedString::from(data.publisher),
                    year: SharedString::from(data.year),
                    genre: SharedString::from(data.genre),
                    summary: SharedString::from(data.summary),
                    file_name: SharedString::from(data.file_name),
                    path: SharedString::from(data.path),
                    page_count: data.page_count as i32,
                    current_page: data.current_page as i32,
                    size_text: SharedString::from(util::format_bytes(data.size_bytes)),
                    added_text: SharedString::from(util::format_added(
                        data.added_at,
                        util::now_unix(),
                    )),
                    cover: cover.unwrap_or_default(),
                    has_cover,
                    has_metadata: data.has_metadata,
                    rating: data.rating as f32,
                    read: data.read,
                    favorite: data.favorite,
                    missing: data.missing,
                });
                ui.set_has_selection(true);
                ui.set_selected_id(data.id as i32);
            }
        });
    });
}

fn build_detail(inner: &Arc<Inner>, comic_id: i64) -> Option<DetailData> {
    let row = {
        let rows = inner.results.lock().ok()?;
        rows.iter().find(|row| row.id == comic_id)?.clone()
    };
    let store = inner.store()?;
    let path = store.comic_absolute_path(comic_id).ok()?;
    let metadata = comic_library_core::read_metadata(&path);
    let title = if row.title.trim().is_empty() {
        util::strip_extension(&row.file_name)
    } else {
        row.title.clone()
    };
    let subtitle = subtitle_of(&row);
    let (series, number, volume, writer, publisher, year, genre, summary) = match &metadata {
        Some(meta) => (
            meta.series.clone(),
            meta.number.clone(),
            meta.volume.clone(),
            meta.writer.clone(),
            meta.publisher.clone(),
            meta.year
                .map(|year| year.to_string())
                .unwrap_or_else(|| row.year.map(|year| year.to_string()).unwrap_or_default()),
            meta.genre.clone(),
            meta.summary.clone(),
        ),
        None => (
            row.series.clone(),
            row.number.clone(),
            String::new(),
            row.writer.clone(),
            row.publisher.clone(),
            row.year.map(|year| year.to_string()).unwrap_or_default(),
            String::new(),
            String::new(),
        ),
    };
    Some(DetailData {
        id: comic_id,
        title,
        subtitle,
        series,
        number,
        volume,
        writer,
        publisher,
        year,
        genre,
        summary,
        file_name: row.file_name.clone(),
        path: path.display().to_string(),
        page_count: row.page_count,
        current_page: row.current_page,
        size_bytes: row.size_bytes,
        added_at: row.added_at,
        has_metadata: metadata.is_some(),
        rating: row.rating,
        read: row.read,
        favorite: row.favorite,
        missing: row.missing,
    })
}

/// 把查询结果写进 Slint 模型（必须在 UI 线程调用）。
fn push_rows(ui: &AppWindow, inner: &Arc<Inner>, rows: Vec<ComicRow>) {
    let mut index = HashMap::with_capacity(rows.len());
    let cards: Vec<ComicCardData> = rows
        .iter()
        .enumerate()
        .map(|(position, row)| {
            index.insert(row.id, position);
            card_from_row(row, cached_cover(row.id))
        })
        .collect();
    let total = cards.len() as i32;
    if let Ok(mut slot) = inner.card_index.lock() {
        *slot = index;
    }
    if let Ok(mut slot) = inner.results.lock() {
        *slot = rows;
    }
    ui.set_total_count(total);
    ui.set_comics(ModelRc::new(VecModel::from(cards)));
    rebuild_rows(ui);
}

fn card_from_row(row: &ComicRow, cover: Option<Image>) -> ComicCardData {
    let progress = if row.page_count > 0 {
        (row.current_page as f32 / row.page_count as f32).clamp(0.0, 1.0)
    } else if row.read {
        1.0
    } else {
        0.0
    };
    let has_cover = cover.is_some();
    ComicCardData {
        id: row.id as i32,
        title: SharedString::from(if row.title.trim().is_empty() {
            util::strip_extension(&row.file_name)
        } else {
            row.title.clone()
        }),
        subtitle: SharedString::from(subtitle_of(row)),
        cover: cover.unwrap_or_default(),
        has_cover,
        page_count: row.page_count as i32,
        current_page: row.current_page as i32,
        progress,
        read: row.read,
        favorite: row.favorite,
        rating: row.rating as f32,
        size_text: SharedString::from(util::format_bytes(row.size_bytes)),
        missing: row.missing,
    }
}

fn subtitle_of(row: &ComicRow) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !row.series.trim().is_empty() {
        if row.number.trim().is_empty() {
            parts.push(row.series.clone());
        } else {
            parts.push(format!("{} #{}", row.series, row.number));
        }
    }
    if row.page_count > 0 {
        parts.push(format!("{} 页", row.page_count));
    }
    if parts.is_empty() {
        util::format_bytes(row.size_bytes)
    } else {
        parts.join(" · ")
    }
}

/// ListView 的行模型：`[0, 1, …, 行数-1]`。
fn rebuild_rows(ui: &AppWindow) {
    let comics = ui.get_comics().row_count();
    let columns = ui.get_columns().max(1) as usize;
    let rows = comics.div_ceil(columns);
    let model: Vec<i32> = (0..rows as i32).collect();
    ui.set_rows(ModelRc::new(VecModel::from(model)));
}

/// 侧栏模型（默认列表 / 标签 / 目录树）——只读内存缓存，可在 UI 线程直接重建。
fn push_sidebar(ui: &AppWindow, inner: &Arc<Inner>) {
    let counts = inner
        .counts
        .lock()
        .ok()
        .and_then(|counts| *counts)
        .unwrap_or_default();
    let query = inner
        .query
        .lock()
        .map(|query| query.clone())
        .unwrap_or_default();
    let active_key = query.view_key.clone();

    let view_items = vec![
        sidebar_item(
            "view:all",
            "全部漫画",
            counts.all,
            active_key == "view:all",
            0.0,
        ),
        sidebar_item(
            "view:favorites",
            "收藏",
            counts.favorites,
            active_key == "view:favorites",
            0.0,
        ),
        sidebar_item(
            "view:unread",
            "未读",
            counts.unread,
            active_key == "view:unread",
            0.0,
        ),
        sidebar_item(
            "view:in-progress",
            "在读",
            counts.in_progress,
            active_key == "view:in-progress",
            0.0,
        ),
        sidebar_item(
            "view:highly-rated",
            "高评分",
            counts.highly_rated,
            active_key == "view:highly-rated",
            0.0,
        ),
        sidebar_item(
            "view:recent",
            "最近添加",
            counts.recent,
            active_key == "view:recent",
            0.0,
        ),
    ];
    ui.set_view_items(ModelRc::new(VecModel::from(view_items)));

    let labels = inner
        .labels
        .lock()
        .map(|labels| labels.clone())
        .unwrap_or_default();
    let label_items: Vec<SidebarItem> = labels
        .iter()
        .map(|label| {
            let mut item = sidebar_item(
                &format!("label:{}", label.id),
                &label.name,
                label.comic_count,
                active_key == format!("label:{}", label.id),
                0.0,
            );
            item.dot_color = parse_color(&label.color);
            item.kind = 1;
            item
        })
        .collect();
    ui.set_label_items(ModelRc::new(VecModel::from(label_items)));

    let folders = inner
        .folders
        .lock()
        .map(|folders| folders.clone())
        .unwrap_or_default();
    let expanded = inner
        .expanded
        .lock()
        .map(|expanded| expanded.clone())
        .unwrap_or_default();
    ui.set_folder_items(ModelRc::new(VecModel::from(flatten_folders(
        &folders,
        &expanded,
        query.folder_id,
        &active_key,
    ))));
}

fn sidebar_item(key: &str, label: &str, count: u32, active: bool, indent: f32) -> SidebarItem {
    SidebarItem {
        id: 0,
        key: SharedString::from(key),
        label: SharedString::from(label),
        count_text: SharedString::from(if count == 0 {
            String::new()
        } else {
            count.to_string()
        }),
        active,
        indent,
        kind: 0,
        has_children: false,
        expanded: false,
        dot_color: transparent_color(),
    }
}

/// 扁平化目录树（按父节点分组 + 展开状态过滤），返回带缩进的行。
fn flatten_folders(
    nodes: &[FolderNode],
    expanded: &HashSet<i64>,
    active_folder: Option<i64>,
    active_key: &str,
) -> Vec<SidebarItem> {
    let mut children: HashMap<i64, Vec<&FolderNode>> = HashMap::new();
    for node in nodes {
        children.entry(node.parent_id).or_default().push(node);
    }
    let mut items = vec![SidebarItem {
        id: 0,
        key: SharedString::from("folder:all"),
        label: SharedString::from("全部目录"),
        count_text: SharedString::default(),
        active: active_key == "folder:all",
        indent: 0.0,
        kind: 2,
        has_children: false,
        expanded: false,
        dot_color: transparent_color(),
    }];

    struct Walker<'a> {
        children: HashMap<i64, Vec<&'a FolderNode>>,
    }
    impl Walker<'_> {
        fn walk(
            &self,
            parent: i64,
            depth: usize,
            expanded: &HashSet<i64>,
            active_folder: Option<i64>,
            items: &mut Vec<SidebarItem>,
        ) {
            let Some(list) = self.children.get(&parent) else {
                return;
            };
            for node in list {
                let has_children = self.children.contains_key(&node.id);
                let is_expanded = expanded.contains(&node.id);
                items.push(SidebarItem {
                    id: node.id as i32,
                    key: SharedString::from(format!("folder:{}", node.id)),
                    label: SharedString::from(node.name.clone()),
                    count_text: SharedString::from(if node.total_comic_count == 0 {
                        String::new()
                    } else {
                        node.total_comic_count.to_string()
                    }),
                    active: active_folder == Some(node.id),
                    indent: (depth as f32) * 12.0,
                    kind: 2,
                    has_children,
                    expanded: is_expanded,
                    dot_color: transparent_color(),
                });
                if has_children && is_expanded {
                    self.walk(node.id, depth + 1, expanded, active_folder, items);
                }
            }
        }
    }
    Walker { children }.walk(0, 0, expanded, active_folder, &mut items);
    items
}

/// "#RRGGBB" → slint 颜色（标签色板只有这一种格式，解析失败退回灰色）。
fn parse_color(value: &str) -> slint::Color {
    let hex = value.trim_start_matches('#');
    if hex.len() >= 6
        && let (Ok(red), Ok(green), Ok(blue)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        )
    {
        return slint::Color::from_rgb_u8(red, green, blue);
    }
    slint::Color::from_rgb_u8(0x6b, 0x6b, 0x70)
}

fn status_line(inner: &Arc<Inner>) -> String {
    let counts = inner
        .counts
        .lock()
        .ok()
        .and_then(|counts| *counts)
        .unwrap_or_default();
    match inner.library.lock().ok().and_then(|slot| slot.clone()) {
        Some(info) => format!(
            "{} · 共 {} 部 · 未读 {} · 在读 {} · 收藏 {} · 缺失 {} · 目录 {}",
            info.name,
            info.comic_count,
            counts.unread,
            counts.in_progress,
            counts.favorites,
            counts.missing,
            info.folder_count
        ),
        None => "未打开漫画库".to_string(),
    }
}

fn set_status(weak: &slint::Weak<AppWindow>, text: impl Into<String>) {
    let text: String = text.into();
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status_text(SharedString::from(text));
        }
    });
}

fn set_toast(weak: &slint::Weak<AppWindow>, message: String) {
    tracing::info!("{message}");
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_toast_text(SharedString::from(message));
        }
    });
}

/// 后台线程里的错误提示（顺带写日志）。
fn toast_async(weak: &slint::Weak<AppWindow>, message: String) {
    tracing::warn!("{message}");
    set_toast(weak, message);
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
