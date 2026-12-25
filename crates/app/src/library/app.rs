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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use comic_library_core::{
    AssignNumbersOptions, ComicRow, CoverExportFormat, DuplicatesReport, FolderNode, Label,
    LibraryFilter, LibraryInfo, LibraryRegistry, LibraryStore, METADATA_DIR, MetadataDetail,
    ReadingList, ScanOptions, SearchQuery, SortDirection, SortKey, ViewCounts, WritebackMode,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, SharedString, VecModel};

use crate::common as util;
use crate::library::covers::{
    CoverKey, CoverKind, CoverReady, CoverService, background_cover_width, card_cover_width,
};
use crate::library::meta_form::{form_from_detail, patch_from_form};
use crate::library::preference;
use crate::library::selection::{apply_click, select_all};
use crate::library::stats_view;
use crate::settings::{SettingKey, SettingValue, Settings};
use crate::{
    AppWindow, BackupRow, ComicCardData, ComicDetail, CrumbItem, LibraryEntryItem, NumberRow,
    OnDeckRow, OrganizeRow, SidebarItem, TaxoItem,
};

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
/// 封面内存缓存预算（LRU，按字节淘汰）：卡片 256×384 ≈ 384 KB、详情 512×768 ≈ 1.5 MB，
/// 两种尺寸并存时按条数淘汰会不均匀，所以统一按字节算（≈ 150 张卡片，或 26 张详情）。
const COVER_CACHE_BUDGET: usize = 64 * 1024 * 1024;
/// 网格缩略图的默认 / 最小 / 最大目标宽度（逻辑像素；用户 2026-10-04 的缩略图滑块）。
/// 最小 110 保证窄窗口下仍能排 3 列，最大 260 与磁盘封面源图（512×768）匹配：
/// 260 × 2x = 520 略超 512，交付端封顶在 512（见 `covers::card_cover_width`）。
pub(super) const CARD_TARGET_DEFAULT: f32 = 150.0;
pub(super) const CARD_TARGET_MIN: f32 = 110.0;
pub(super) const CARD_TARGET_MAX: f32 = 260.0;
/// 导航历史上限（LIB-38：最多 50 层）
const NAV_STACK_LIMIT: usize = 50;
/// 侧栏可拖范围（与 `app.slint` 的 `resize-sidebar` 夹取一致）。网格按**实际**的
/// `sidebar-width` 重排：拖动侧栏要实时换列，不能把右边一列挤出视口（用户 2026-10-16）。
const SIDEBAR_MIN_WIDTH: f32 = 180.0;
const SIDEBAR_MAX_WIDTH: f32 = 420.0;
const INSPECTOR_WIDTH: f32 = 320.0;
/// 网格卡片的最小实际宽度：放不下 3 列时列数降到 2 / 1，而不是让行宽溢出视口。
const CARD_WIDTH_MIN: f32 = 120.0;

thread_local! {
    /// 已解码的封面（`slint::Image` 只能在 UI 线程持有）。
    static COVER_CACHE: RefCell<CoverCache> = RefCell::new(CoverCache::default());
}

#[derive(Default)]
struct CoverCache {
    map: HashMap<CoverKey, Image>,
    order: VecDeque<CoverKey>,
    /// 当前缓存占用的 RGBA 字节数（淘汰用）。
    bytes: usize,
}

impl CoverCache {
    fn get(&self, key: &CoverKey) -> Option<Image> {
        self.map.get(key).cloned()
    }

    /// 封面文件变了（换封面页/自定义/重置/清缓存）后要丢掉旧图，让卡片重新请求。
    fn remove(&mut self, key: &CoverKey) {
        if let Some(image) = self.map.remove(key) {
            self.bytes = self.bytes.saturating_sub(image_bytes(&image));
        }
        self.order.retain(|entry| entry != key);
    }

    /// 丢掉某部漫画所有尺寸的旧封面（换封面页 / 自定义封面 / 重置后）。
    fn remove_comic(&mut self, comic_id: i64) {
        let keys: Vec<CoverKey> = self
            .map
            .keys()
            .filter(|key| key.comic_id == comic_id)
            .cloned()
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.bytes = 0;
    }

    fn insert(&mut self, key: CoverKey, image: Image) {
        // 同一键重复写入（例如换封面后重新解码）：先扣掉旧图的占用，避免预算虚高
        if let Some(previous) = self.map.remove(&key) {
            self.bytes = self.bytes.saturating_sub(image_bytes(&previous));
            self.order.retain(|entry| entry != &key);
        }
        self.bytes = self.bytes.saturating_add(image_bytes(&image));
        self.map.insert(key.clone(), image);
        self.order.push_back(key);
        while self.bytes > COVER_CACHE_BUDGET {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.remove(&oldest);
        }
    }
}

/// 一张 `slint::Image` 的 RGBA 字节数（淘汰预算用）。
fn image_bytes(image: &Image) -> usize {
    let size = image.size();
    (size.width as usize)
        .saturating_mul(size.height as usize)
        .saturating_mul(4)
}

#[cfg(test)]
mod cover_cache_tests {
    use std::path::PathBuf;

    use slint::Image;

    use crate::library::covers::CoverKind;

    use super::{CoverCache, CoverKey};

    fn key(root: &str, comic_id: i64, kind: CoverKind) -> CoverKey {
        CoverKey {
            library_root: PathBuf::from(root),
            comic_id,
            kind,
            epoch: 0,
        }
    }

    /// 回归：两个库的漫画 id 都从 1 开始（各自独立的 library.db），缓存必须按库隔离。
    #[test]
    fn cover_cache_does_not_share_between_libraries() {
        let mut cache = CoverCache::default();
        let library_a = key("/comics/a", 1, CoverKind::Card(320));
        let library_b = key("/comics/b", 1, CoverKind::Card(320));
        cache.insert(library_a.clone(), Image::default());
        assert!(cache.get(&library_a).is_some());
        assert!(
            cache.get(&library_b).is_none(),
            "切库后同 id 不允许命中上一个库的封面"
        );
    }

    #[test]
    fn cover_epoch_rejects_stale_request_results() {
        let mut cache = CoverCache::default();
        let old = key("/comics/a", 1, CoverKind::Card(320));
        let mut new = old.clone();
        new.epoch = 1;
        cache.insert(old, Image::default());
        assert!(
            cache.get(&new).is_none(),
            "换封面后的新代际不能命中旧异步结果"
        );
    }

    /// 同一部漫画的「卡片图」与「详情大图」是两份缓存：互不覆盖（用户 2026-10-03 反馈：
    /// 详情栏直接放大卡片图会糊）。
    #[test]
    fn cover_cache_keeps_card_and_detail_apart() {
        let mut cache = CoverCache::default();
        let card = key("/comics/a", 7, CoverKind::Card(320));
        let detail = key("/comics/a", 7, CoverKind::Detail);
        cache.insert(card.clone(), Image::default());
        assert!(cache.get(&card).is_some());
        assert!(cache.get(&detail).is_none(), "详情图不能命中卡片图");
        cache.insert(detail.clone(), Image::default());
        assert!(cache.get(&card).is_some() && cache.get(&detail).is_some());
        cache.remove(&detail);
        assert!(cache.get(&detail).is_none(), "换封面后详情图要能单独失效");
        assert!(cache.get(&card).is_some(), "失效详情图不应误删卡片图");
    }
}

/// 当前库下某部漫画的封面键；没有打开的库时返回 `None`。
fn cover_key(inner: &Arc<Inner>, comic_id: i64, kind: CoverKind) -> Option<CoverKey> {
    let store = inner.store()?;
    let epoch = inner
        .cover_epochs
        .lock()
        .ok()
        .and_then(|epochs| epochs.get(&comic_id).copied())
        .unwrap_or(0);
    Some(CoverKey {
        library_root: store.root().to_path_buf(),
        comic_id,
        kind,
        epoch,
    })
}

fn cached_cover(inner: &Arc<Inner>, comic_id: i64, kind: CoverKind) -> Option<Image> {
    let key = cover_key(inner, comic_id, kind)?;
    COVER_CACHE.with(|cache| cache.borrow().get(&key))
}

fn store_cover(key: CoverKey, image: Image) {
    COVER_CACHE.with(|cache| cache.borrow_mut().insert(key, image));
}

/// 透明色（`Color` 没有公开的 TRANSPARENT 常量，这里统一转过一次）。
fn transparent_color() -> slint::Color {
    slint::Color::from_argb_u8(0, 0, 0, 0)
}

/// 当前查询条件（关键词 + 排序 + 侧栏范围）。
#[derive(Clone, Debug)]
struct QueryState {
    keyword: String,
    /// 搜索时用户是否显式选过范围（目录 / 标签 / 阅读列表 / 默认列表）。
    /// `false` = 关键词生效期间按「全库」查询（输入关键词后忽略当前目录）；`true` = 按当前范围查。
    search_scope_set: bool,
    sort: SortKey,
    direction: SortDirection,
    filter: LibraryFilter,
    favorites_only: bool,
    label_id: Option<i64>,
    /// 只看该阅读列表（LIB-16）；选中时 core 会按列表顺序排列
    list_id: Option<i64>,
    folder_id: Option<i64>,
    view_key: String,
    view_title: String,
}

impl Default for QueryState {
    fn default() -> Self {
        Self {
            keyword: String::new(),
            search_scope_set: false,
            sort: SortKey::FileName,
            direction: SortDirection::Asc,
            filter: LibraryFilter::All,
            favorites_only: false,
            label_id: None,
            list_id: None,
            folder_id: None,
            view_key: "view:all".to_string(),
            view_title: crate::tr!("全部漫画").to_string(),
        }
    }
}

impl QueryState {
    fn to_search(&self) -> SearchQuery {
        // 搜索默认全库：关键词非空且用户还没在搜索里选过范围时，忽略当前目录 / 列表过滤，
        // 否则「在某个目录里敲关键词」会退化成只搜当前目录（用户 2026-10-03 反馈）。
        let library_wide = !self.keyword.is_empty() && !self.search_scope_set;
        SearchQuery {
            keyword: self.keyword.clone(),
            sort: self.sort,
            filter: if library_wide {
                LibraryFilter::All
            } else {
                self.filter
            },
            label_id: if library_wide { None } else { self.label_id },
            list_id: if library_wide { None } else { self.list_id },
            folder_id: if library_wide { None } else { self.folder_id },
            favorites_only: !library_wide && self.favorites_only,
            direction: self.direction,
            limit: 0,
        }
    }
}

/// 跨线程共享状态（全部字段 Send + Sync；图片缓存不在这里）。
struct Inner {
    /// 应用数据根目录（由 `App::new` 注入）：拉起阅读器 / 拉本机通道都按它算
    data_root: PathBuf,
    registry: Mutex<LibraryRegistry>,
    store: Mutex<Option<Arc<LibraryStore>>>,
    library: Mutex<Option<LibraryInfo>>,
    query: Mutex<QueryState>,
    results: Mutex<Vec<ComicRow>>,
    counts: Mutex<Option<ViewCounts>>,
    folders: Mutex<Vec<FolderNode>>,
    labels: Mutex<Vec<Label>>,
    /// 阅读列表缓存（侧栏「阅读列表」分区，LIB-16）
    lists: Mutex<Vec<ReadingList>>,
    expanded: Mutex<HashSet<i64>>,
    /// 目录树键盘游标（LIB-09 的 ↑↓←→；存行的 key，如 `folder:12`）。唯一写入方是侧栏模块。
    tree_cursor: Mutex<Option<String>>,
    card_index: Mutex<HashMap<i64, usize>>,
    pending_covers: Mutex<HashSet<CoverKey>>,
    /// 当前卡片封面的交付档（`CoverKind::Card(宽度)`）：唯一写入方是 `layout_changed`
    /// （按「实际卡片宽度 × 屏幕像素比」量化）；`rows` 建模型、`actions::request_cover`、
    /// `refresh` 换封面后失效缓存都读它。
    card_cover_kind: Mutex<CoverKind>,
    /// 每部漫画的封面代际：封面变更时递增，旧请求回投时按 key 丢弃。
    cover_epochs: Mutex<HashMap<i64, u64>>,
    covers: CoverService,
    scan_cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// 库目录文件监听的停止标记（GAP-P2-5；换库时停掉上一个）
    watch_cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// 搜索输入防抖 worker 的投递端（懒启动，见 `view::ensure_search_debounce`）。
    search_debounce: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    /// 元数据编辑器打开时的基准（id + 详情）：用于「只写改过的字段」与乐观锁；
    /// 放这里是因为后台线程读完详情后要把它带回 UI 线程保存（`App` 是 `Rc`，不能跨线程）。
    meta_base: Mutex<Option<(i64, MetadataDetail)>>,
    /// 批量编辑的 id 列表（空 = 单条编辑）；GAP-P1-1 的批量 / GAP-P1-2
    meta_batch: Mutex<Vec<i64>>,
    /// 多选集合与 ⇧ 范围锚点（GAP-P1-2）
    selected_ids: Mutex<HashSet<i64>>,
    selection_anchor: Mutex<Option<usize>>,
    /// 整理对话框的目标集合（右键那部 + 当前多选，GAP-P1-3）
    organize_targets: Mutex<Vec<i64>>,
    /// 「移动到目录」对话框的会话状态（`app/move_to_folder.rs` 是唯一写入方）
    move_to_folder: Mutex<move_to_folder::MoveToFolderState>,
    /// 「按当前顺序分配期号」的目标集合（网格顺序，GAP-P1-3）
    numbers_targets: Mutex<Vec<i64>>,
    /// 目录编辑对话框的意图（新建 / 重命名，LIB-33）
    folder_edit: Mutex<Option<folders::FolderEdit>>,
    /// 待删除的目录 id（确认对话框用，LIB-33）
    folder_delete_target: Mutex<Option<i64>>,
    /// 「库受损」向导状态（LIB-30；唯一写入方是 `app::corrupt` 模块）：
    /// 放 Inner 是因为异步修复 / 恢复回调只能拿到 `Arc<Inner>`（`App` 是 `Rc`，不能跨线程）。
    corrupt: Mutex<Option<corrupt::CorruptLibrary>>,
    /// 重复项检测报告与每组勾选（GAP-P1-4）
    duplicates: Mutex<Option<DuplicatesReport>>,
    duplicate_selection: Mutex<HashMap<String, crate::library::duplicates_view::GroupSelection>>,
    /// 待删除的漫画（确认对话框用，GAP-P1-4）
    delete_targets: Mutex<Vec<i64>>,
    /// 「自动更新」暂停标记（GAP-P2-1）：暂停后文件监听不触发自动扫描
    auto_scan_paused: AtomicBool,
    /// 导航历史（LIB-38）：范围切换时压栈，前进/后退恢复视图 + 选中 + 滚动位置
    nav: Mutex<crate::library::nav_stack::NavStack>,
    /// 待恢复的网格滚动位置（行模型是异步重建的，刷新完再落这个值）
    pending_scroll: Mutex<Option<f32>>,
    /// 上次写回库设置的导航记录（`docs/05` LIB-38 跨重启恢复：看门狗比对基准）
    last_nav_entry: Mutex<Option<crate::library::nav_stack::NavEntry>>,
    /// 自定义主题编辑器的草稿（`docs/07` §6.2；唯一写入方是 `app/theme_editor.rs`）
    theme_editor: Mutex<Option<theme_editor::ThemeEditorState>>,
    /// Comic Vine 向导的会话状态（LIB-24；打开对话框时重建）
    comicvine: Mutex<comicvine::ComicVineState>,
    /// 「继续阅读」横幅当前展示的漫画 id（顺序与 `ui.on-deck` 模型一致；封面回投按它定位）
    on_deck: Mutex<Vec<i64>>,
    /// 智能列表缓存（保存的搜索，`docs/17` #4）：库内设置是唯一来源，这里只是 UI 线程的快照
    smart_lists: Mutex<Vec<comic_library_core::SmartList>>,
    /// Comic Vine API Key 的内存副本（启动时从 Keychain 异步读入；`load_comicvine_key` 是唯一写入方）
    comicvine_api_key: Mutex<String>,
    /// 侧栏「显示根」（docs/12 R12「设为根」）：`Some(相对路径)` 时目录树只显示这个子树。
    /// **视图状态，不写库**；换库时清空（见 lifecycle）。
    tree_root: Mutex<Option<String>>,
    /// 上一次自动扫描（启动时 / 定时）的时间戳；定时调度用它做间隔与「今天扫过没有」判断
    last_scan_at: Mutex<Option<i64>>,
}

impl Inner {
    fn store(&self) -> Option<Arc<LibraryStore>> {
        self.store.lock().ok().and_then(|slot| slot.clone())
    }

    /// 当前卡片封面交付档（见字段注释；读不到锁时退回默认档，不 panic）。
    pub(super) fn card_cover_kind(&self) -> CoverKind {
        self.card_cover_kind
            .lock()
            .map(|kind| *kind)
            .unwrap_or(CoverKind::Card(card_cover_width(CARD_TARGET_DEFAULT, 2.0)))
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
    path: String,
    page_count: u32,
    current_page: u32,
    size_bytes: i64,
    added_at: i64,
    has_metadata: bool,
    rating: f64,
    read: bool,
    favorite: bool,
}

/// 应用句柄（UI 线程持有；后台线程只拿 `Arc<Inner>` 与 `Weak<AppWindow>`）。
pub struct App {
    ui: slint::Weak<AppWindow>,
    inner: Arc<Inner>,
    /// 设置只在 UI 线程读写（`App` 是 `Rc`）。
    settings: RefCell<Settings>,
    /// Comic Vine 传输（LIB-24）：生产 = 系统 `curl`，集成测试注入 mock（依赖注入，不做全局查找）。
    comicvine_transport: Arc<dyn comic_library_core::comicvine::ComicVineTransport>,
    /// Comic Vine API Key 的凭据存储（生产 = macOS Keychain；集成测试注入内存替身）。
    comicvine_key_store: Arc<dyn crate::common::keychain::ComicVineKeyStore>,
    /// Comic Vine 客户端缓存：同一 API Key 复用同一个实例——
    /// 节流（1200 ms）与限流状态是客户端内的字段，每次现建会让 `docs/05` LIB-24 的节流失效。
    comicvine_client:
        RefCell<Option<(String, Arc<comic_library_core::comicvine::ComicVineClient>)>>,
    /// 定时扫描的分钟级看门狗（只在 `start()` 里启动；`App` 是 Rc，Timer 不能放 Inner）
    scan_timer: RefCell<Option<slint::Timer>>,
    /// 导航状态的秒级看门狗（同上：`Timer` 不是 `Send`，只能挂在 UI 线程的 `App` 上）
    nav_state_watch: RefCell<Option<slint::Timer>>,
}

impl App {
    /// 建应用状态机。
    ///
    /// `data_root` 由上层注入（`docs/12` 的 P3-1：集成测试用临时目录，不碰真实 HOME 下的数据）。
    pub fn new(ui: &AppWindow, settings: Settings, data_root: PathBuf) -> Rc<Self> {
        // 主题（`docs/12` R2：启动时确定）：`theme.mode = custom` 时先用 `theme.custom`
        // 的 `basedOn` 定深浅，再覆盖 token（`docs/07` §6.2）。放这里而不是 `run()`：
        // 集成测试直接构造 `App`，走的是同一条路径。
        ui.set_dark_mode(crate::common::resolve_dark_mode_for(
            &settings.value().theme_mode,
            &settings.value().theme_custom,
        ));
        crate::common::theme::apply_to_library(ui, settings.value());
        Self::with_comicvine(
            ui,
            settings,
            data_root,
            Arc::new(comic_library_core::comicvine::CurlTransport),
            Arc::new(crate::common::keychain::KeychainKeyStore),
        )
    }

    /// 依赖注入版本：集成测试用 mock 传输 + 内存凭据存储驱动 Comic Vine 向导（LIB-24），
    /// 生产入口走 [`App::new`]。
    pub fn with_comicvine(
        ui: &AppWindow,
        settings: Settings,
        data_root: PathBuf,
        comicvine_transport: Arc<dyn comic_library_core::comicvine::ComicVineTransport>,
        comicvine_key_store: Arc<dyn crate::common::keychain::ComicVineKeyStore>,
    ) -> Rc<Self> {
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
            data_root: data_root.clone(),
            registry: Mutex::new(registry),
            store: Mutex::new(None),
            library: Mutex::new(None),
            query: Mutex::new(QueryState::default()),
            results: Mutex::new(Vec::new()),
            counts: Mutex::new(None),
            folders: Mutex::new(Vec::new()),
            labels: Mutex::new(Vec::new()),
            lists: Mutex::new(Vec::new()),
            expanded: Mutex::new(HashSet::new()),
            tree_cursor: Mutex::new(None),
            card_index: Mutex::new(HashMap::new()),
            pending_covers: Mutex::new(HashSet::new()),
            card_cover_kind: Mutex::new(CoverKind::Card(card_cover_width(
                settings.value().library_card_target_width,
                ui.window().scale_factor(),
            ))),
            cover_epochs: Mutex::new(HashMap::new()),
            covers,
            scan_cancel: Mutex::new(None),
            watch_cancel: Mutex::new(None),
            search_debounce: Mutex::new(None),
            meta_base: Mutex::new(None),
            meta_batch: Mutex::new(Vec::new()),
            selected_ids: Mutex::new(HashSet::new()),
            selection_anchor: Mutex::new(None),
            organize_targets: Mutex::new(Vec::new()),
            move_to_folder: Mutex::new(move_to_folder::MoveToFolderState::default()),
            numbers_targets: Mutex::new(Vec::new()),
            folder_edit: Mutex::new(None),
            folder_delete_target: Mutex::new(None),
            corrupt: Mutex::new(None),
            duplicates: Mutex::new(None),
            duplicate_selection: Mutex::new(HashMap::new()),
            delete_targets: Mutex::new(Vec::new()),
            auto_scan_paused: AtomicBool::new(false),
            nav: Mutex::new(crate::library::nav_stack::NavStack::new(NAV_STACK_LIMIT)),
            pending_scroll: Mutex::new(None),
            last_nav_entry: Mutex::new(None),
            theme_editor: Mutex::new(None),
            comicvine: Mutex::new(comicvine::ComicVineState::default()),
            on_deck: Mutex::new(Vec::new()),
            smart_lists: Mutex::new(Vec::new()),
            comicvine_api_key: Mutex::new(String::new()),
            tree_root: Mutex::new(None),
            last_scan_at: Mutex::new(None),
        });
        let _ = inner_slot.set(Arc::clone(&inner));

        let app = Rc::new(Self {
            ui: ui.as_weak(),
            inner,
            settings: RefCell::new(settings),
            comicvine_transport,
            comicvine_key_store,
            comicvine_client: RefCell::new(None),
            scan_timer: RefCell::new(None),
            nav_state_watch: RefCell::new(None),
        });
        app.wire(ui);
        app.apply_settings(ui);
        app.load_comicvine_key();
        app
    }

    /// 启动时装载 Comic Vine API Key（LIB-24）：
    /// - 设置文件里还有明文（旧数据）→ 迁移进 Keychain 后清掉明文字段（失败则继续用明文兜底）；
    /// - 否则后台线程读 Keychain，UI 线程一次都不碰 Keychain。
    fn load_comicvine_key(self: &Rc<Self>) {
        let legacy = self.settings.borrow().value().comic_vine_api_key.clone();
        if !legacy.trim().is_empty() {
            let trimmed = legacy.trim().to_string();
            match self.comicvine_key_store.save(&trimmed) {
                Ok(()) => {
                    if let Err(error) = self.settings.borrow_mut().set(
                        SettingKey::ComicVineApiKey,
                        SettingValue::Text(String::new()),
                    ) {
                        tracing::warn!(%error, "清除设置文件里的明文 API Key 失败");
                    }
                    if let Ok(mut slot) = self.inner.comicvine_api_key.lock() {
                        *slot = trimmed;
                    }
                    tracing::info!("Comic Vine API Key 已迁移到 Keychain");
                }
                Err(error) => {
                    tracing::warn!(%error, "迁移 API Key 到 Keychain 失败，继续用设置文件兜底");
                    if let Ok(mut slot) = self.inner.comicvine_api_key.lock() {
                        *slot = trimmed;
                    }
                }
            }
            return;
        }
        let store = Arc::clone(&self.comicvine_key_store);
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            let key = store.load().unwrap_or_default();
            if let Ok(mut slot) = inner.comicvine_api_key.lock() {
                *slot = key;
            }
            tracing::debug!("已从 Keychain 读取 Comic Vine API Key");
        });
    }

    /// 当前可用的 API Key：内存缓存（Keychain）优先，其次设置文件（Keychain 不可用时的兜底）。
    pub(super) fn comic_vine_api_key(&self) -> String {
        let cached = self
            .inner
            .comicvine_api_key
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        if !cached.trim().is_empty() {
            return cached;
        }
        self.settings.borrow().value().comic_vine_api_key.clone()
    }

    /// 把设置同步到界面（书库目前只消费 `themeMode`；主题重启后生效，见 docs/12 R2）。
    fn apply_settings(&self, ui: &AppWindow) {
        let theme_index = match self.settings.borrow().value().theme_mode.as_str() {
            "light" => 1,
            "dark" => 2,
            "custom" => 3,
            _ => 0,
        };
        tracing::debug!(
            theme_mode = %self.settings.borrow().value().theme_mode,
            path = %self.settings.borrow().path().display(),
            "设置已应用"
        );
        ui.set_theme_index(theme_index);
        // 自定义主题编辑器（docs/07 §6.2）：草稿从设置里的 theme.custom 重建
        self.push_theme_editor(ui);
        ui.set_settings_path(SharedString::from(
            self.settings.borrow().path().to_string_lossy().to_string(),
        ));
        let value = self.settings.borrow().value().clone();
        // 缩略图大小（用户 2026-10-04）：滑块初值来自设置，列数与卡片宽度由 `layout_changed` 算
        ui.set_card_target_width(value.library_card_target_width);
        // 第三方阅读器（LIB-34）：模板 + 校验结果 + 右键项是否出现
        ui.set_third_party_template(SharedString::from(value.third_party_reader_command.clone()));
        ui.set_third_party_status(SharedString::from(third_party_status(&value)));
        ui.set_third_party_configured(!value.third_party_reader_command.trim().is_empty());
        // 网络功能开关（Comic Vine）：关掉后右键不出现入口
        ui.set_network_enabled(value.network_enabled);
        // 自动扫描（LIB-03）：启动时更新 + 定时扫描
        ui.set_update_on_startup(value.update_on_startup);
        ui.set_check_on_start(value.check_on_start);
        // 封面背景层（LIB-37）：设置回显；关掉时清掉两层（打开时等选中项触发请求）
        ui.set_background_from_cover(value.library_background_from_cover);
        ui.set_background_opacity(value.library_background_opacity as f32);
        ui.set_background_blur(value.library_background_blur as f32);
        if !value.library_background_from_cover {
            refresh::clear_background_layer(ui);
        }
        ui.set_scan_schedule(SharedString::from(value.scan_schedule.clone()));
        ui.set_scan_interval_text(SharedString::from(value.scan_interval_minutes.to_string()));
        ui.set_scan_daily_time_text(SharedString::from(value.scan_daily_time.clone()));
        // 搜索语法帮助（LIB-10）：字段表来自 core 的 SEARCH_FIELDS
        ui.set_search_help_rows(slint::ModelRc::new(slint::VecModel::from(
            crate::library::search_help::rows(),
        )));
    }

    /// 第三方阅读器命令模板（LIB-34）：校验通过才落盘，结果写回设置面板。
    fn set_third_party_template(self: &Rc<Self>, template: String) {
        let trimmed = template.trim().to_string();
        if !trimmed.is_empty() {
            if let Err(error) = comic_library_core::validate_third_party_template(&trimmed) {
                // 没通过校验就不落盘：界面里立刻给出原因
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_third_party_template(SharedString::from(trimmed));
                    ui.set_third_party_status(SharedString::from(crate::tr!(
                        "第三方阅读器模板无效：{}",
                        error
                    )));
                }
                return;
            }
        }
        let result = self.settings.borrow_mut().set(
            SettingKey::ThirdPartyReaderCommand,
            SettingValue::Text(trimmed.clone()),
        );
        match result {
            Ok(()) => {
                let value = self.settings.borrow().value().clone();
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_third_party_configured(!trimmed.is_empty());
                    ui.set_third_party_status(SharedString::from(third_party_status(&value)));
                }
                set_toast(
                    &self.ui,
                    if trimmed.is_empty() {
                        crate::tr!("已清空第三方阅读器命令")
                    } else {
                        crate::tr!("第三方阅读器命令已保存")
                    },
                );
            }
            Err(error) => set_toast(&self.ui, crate::tr!("设置未保存：{}", error)),
        }
    }

    /// 主题偏好（设置 `theme.mode`）：0 = 跟随系统，1 = 浅色，2 = 深色，3 = 自定义。
    fn set_theme_mode(self: &Rc<Self>, index: i32) {
        let name = match index {
            1 => "light",
            2 => "dark",
            3 => "custom",
            _ => "system",
        };
        let result = self
            .settings
            .borrow_mut()
            .set(SettingKey::ThemeMode, SettingValue::Text(name.into()));
        match result {
            Ok(()) => {
                if let Some(ui) = self.ui.upgrade() {
                    self.apply_settings(&ui);
                }
                set_toast(&self.ui, crate::tr!("主题已保存，重启后生效").to_string());
            }
            Err(error) => set_toast(&self.ui, crate::tr!("设置未保存：{}", error)),
        }
    }

    /// 界面语言（docs/07 §7 / GAP-P2-4）：0 = 跟随系统，1 = 简体中文，2 = English。
    ///
    /// Slint 的翻译是全局的（`select_bundled_translation`），运行时切换要重建窗口，
    /// 所以这里只落盘 + 提示重启；下次启动由 `i18n::apply` 选目录里的那套 .po。
    fn set_language_mode(self: &Rc<Self>, index: i32) {
        let language = crate::i18n::Language::from_index(index);
        let result = crate::i18n::set_language(&mut self.settings.borrow_mut(), language);
        match result {
            Ok(()) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_language_mode(language.index());
                }
                set_toast(
                    &self.ui,
                    crate::tr!("界面语言已保存，重启后生效").to_string(),
                );
            }
            Err(error) => set_toast(&self.ui, crate::tr!("设置未保存：{}", error)),
        }
    }
}

/// 第三方阅读器命令模板的状态文案（LIB-34）：空 / 校验失败 / 程序存在与否。
fn third_party_status(value: &crate::settings::AppSettings) -> String {
    let template = value.third_party_reader_command.trim();
    if template.is_empty() {
        return crate::tr!("未配置（右键菜单里不会出现这一项）");
    }
    match comic_library_core::build_third_party_command(
        template,
        &comic_library_core::ThirdPartyValues {
            comic_file_path: "/tmp/comic.cbz".to_string(),
            page: Some(1),
            library_root: "/tmp".to_string(),
        },
    ) {
        Ok(command) => {
            if std::path::Path::new(&command.program).exists() {
                crate::tr!("已保存：{}", command.program)
            } else {
                crate::tr!("已保存，但找不到程序：{}", command.program)
            }
        }
        Err(error) => crate::tr!("第三方阅读器模板无效：{}", error),
    }
}

mod actions;
pub(crate) mod comicvine;
mod corrupt;
mod covers;
mod delete;
mod duplicates;
mod folders;
mod lifecycle;
pub mod list_io;
mod maintenance;
mod metadata;
mod move_to_folder;
mod numbers;
mod on_deck;
mod organize;
pub mod portable;
mod refresh;
mod rows;
mod scan;
mod scan_schedule;
mod selection;
mod sidebar;
mod sidebar_folders;
mod sidebar_tree;
mod smart_lists;
mod stats;
mod status;
mod taxonomy;
mod theme_editor;
mod tree_nav;
mod view;
mod watch;
mod wire;

// 子模块里的自由函数（刷新 / 网格 / 侧栏 / 扫描 / 状态）在 app.rs 里直接按名字调用。
use refresh::*;
use status::*;

impl App {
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
                // 通知里带着哈希：只对账这一本，不再整表扫一遍（2026-10-02）
                match store.sync_from_reader_state(&state_db, Some(&hash)) {
                    Ok(count) => tracing::info!(hash, count, "已同步阅读器进度"),
                    Err(error) => tracing::warn!(%error, "同步阅读器进度失败"),
                }
                refresh_after_reading_async(Arc::clone(&inner), weak.clone());
            }
        });
    }

    /// 启动：命令行给了目录就打开/建库，否则恢复最近打开的库。
    pub fn start(self: &Rc<Self>) {
        self.start_scan_scheduler();
        self.start_nav_state_watch();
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
                        crate::tr!("上次的库已不在：{}（请重新选择）", entry.path),
                    );
                }
            }
            None => set_status(
                &self.ui,
                crate::tr!("还没有漫画库：点「打开库」或「新建库」"),
            ),
        }
    }

    /// 退出前的收尾（`library::run` 的关窗回调）：把导航状态写回库设置
    /// （`docs/05` LIB-38 跨重启恢复），这样滚动位置这类只在最后才变化的状态也能留住。
    pub fn shutdown(self: &Rc<Self>) {
        self.persist_nav_state();
    }

    /// 启动检查更新（`docs/03` §7.1 `updates.checkOnStart`）：只查 GitHub Releases 的最新
    /// tag，发现新版本给一条 toast；网络请求在后台线程（`run()` 在窗口显示后调用）。
    pub fn check_updates_on_start(self: &Rc<Self>) {
        let weak = self.ui.clone();
        crate::common::update_check::spawn_check_on_start(
            self.settings.borrow().value(),
            move |message| set_toast(&weak, message),
        );
    }
}
