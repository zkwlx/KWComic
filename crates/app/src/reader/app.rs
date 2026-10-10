//! 阅读器状态机：会话管理、页面调度、进度与书签持久化。
//!
//! 线程规则与书库一致：SQLite 读写、解码与缩放都在后台线程；UI 线程只写模型、建图片。
//! `slint::Image` 不是 Send，因此渲染好的页面缓存在 UI 线程的 thread-local 里。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use comic_imaging::{Filters, FitMode, ResizeAlgorithm, Rotation};
use comic_reader_core::{
    BookOverrides, ExportFormat, ExportJob, ExportNaming, ExportRequest, LayoutOptions,
    NamedBookmark, OverwritePolicy, PageSizes, QueueDirection, ReaderSession, ReadingDirection,
    SessionManager, ViewMode, spread_index, spreads_with_wide_pages,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::common::{self as util, ByteLruCache};
use crate::reader::disk_cache::DiskPageCache;
use crate::reader::nav::{NavDirection, step_target};
use crate::reader::pages::{
    Job, MAX_SCALE, NormalizedRegion, PageService, RenderKey, RenderSpec, RenderedPixels,
};
use crate::settings::{
    SettingKey, SettingValue, Settings, format_filters, format_reading_direction, format_view_mode,
    parse_filters, parse_hex_color, parse_reading_direction, parse_view_mode,
};
use crate::{ReaderPageItem, ReaderRecentItem, ReaderSliceItem, ReaderTileItem, ReaderWindow};

/// 页面缓存预算的缺省值（MB）；启动后按设置 `memoryBudgetMb` 覆盖。
const DEFAULT_CACHE_BUDGET_MB: usize = 768;
/// 缩略图目标宽度（逻辑像素）。
const THUMB_WIDTH: f32 = 92.0;
/// 缩略图流预设 `overlapped` 的目标宽度（比 stripe 大一圈，见 docs/06 READ-13）。
const THUMB_WIDTH_OVERLAPPED: f32 = 140.0;
/// 连续模式一页左右的留白（与 .slint 里的 12px×2 对齐）。
const CONTINUOUS_PADDING: f32 = 24.0;
/// 页与页之间的间距（与 .slint 的 8px 对齐）。
const CONTINUOUS_GAP: f32 = 8.0;
/// 连续模式行里页面区的垂直内边距合计（与 .slint 的 `y: 4px; height: parent.height - 8px` 对齐）。
pub(super) const CONTINUOUS_ROW_INSET_Y: f32 = 8.0;
/// 渲染工作线程数。
const PAGE_WORKERS: usize = 3;
/// 连续滚动的设备像素比上限（一屏多页，2× 的目标太大）。
const CONTINUOUS_MAX_SCALE: f32 = 1.5;
/// 加密文件连续输错密码的上限（`docs/04` §9：错误密码可重试，连续 3 次失败停止）。
const MAX_PASSWORD_ATTEMPTS: u8 = 3;
mod auto_scroll;
mod cli;
mod click_zones;
mod clock;
mod export_ui;
mod magnifier;
mod persist;
mod render;
mod settings_ui;
mod shortcuts;
mod slices;
mod split;
mod tile;
mod toast;
mod window;
mod wire;

use auto_scroll::DEFAULT_AUTO_SCROLL_SPEED;
use cli::parse_arguments;
pub use cli::{cli_path, cli_queue};
use clock::{
    READING_CLOCK_TICK, ReadingClock, flush_reading_seconds, load_recents_async,
    switch_reading_session,
};
use magnifier::{MagnifierRegion, MagnifierSpec, push_magnifier_ui};
use persist::{
    persist_progress_async, persist_rotation, rotation_applied_toast, save_image_options,
};
use render::{
    apply_render, mark_active_thumb, push_bookmarks_for, push_named_bookmarks_for,
    push_outline_for, push_pages_if_continuous, push_problems, push_thumbs_for, render_current,
    request_continuous_page,
};
use tile::{
    push_tile_screen, set_tile_start, tile_previous_screen_start, tile_screen, tile_screen_start,
};
use toast::{device_scale, now_millis, set_status_toast, toast_async};

thread_local! {
    /// 渲染好的页面：按字节预算淘汰（预算 = 设置里的 `memoryBudgetMb`）。
    static IMAGE_CACHE: RefCell<ByteLruCache<RenderKey, CachedPage>> =
        RefCell::new(ByteLruCache::new(DEFAULT_CACHE_BUDGET_MB * 1024 * 1024));
    static THUMB_CACHE: RefCell<HashMap<(u64, u32), Image>> = RefCell::new(HashMap::new());
}

/// 缓存里的页面：图片 + 逻辑显示尺寸（字节数由 `ByteLruCache` 单独记账）。
type CachedPage = (Image, (f32, f32));

fn cached_page(key: &RenderKey) -> Option<CachedPage> {
    IMAGE_CACHE.with(|cache| cache.borrow().get(key).cloned())
}

fn store_page(key: RenderKey, image: Image, display: (f32, f32), bytes: usize) {
    IMAGE_CACHE.with(|cache| cache.borrow_mut().insert(key, (image, display), bytes));
    tracing::debug!(used_bytes = image_cache_bytes(), "页面缓存");
}

fn image_cache_bytes() -> usize {
    IMAGE_CACHE.with(|cache| cache.borrow().used_bytes())
}

/// 设置里的内存预算（MB）→ 页面缓存字节预算。
fn set_cache_budget_mb(megabytes: u32) {
    IMAGE_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .set_budget(megabytes as usize * 1024 * 1024)
    });
}

fn cached_thumb(generation: u64, page: u32) -> Option<Image> {
    THUMB_CACHE.with(|cache| cache.borrow().get(&(generation, page)).cloned())
}

fn store_thumb(generation: u64, page: u32, image: Image) {
    THUMB_CACHE.with(|cache| {
        cache.borrow_mut().insert((generation, page), image);
    });
}

fn clear_image_cache() {
    IMAGE_CACHE.with(|cache| cache.borrow_mut().clear());
    clear_thumb_cache();
}

fn clear_thumb_cache() {
    THUMB_CACHE.with(|cache| cache.borrow_mut().clear());
}

/// 渲染参数（视口 + 适配 + 缩放）。
#[derive(Clone, Copy, Debug)]
struct SpecState {
    /// 单页 / 双页的页面区（逻辑像素）。
    viewport: (f32, f32),
    /// 连续滚动的页面区（逻辑像素）。
    continuous: (f32, f32),
    scale: f32,
    fit: FitMode,
    /// 原始尺寸（1 逻辑像素 = 1 源像素）。
    original: bool,
    zoom: f32,
    /// 缩放算法（设置 `image.scaling`）。
    algorithm: ResizeAlgorithm,
    /// 低性能模式（设置 `lowPerformanceMode`）。
    low_performance: bool,
    /// 自动裁白边（设置 `imageCropBorders`，READ-32）。
    crop_borders: bool,
    /// 预取屏数（设置 `prefetchPages`，前后各取）。
    prefetch_pages: u8,
}

impl Default for SpecState {
    fn default() -> Self {
        Self {
            viewport: (900.0, 700.0),
            continuous: (900.0, 700.0),
            scale: 1.0,
            fit: FitMode::Contain,
            original: false,
            zoom: 1.0,
            algorithm: ResizeAlgorithm::Lanczos3,
            low_performance: false,
            crop_borders: false,
            prefetch_pages: 2,
        }
    }
}

/// 设置里的缩放算法名 → `ResizeAlgorithm`。
fn scaling_from_setting(name: &str) -> ResizeAlgorithm {
    match name {
        "nearest" => ResizeAlgorithm::Nearest,
        "bilinear" => ResizeAlgorithm::Bilinear,
        _ => ResizeAlgorithm::Lanczos3,
    }
}

/// `ResizeAlgorithm` → 设置里的名字（写回设置用）。
fn scaling_name(algorithm: ResizeAlgorithm) -> &'static str {
    match algorithm {
        ResizeAlgorithm::Nearest => "nearest",
        ResizeAlgorithm::Bilinear => "bilinear",
        ResizeAlgorithm::Lanczos3 => "lanczos3",
    }
}

/// 设置里的缩放算法名 → 设置面板的分段索引（0/1/2）。
fn scaling_index(name: &str) -> i32 {
    match name {
        "nearest" => 0,
        "bilinear" => 1,
        _ => 2,
    }
}

/// 当前打开的会话。
#[derive(Clone)]
struct Current {
    id: String,
    hash: String,
    page_count: u32,
    handle: Arc<Mutex<ReaderSession>>,
    layout: LayoutOptions,
    filters: Filters,
    rotation: Rotation,
    bookmarks: [i32; 3],
    spreads: Vec<Vec<u32>>,
    /// 逐页尺寸（连续模式占位；惰性探测后缓存）。
    page_sizes: PageSizes,
    /// 宽幅跨页页码（升序，1 起）：这些页在双页模式里独占一屏（READ-05 / R11 第①步）
    wide_pages: Vec<u32>,
    /// 手动跨页标记（READ-05）：页 → 是否跨页；没出现的页按「宽 > 高」启发式判。
    wide_page_overrides: std::collections::HashMap<u32, bool>,
    /// 逐书固定的显示设置（READ-29 附「只对本书生效」）。
    book_overrides: BookOverrides,
    /// 命名书签（READ-17 扩展；下标与界面模型同序）。
    named_bookmarks: Vec<NamedBookmark>,
    /// 逐页旋转覆盖（READ-10）：页 → 角度；未命中时用整本的 `rotation`
    page_rotations: std::collections::HashMap<u32, u16>,
}

impl Current {
    fn refresh_spreads(&mut self) {
        self.spreads = spreads_with_wide_pages(self.page_count, &self.layout, &self.wide_pages);
    }

    /// 当前页所在的展开页（1 起页码数组）。
    fn spread_of(&self, page: u32) -> Vec<u32> {
        let page = page.clamp(1, self.page_count.max(1));
        if self.layout.mode == ViewMode::Continuous || self.spreads.is_empty() {
            return vec![page];
        }
        // 注意：`spread_index` 收的是 1 起的页码
        let index = spread_index(page, &self.spreads);
        self.spreads
            .get(index)
            .cloned()
            .unwrap_or_else(|| vec![page])
    }

    /// 某一页的有效旋转：逐页覆盖优先，否则用整本默认（与 `comic_reader_core` 的规则一致）。
    fn rotation_for(&self, page: u32) -> Rotation {
        self.page_rotations
            .get(&page)
            .map(|degrees| rotation_from_degrees(*degrees))
            .unwrap_or(self.rotation)
    }

    /// 一屏的逐页旋转（READ-10）：顺序与 `pages` 一致（单页时第二项为空）。
    fn rotations_for(&self, pages: &[u32]) -> [Rotation; 2] {
        [
            pages
                .first()
                .map(|page| self.rotation_for(*page))
                .unwrap_or(self.rotation),
            pages
                .get(1)
                .map(|page| self.rotation_for(*page))
                .unwrap_or(Rotation::None),
        ]
    }
}

/// 工具栏看门狗的会话状态（UI 线程读写；`reader/toolbar.rs` 只管纯状态迁移）。
#[derive(Default)]
struct ToolbarWatch {
    visibility: crate::reader::toolbar::ToolbarVisibility,
    /// 上一次轮询到的鼠标位置（点，屏幕坐标）；`None` = 还没采到。
    last_mouse: Option<(f64, f64)>,
    /// 本轮空闲是否已经隐藏过鼠标指针（鼠标一动就复位，见 `reader::cursor`）。
    cursor_hidden: bool,
}

/// 当前鼠标位置（macOS：`NSEvent.mouseLocation`，屏幕坐标、单位是点、原点在左下角）。
///
/// 为什么要直接问 AppKit：Slint 的指针事件会被页面 / 面板的 `TouchArea` 命中，铺在最底层的
/// 活动探针在正文上看不到 `move`，只靠 `ui-activity` 的话「移动鼠标唤出工具栏」不生效。
/// 其它平台返回 `None`，退回 `ui-activity`（窗口模式本来就不会自动隐藏）。
#[cfg(target_os = "macos")]
fn mouse_location() -> Option<(f64, f64)> {
    let point = objc2_app_kit::NSEvent::mouseLocation();
    Some((point.x, point.y))
}

#[cfg(not(target_os = "macos"))]
fn mouse_location() -> Option<(f64, f64)> {
    None
}

/// 把状态机的结论写回界面（`show-toolbar` 的唯一写入口）。
fn apply_toolbar_visibility(
    ui: &ReaderWindow,
    visibility: crate::reader::toolbar::ToolbarVisibility,
) {
    ui.set_show_toolbar(visibility.is_visible());
    sync_bars_inset(ui);
}

/// 非全屏时页面区要让开顶部工具栏与底部 bar（它们常显、不是 overlay）；全屏时保持
/// overlay 语义（`docs/06` READ-14：显隐不重排内容），两个值都是 0。
///
/// 2026-10-03 用户反馈「非全屏时顶栏遮住漫画」：页面区以前按整窗排版，而顶栏在窗口模式
/// 下不会自动隐藏。这里把 inset 统一算好下发，保证「算尺寸」和「摆位置」用同一个矩形。
fn sync_bars_inset(ui: &ReaderWindow) {
    let (top, bottom) = if ui.get_fullscreen() {
        (0.0, 0.0)
    } else {
        (
            ui.get_toolbar_height().max(0.0),
            ui.get_bottom_bar_height().max(0.0),
        )
    };
    ui.set_page_inset_top(top);
    ui.set_page_inset_bottom(bottom);
}

/// 记一次「有活动」：只重置空闲倒计时（显隐由状态机与 `⌘⇧T` 决定，见 `reader::toolbar`）。
fn note_activity(inner: &Arc<Inner>, _ui: &ReaderWindow) {
    inner
        .last_activity_ms
        .store(now_millis(), Ordering::Relaxed);
}

/// 一次打开请求（PDF 密码重试也走它，`docs/16` P0 T3）。
#[derive(Clone)]
struct OpenRequest {
    path: PathBuf,
    start_page: Option<u32>,
    mode: Option<ViewMode>,
    /// 书库当前网格顺序（绝对路径；`None` = 没给 → 按同目录兜底）。用户 2026-10-05。
    queue: Option<Vec<PathBuf>>,
    /// 加密文件（PDF / ZIP / RAR / 7Z）的用户密码（`None` = 未加密，或还没要到；
    /// 只在内存，不落盘、不写日志）。
    password: Option<String>,
    /// 已经输错过几次密码（连续 3 次停止，`docs/04` §9）。
    password_attempts: u8,
}

struct Inner {
    manager: Arc<SessionManager>,
    data_root: PathBuf,
    /// 缓存根目录（多窗口 `open_new_window` 复用它，`docs/17` #17）。
    cache_root: PathBuf,
    state: Mutex<Option<Current>>,
    spec: Mutex<SpecState>,
    generation: AtomicU64,
    progress_generation: AtomicU64,
    /// 页面渲染服务（同一份渲染的在途去重由它自己记账，见 `pages::Inflight`）。
    pages: PageService,
    /// 磁盘交付缓存（`None` = 关闭或降级）；预算与清空都由它在内部记账。
    disk_cache: Option<Arc<DiskPageCache>>,
    /// 最近一次用户活动（Unix 毫秒）：工具栏自动隐藏的倒计时基准（GAP-P0-3）。
    last_activity_ms: AtomicU64,
    /// 阅读时长账本（唯一写入方是心跳定时器与打开 / 退出路径）。
    reading_clock: Mutex<ReadingClock>,
    /// 工具栏显隐状态机（READ-14）：唯一写入方是看门狗与 `⌘⇧T` / `⌃⌘F` 处理函数。
    toolbar_watch: Mutex<ToolbarWatch>,
    /// 正在进行的导出（READ-22）：取消标记；`None` = 没有导出在跑。
    export_cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// 加密文件（PDF / 压缩包）等待输入密码的请求（`docs/16` P0 T3 / `docs/04` §9）：确认后用它重开。
    pending_locked_open: Mutex<Option<OpenRequest>>,
    /// 平铺模式（READ-29）当前屏的起始页：窗口尺寸变化时按它重排
    tile_start: Mutex<u32>,
    /// 显示区当前展示的屏（页数组）：翻页过渡（`docs/06` READ-01 附）据此判断是否真的换屏。
    /// 唯一写入方是 `render` 的应用路径；打开新书时清空（第一屏不做过渡，避免跨书淡入）。
    last_applied_pages: Mutex<Vec<u32>>,
    /// 放大镜（READ-20）：规格（唯一写入方是 `App` 的放大镜方法）与最近一次专属渲染的键
    /// （回投时拿它丢过期结果：翻页 / 改倍数后旧图不能盖上来）。
    magnifier: Mutex<MagnifierSpec>,
    magnifier_key: Mutex<Option<RenderKey>>,
    /// 最近一次切片请求的区域（页面显示坐标）；指针挪出它就要重取（见放大镜子模块）。
    magnifier_region: Mutex<Option<MagnifierRegion>>,
    /// 页面区最近一次单击（`docs/06` READ-12）：双击撤翻页需要「第一击前的页码」，
    /// 唯一写入方是 `app/click_zones.rs`。
    page_click: Mutex<Option<click_zones::PageClickRecord>>,
    /// 连续模式切片调度的锚点（唯一写入方是 `slices` 模块）。
    continuous_window: Mutex<slices::ContinuousWindow>,
    /// 无痕阅读（READ-31）：本次会话不写进度 / 时长 / 已读 / 最近与打开次数。
    /// 唯一写入方是 `App::toggle_incognito`；打开路径由 `SessionManager` 的同名开关兜住。
    incognito: AtomicBool,
}

/// 应用句柄（UI 线程持有）。
pub struct App {
    ui: slint::Weak<ReaderWindow>,
    inner: Arc<Inner>,
    /// 设置只在 UI 线程读写（`App` 是 `Rc`）。
    settings: RefCell<Settings>,
    /// 快捷键生效映射（`docs/17` #6；唯一写入方是 `app::shortcuts` 模块，UI 线程）。
    shortcuts: RefCell<crate::reader::shortcuts::ShortcutMap>,
    /// 快捷键编辑器正在录制的动作 id（`None` = 没在录制）。
    shortcut_recording: RefCell<Option<String>>,
    /// 平铺模式（READ-29）的窗口尺寸看门狗：窗口尺寸变了就重排，
    /// 不依赖某个控件是否在场/是否上报视口（见 `tile_viewport`）。
    _tile_size_watch: slint::Timer,
    /// 系统全屏状态（绿灯按钮 / 系统 Esc）的同步与落盘看门狗。
    _window_state_watch: slint::Timer,
    /// 启动恢复全屏的分步看门狗：等原生窗口真正映射出来再请求（见 `restore_fullscreen_on_start`）。
    _fullscreen_restore_watch: slint::Timer,
    /// 阅读账本心跳：每 [`READING_CLOCK_TICK`] 结算一次当前漫画的阅读时长。
    _reading_clock_watch: slint::Timer,
    /// `show()` 之前的窗口逻辑尺寸：恢复全屏时用它判断原生窗口是否已经映射出来。
    window_initial_size: Cell<(f32, f32)>,
    /// 自动滚动（READ-21）：是否在跑、速度（倍率）、以及「这次 content-y 变化是自己造成的」标记。
    auto_scroll: Cell<bool>,
    auto_scroll_speed: Cell<f32>,
    auto_scroll_step: Cell<bool>,
    _auto_scroll_timer: slint::Timer,
    /// 低性能模式缩小放大镜只提示一次（会话内）。
    magnifier_low_perf_noted: Cell<bool>,
    /// 放大镜切片的停手重取（指针挪出切片后延时取新切片，见放大镜子模块）。
    _magnifier_region_timer: slint::Timer,
}

impl App {
    pub fn new(
        ui: &ReaderWindow,
        manager: Arc<SessionManager>,
        data_root: PathBuf,
        cache_root: PathBuf,
        settings: Settings,
    ) -> Rc<Self> {
        // 多窗口（`docs/17` #17）：进程内窗口计数 +1；关闭时在 `close_reader_window` 里 -1
        crate::reader::register_reader_window();
        // 主题（`docs/12` R2：启动时确定）：`theme.mode = custom` 时先用 `theme.custom`
        // 的 `basedOn` 定深浅，再覆盖 token（`docs/07` §6.2）。放这里而不是 `run()`：
        // 集成测试直接构造 `App`，走的是同一条路径。
        ui.set_dark_mode(crate::common::resolve_dark_mode_for(
            &settings.value().theme_mode,
            &settings.value().theme_custom,
        ));
        crate::common::theme::apply_to_reader(ui, settings.value());
        // 磁盘交付缓存（GAP-P0-4）：POC 存未编码 RGBA，目录见 disk_cache 模块头
        let disk_cache = {
            let capacity_mb = settings.value().page_cache_mb;
            // 交付的是未编码 RGBA（与历史版本编码格式不同，见 disk_cache 模块头）
            let cache_dir = comic_core::paths::reader_page_cache_dir(&cache_root);
            let cache_db = comic_core::paths::reader_page_cache_db_path(&cache_root);
            match DiskPageCache::open(&cache_db, &cache_dir, u64::from(capacity_mb) * 1024 * 1024) {
                Ok(cache) => {
                    let stats = cache.stats();
                    tracing::info!(
                        path = %cache_dir.display(),
                        capacity_mb,
                        entries = stats.entries,
                        used_bytes = stats.bytes,
                        "磁盘交付缓存已就绪"
                    );
                    Some(Arc::new(cache))
                }
                Err(error) => {
                    tracing::warn!(%error, "磁盘交付缓存不可用，降级为只用内存缓存");
                    None
                }
            }
        };
        // 页面回调需要 Arc<Inner>，用 OnceLock 打破环
        let inner_slot: Arc<std::sync::OnceLock<Arc<Inner>>> = Arc::new(std::sync::OnceLock::new());
        let pages = PageService::new(
            PAGE_WORKERS,
            {
                let weak = ui.as_weak();
                let slot = Arc::clone(&inner_slot);
                Arc::new(move |result: RenderedPixels| {
                    if let Some(inner) = slot.get() {
                        apply_render(Arc::clone(inner), weak.clone(), result);
                    }
                })
            },
            disk_cache.clone(),
        );

        // 放大镜默认值（`docs/03` §7.1 `magnifier.*`）：启动时作为会话初始规格；
        // 面板里的「放大镜默认值」改完会同时更新会话与 settings.json。
        let magnifier_spec = {
            let value = settings.value();
            magnifier::magnifier_spec_from_settings(
                value.magnifier_enabled,
                &value.magnifier_shape,
                value.magnifier_ring,
                value.magnifier_width,
                value.magnifier_zoom as f32,
                value.magnifier_edge_ease,
            )
        };

        let inner = Arc::new(Inner {
            manager,
            data_root,
            cache_root,
            state: Mutex::new(None),
            spec: Mutex::new(SpecState::default()),
            generation: AtomicU64::new(0),
            progress_generation: AtomicU64::new(0),
            pages,
            disk_cache,
            last_activity_ms: AtomicU64::new(now_millis()),
            reading_clock: Mutex::new(ReadingClock::new(now_millis())),
            toolbar_watch: Mutex::new(ToolbarWatch::default()),
            export_cancel: Mutex::new(None),
            pending_locked_open: Mutex::new(None),
            tile_start: Mutex::new(1),
            last_applied_pages: Mutex::new(Vec::new()),
            magnifier: Mutex::new(magnifier_spec),
            magnifier_key: Mutex::new(None),
            magnifier_region: Mutex::new(None),
            page_click: Mutex::new(None),
            continuous_window: Mutex::new(slices::ContinuousWindow::default()),
            incognito: AtomicBool::new(false),
        });
        let _ = inner_slot.set(Arc::clone(&inner));

        let app = Rc::new(Self {
            ui: ui.as_weak(),
            inner,
            settings: RefCell::new(settings),
            shortcuts: RefCell::new(crate::reader::shortcuts::ShortcutMap::default()),
            shortcut_recording: RefCell::new(None),
            _tile_size_watch: slint::Timer::default(),
            _window_state_watch: slint::Timer::default(),
            _fullscreen_restore_watch: slint::Timer::default(),
            _reading_clock_watch: slint::Timer::default(),
            window_initial_size: Cell::new(logical_window_size(ui)),
            auto_scroll: Cell::new(false),
            auto_scroll_speed: Cell::new(DEFAULT_AUTO_SCROLL_SPEED),
            auto_scroll_step: Cell::new(false),
            _auto_scroll_timer: slint::Timer::default(),
            magnifier_low_perf_noted: Cell::new(false),
            _magnifier_region_timer: slint::Timer::default(),
        });
        app.wire(ui);
        app.apply_settings();
        app.load_shortcuts();
        app.start_toolbar_watchdog();
        app.start_tile_size_watch();
        app.start_window_state_watch();
        app.start_reading_clock();
        app.start_auto_scroll_timer();
        app
    }

    /// 把设置应用到运行态：渲染参数、页面缓存预算、UI 属性（启动与每次改设置后调用）。
    fn apply_settings(self: &Rc<Self>) {
        let (
            algorithm,
            low_performance,
            crop_borders,
            prefetch_pages,
            budget_mb,
            page_cache_mb,
            background,
            webtoon,
            preset,
            software,
            external_fallback,
        ) = {
            let settings = self.settings.borrow();
            let value = settings.value();
            (
                scaling_from_setting(&value.image_scaling),
                value.low_performance_mode,
                value.image_crop_borders,
                value.prefetch_pages,
                value.memory_budget_mb,
                value.page_cache_mb,
                value.background_color.clone(),
                value.continuous_mode == "webtoon",
                value.thumbnail_flow_preset == "overlapped",
                value.thumbnail_flow_software,
                value.external_archive_fallback,
            )
        };
        // 外部 7z / unrar 后备（docs/03 `externalArchiveFallback`）：内置解压失败时交给系统工具。
        // 会话层每次打开漫画时读这个标记，所以改完设置**下次打开**生效（与 README 的说明一致）。
        self.inner
            .manager
            .set_external_archive_fallback(external_fallback);
        // 「只对本书生效」（READ-29 附）固定过的书：裁边 / 拆分宽页用书里的值，不跟全局走。
        let pinned = self
            .current()
            .map(|current| current.book_overrides)
            .filter(|overrides| overrides.pinned);
        let effective_crop_borders =
            pinned.map_or(crop_borders, |overrides| overrides.crop_borders);
        let split_wide_pages = self.settings.borrow().value().image_split_wide_pages;
        let effective_split_wide_pages =
            pinned.map_or(split_wide_pages, |overrides| overrides.split_wide_pages);
        if let Ok(mut spec) = self.inner.spec.lock() {
            spec.algorithm = algorithm;
            spec.low_performance = low_performance;
            spec.crop_borders = effective_crop_borders;
            spec.prefetch_pages = prefetch_pages;
        }
        set_cache_budget_mb(budget_mb);
        if let Some(cache) = self.inner.disk_cache.as_ref() {
            cache.set_capacity_bytes(u64::from(page_cache_mb) * 1024 * 1024);
        }
        tracing::info!(
            ?algorithm,
            low_performance,
            crop_borders,
            prefetch_pages,
            cache_budget_mb = budget_mb,
            page_cache_mb,
            background = %background,
            webtoon,
            thumb_overlapped = preset,
            thumb_software = software,
            external_archive_fallback = external_fallback,
            "设置已应用"
        );
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_scaling_index(scaling_index(scaling_name(algorithm)));
        ui.set_prefetch_pages(i32::from(prefetch_pages));
        ui.set_memory_budget_mb(budget_mb as i32);
        ui.set_low_performance(low_performance);
        ui.set_crop_borders(effective_crop_borders);
        ui.set_split_wide_pages(effective_split_wide_pages);
        ui.set_webtoon_mode(webtoon);
        ui.set_continuous_gap(if webtoon { 0.0 } else { CONTINUOUS_GAP });
        ui.set_thumb_preset_index(if preset { 1 } else { 0 });
        ui.set_thumb_software(software);
        ui.set_external_fallback(external_fallback);
        ui.set_page_cache_mb(page_cache_mb as i32);
        if let Ok(rgb) = parse_hex_color(&background) {
            ui.set_reader_background(slint::Color::from_rgb_u8(rgb[0], rgb[1], rgb[2]));
        }
        if let Ok(spec) = self.inner.magnifier.lock() {
            push_magnifier_ui(&ui, &spec);
        }
        // 面板里的「放大镜默认值」（`docs/03` §7.1 `magnifier.*`）：只回显设置文件里的值；
        // 会话规格（上面那份）只有在启动与面板改默认值时才与它同步。
        {
            let settings = self.settings.borrow();
            let value = settings.value();
            ui.set_magnifier_default_enabled(value.magnifier_enabled);
            ui.set_magnifier_default_shape(magnifier::magnifier_shape_index(
                &value.magnifier_shape,
                value.magnifier_ring,
            ));
            ui.set_magnifier_default_width(value.magnifier_width);
            ui.set_magnifier_default_zoom(value.magnifier_zoom as f32);
            ui.set_magnifier_default_edge_ease(value.magnifier_edge_ease);
            ui.set_single_instance(value.single_instance);
            ui.set_check_on_start(value.check_on_start);
            ui.set_page_click_zones(value.mouse_mode == "clickZones");
            ui.set_language_mode(crate::i18n::Language::from_setting(&value.language).index());
        }
        self.refresh_cache_stats();
    }

    /// 写一个设置项（校验 + 落盘）；成功后再把运行态与 UI 同步过来。
    fn update_setting(self: &Rc<Self>, key: SettingKey, value: SettingValue) -> bool {
        let result = self.settings.borrow_mut().set(key, value);
        match result {
            Ok(()) => {
                self.apply_settings();
                true
            }
            Err(error) => {
                set_status_toast(&self.ui, crate::tr!("设置未保存：{}", error));
                false
            }
        }
    }

    /// 启动：命令行给了路径就打开，否则显示最近打开列表。
    pub fn start(self: &Rc<Self>) {
        let (path, start_page, mode, _queue_file) = parse_arguments();
        if let Some(path) = path {
            tracing::info!(path = %path.display(), "从命令行打开漫画");
            // 书库拉起本进程时给的网格顺序（`--queue-file`）；没有就是空表 → 按目录兜底
            let queue = cli_queue();
            self.request_open(OpenRequest {
                path,
                start_page,
                mode,
                queue: (!queue.is_empty()).then_some(queue),
                password: None,
                password_attempts: 0,
            });
        } else {
            self.load_recents();
        }
    }

    /// 外部投递进来的路径（单实例转发 docs/12 P2-2 / Finder 打开 P2-3）：在 UI 线程切到这本漫画。
    pub fn open_external_path(self: &Rc<Self>, path: PathBuf) {
        tracing::info!(path = %path.display(), "外部打开：切换到这本漫画");
        self.open_path(path, None, None);
    }

    /// 外部投递 + **书库当前网格顺序**（单实例转发的打开请求带队列，用户 2026-10-05）：
    /// 「上一部 / 下一部」据此走，与用户在书库里看到的那份顺序一致。
    pub fn open_external_path_with_queue(self: &Rc<Self>, path: PathBuf, queue: Vec<PathBuf>) {
        tracing::info!(path = %path.display(), queue = queue.len(), "外部打开（带书库队列）");
        self.request_open(OpenRequest {
            path,
            start_page: None,
            mode: None,
            queue: (!queue.is_empty()).then_some(queue),
            password: None,
            password_attempts: 0,
        });
    }

    fn current(&self) -> Option<Current> {
        self.inner.state.lock().ok().and_then(|state| state.clone())
    }

    fn spec_state(&self) -> SpecState {
        self.inner.spec.lock().map(|spec| *spec).unwrap_or_default()
    }

    /// 连续滚动的页间距：条漫模式（`webtoon`）无间距（READ-28）。
    fn continuous_gap(&self) -> f32 {
        if self.settings.borrow().value().continuous_mode == "webtoon" {
            0.0
        } else {
            CONTINUOUS_GAP
        }
    }

    /// 记一次用户活动（按键 / 指针移动 / 滚动 / 拖拽）：
    /// 只重算工具栏倒计时；**不会**把自动收起的工具栏弹出来（那要指针移到窗口顶部，见
    /// [`Self::reveal_toolbar`]）。
    fn load_recents(self: &Rc<Self>) {
        load_recents_async(Arc::clone(&self.inner), self.ui.clone());
    }

    fn pick_file(self: &Rc<Self>) {
        let dialog = rfd::FileDialog::new()
            .set_title(crate::tr!("打开漫画"))
            .add_filter(
                crate::tr!("漫画"),
                &[
                    "cbz", "cbr", "cb7", "cbt", "zip", "rar", "7z", "tar", "epub", "pdf",
                ],
            )
            .add_filter(crate::tr!("所有文件"), &["*"]);
        if let Some(path) = dialog.pick_file() {
            self.open_path(path, None, None);
        }
    }

    /// 文件 → 「在新窗口中打开…」（多窗口，`docs/17` #17）：选文件 → 开一扇新窗口打开它。
    pub(super) fn pick_file_for_new_window(self: &Rc<Self>) {
        let dialog = rfd::FileDialog::new()
            .set_title(crate::tr!("在新窗口中打开"))
            .add_filter(
                crate::tr!("漫画"),
                &[
                    "cbz", "cbr", "cb7", "cbt", "zip", "rar", "7z", "tar", "epub", "pdf",
                ],
            );
        if let Some(path) = dialog.pick_file() {
            self.open_path_in_new_window(path);
        }
    }

    /// 在一个**新窗口**里打开路径（多窗口，`docs/17` #17）：共享会话管理器 / 数据目录 / 缓存。
    pub(super) fn open_path_in_new_window(self: &Rc<Self>, path: PathBuf) {
        let manager = Arc::clone(&self.inner.manager);
        let data_root = self.inner.data_root.clone();
        let cache_root = self.inner.cache_root.clone();
        match crate::reader::open_new_window(&manager, &data_root, &cache_root, Some((path, None)))
        {
            Ok(_) => {
                crate::common::app_activate::bring_to_front();
            }
            Err(error) => {
                tracing::warn!(%error, "新窗口打开失败");
                toast_async(&self.ui, crate::tr!("新窗口打开失败：{}", error));
            }
        }
    }

    fn drop_files(self: &Rc<Self>, transfer: &slint::DataTransfer) {
        let paths: Vec<PathBuf> = match transfer.file_paths() {
            Ok(paths) => paths.map(PathBuf::from).collect(),
            Err(error) => {
                tracing::warn!(%error, "拖放数据里没有文件路径");
                return;
            }
        };
        if let Some(first) = paths.first().cloned() {
            self.open_path(first, None, None);
        }
    }

    /// 打开一部漫画：后台线程做 IO，UI 线程应用结果。
    fn open_path(self: &Rc<Self>, path: PathBuf, start_page: Option<u32>, mode: Option<ViewMode>) {
        self.request_open(OpenRequest {
            path,
            start_page,
            mode,
            queue: None,
            password: None,
            password_attempts: 0,
        });
    }

    /// 排一次打开（加密文件的密码重试复用同一条链路，`docs/16` P0 T3 / `docs/04` §9）。
    fn request_open(self: &Rc<Self>, request: OpenRequest) {
        // PDF 与其它格式走同一条链路：会话层的 PdfPageSource 直接渲染（docs/16 P0 / D-PDF-2）；
        // 失败时：加密（PDF / ZIP / RAR / 7Z）→ 弹密码框（下面的错误分支）
        // （错密码可重试，连续 3 次停止）；缺 pdfium / 损坏 → 「用系统程序打开」。
        let OpenRequest {
            path,
            start_page,
            mode,
            queue,
            password,
            password_attempts,
        } = request.clone();
        let path = path.canonicalize().unwrap_or(path);
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        // 新漫画的默认图像调整（设置 `imageFiltersDefault`，READ-19）
        let default_filters = self.settings.borrow().value().image_filters_default.clone();
        // 全局默认阅读模式（设置 `viewMode`，docs/03 §7.1）：打开任何漫画都以它为准；
        // 命令行 `--mode` 优先级更高（见下方 `layout.mode` 的应用顺序）。
        let preferred_mode = parse_view_mode(&self.settings.borrow().value().view_mode).ok();
        // 全局阅读方向 / 封面单独成页（docs/03 §7.1）：任何漫画都以最近一次保存的配置打开。
        let settings_value = self.settings.borrow();
        let preferred_direction =
            parse_reading_direction(&settings_value.value().reading_direction)
                .unwrap_or(ReadingDirection::LeftToRight);
        let preferred_cover_single = settings_value.value().show_cover_single;
        // 「只对本书生效」未固定时，裁边 / 拆分宽页也取全局值（打开新书要重新按书生效）。
        let settings_crop_borders = settings_value.value().image_crop_borders;
        let settings_split_wide_pages = settings_value.value().image_split_wide_pages;
        drop(settings_value);
        set_status_toast(&weak, crate::tr!("正在打开 {}…", path.display()));
        std::thread::spawn(move || {
            let open_started = Instant::now();
            let opened = match inner.manager.open_with_queue(
                &path,
                start_page,
                queue.as_deref(),
                password.as_deref(),
            ) {
                Ok(opened) => opened,
                Err(error) => {
                    // 加密文件（PDF / ZIP / RAR / 7Z）：先要密码，不要降级到系统程序
                    // （docs/16 P0 T3 / docs/04 §9）；错密码可重试，连续 3 次停止。
                    if matches!(
                        error,
                        comic_reader_core::ReaderError::Archive(
                            comic_archive::ArchiveError::Encrypted
                        )
                    ) {
                        let attempts = password_attempts + u8::from(request.password.is_some());
                        if attempts >= MAX_PASSWORD_ATTEMPTS {
                            toast_async(&weak, crate::tr!("密码连续错误 3 次，已停止打开"));
                            return;
                        }
                        // 请求（含上一次试过的密码与错误次数）留给确认回调重开；
                        // 密码不对时换提示文案。
                        let retried = request.password.is_some();
                        let mut stashed = request.clone();
                        stashed.password_attempts = attempts;
                        if let Ok(mut slot) = inner.pending_locked_open.lock() {
                            *slot = Some(stashed);
                        }
                        let file_name = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or_default()
                            .to_string();
                        let weak = weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(ui) = weak.upgrade() else { return };
                            ui.set_password_file_name(slint::SharedString::from(file_name));
                            ui.set_password_status(slint::SharedString::from(if retried {
                                crate::tr!("密码不正确，再试一次")
                            } else {
                                String::new()
                            }));
                            ui.set_password_text(slint::SharedString::default());
                            ui.set_show_password_dialog(true);
                            ui.invoke_focus_password_input();
                        });
                        return;
                    }
                    if util::is_pdf(&path) {
                        // 降级：如实说明打不开的原因，然后交给系统 PDF 程序（docs/16 P0 T3）
                        let message = match util::open_externally(&path) {
                            Ok(()) => crate::tr!("PDF 打不开：{}；已用系统程序打开", error),
                            Err(open_error) => {
                                crate::tr!("PDF 打不开：{}；{}", error, open_error)
                            }
                        };
                        toast_async(&weak, message);
                        return;
                    }
                    toast_async(&weak, crate::tr!("打开失败：{}", error));
                    return;
                }
            };
            // 探针：打开会话（哈希 + 开归档 + 读状态库 + 建阅读队列）的耗时
            if crate::common::perf::enabled() {
                crate::common::perf::milestone(
                    "reader",
                    "open_session",
                    &[
                        (
                            "open_ms".to_string(),
                            crate::common::perf::round2(
                                open_started.elapsed().as_secs_f64() * 1000.0,
                            ),
                        ),
                        ("pages".to_string(), f64::from(opened.page_count)),
                    ],
                );
            }
            // 库里没有这部漫画的调整记录时，套用设置里的默认值并落库
            if opened.image_filters.is_empty() && !default_filters.is_empty() {
                if let Err(error) = inner
                    .manager
                    .set_filters(&opened.session_id, &default_filters)
                {
                    tracing::warn!(%error, "默认图像调整写入失败");
                }
            }
            let handle = match inner.manager.session(&opened.session_id) {
                Ok(handle) => handle,
                Err(error) => {
                    toast_async(&weak, crate::tr!("会话不可用：{}", error));
                    return;
                }
            };
            let mut layout = opened.layout;
            if let Some(mode) = mode {
                layout.mode = mode;
                if mode == ViewMode::Continuous {
                    layout.cover_single = false;
                }
                if let Err(error) = inner.manager.set_layout(&opened.session_id, layout) {
                    tracing::warn!(%error, "启动参数里的模式没写进库");
                }
            } else if let Some(mode) = preferred_mode {
                // 全局偏好优先于该书上次保存的模式（docs/06 READ-29）；
                // 「只对本书生效」固定过的书例外，用本书自己的模式。
                if !opened.book_overrides.pinned {
                    layout.mode = mode;
                }
            }
            // 方向 / 封面单独成页同样是全局偏好（docs/03 §7.1），对任何漫画生效；
            // 固定过的书用自己存的值（READ-29 附「只对本书生效」）。
            if opened.book_overrides.pinned {
                layout.direction = opened.layout.direction;
                layout.cover_single = opened.layout.cover_single;
            } else {
                layout.direction = preferred_direction;
                layout.cover_single = preferred_cover_single;
            }
            let (effective_crop_borders, effective_split_wide_pages) =
                if opened.book_overrides.pinned {
                    (
                        opened.book_overrides.crop_borders,
                        opened.book_overrides.split_wide_pages,
                    )
                } else {
                    (settings_crop_borders, settings_split_wide_pages)
                };
            // 连续 / 平铺都要逐页尺寸：连续算占位高度、平铺算每格的大小
            // （缺尺寸时平铺先用 1.4 兜底，拿到真实比例后整屏会再重排一次）。
            let sizes_started = Instant::now();
            // 逐页尺寸缓存（`docs/12` R11 第②步）：上次打开探测过就直接用，跳过逐页解码；
            // 连续 / 平铺需要尺寸算占位，没缓存时才探。
            let cached_sizes = opened.page_sizes.clone();
            let page_sizes = if !cached_sizes.is_empty() {
                cached_sizes
            } else if matches!(layout.mode, ViewMode::Continuous | ViewMode::Tile) {
                let sizes = inner
                    .manager
                    .page_sizes(&opened.session_id)
                    .unwrap_or_default();
                inner.manager.save_page_sizes(&opened.session_id, &sizes);
                sizes
            } else {
                Vec::new()
            };
            // 手动跨页标记（READ-05）：与启发式合并后才是这一本的宽页集合
            let wide_overrides = opened.wide_page_overrides.clone();
            // 探针：逐页尺寸探测（连续 / 平铺打开时的同步阶段，直接算进打开耗时）
            if crate::common::perf::enabled() {
                crate::common::perf::milestone(
                    "reader",
                    "page_sizes",
                    &[
                        (
                            "sizes_ms".to_string(),
                            crate::common::perf::round2(
                                sizes_started.elapsed().as_secs_f64() * 1000.0,
                            ),
                        ),
                        ("pages".to_string(), f64::from(opened.page_count)),
                    ],
                );
            }
            let has_prev = inner
                .manager
                .adjacent_path(&opened.session_id, QueueDirection::Previous)
                .ok()
                .flatten()
                .is_some();
            let next_path = inner
                .manager
                .adjacent_path(&opened.session_id, QueueDirection::Next)
                .ok()
                .flatten();
            let has_next = next_path.is_some();
            // 末尾提示用它显示「下一部：XXX」（READ-03；标题去扩展名，与队列标题一致）
            let next_title = next_path
                .as_deref()
                .map(comic_reader_core::queue_title)
                .unwrap_or_default();
            let subtitle = path
                .parent()
                .and_then(|parent| parent.file_name())
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let title = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| opened.title.clone());
            let filters_text = if opened.image_filters.is_empty() {
                default_filters.as_str()
            } else {
                opened.image_filters.as_str()
            };
            let filters = parse_filters(filters_text).unwrap_or(Filters::NONE);
            let rotation = rotation_from_degrees(opened.rotation);
            let hash =
                comic_reader_core::hash_from_key(&opened.key).unwrap_or_else(|| opened.key.clone());
            // 账本在 UI 线程切换：打开结果回投后由 `switch_reading_session` 结清上一部、
            // 开始计这一部（心跳定时器与它是仅有的两个写入方）。
            let session_hash = hash.clone();

            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                let mut current = Current {
                    id: opened.session_id.clone(),
                    hash,
                    page_count: opened.page_count,
                    handle,
                    layout,
                    filters,
                    rotation,
                    bookmarks: opened.bookmarks,
                    spreads: Vec::new(),
                    page_sizes: page_sizes.clone(),
                    wide_pages: crate::reader::wide_pages::detect_with_overrides(
                        &page_sizes,
                        &wide_overrides,
                    ),
                    wide_page_overrides: wide_overrides,
                    book_overrides: opened.book_overrides,
                    named_bookmarks: opened.named_bookmarks.clone(),
                    page_rotations: opened.page_rotation.clone(),
                };
                current.refresh_spreads();
                let spreads = current.spreads.clone();
                let initial_page_is_wide = current.wide_pages.contains(&opened.current_page);

                if let Ok(mut slot) = inner.state.lock() {
                    *slot = Some(current);
                }
                inner.generation.fetch_add(1, Ordering::SeqCst);
                clear_image_cache();
                inner.pages.clear_decode_cache();
                inner.pages.clear_inflight();
                // 新书第一屏不做翻页过渡（否则会从上一本的图淡入）
                if let Ok(mut last) = inner.last_applied_pages.lock() {
                    last.clear();
                }

                ui.set_has_comic(true);
                ui.set_title_text(SharedString::from(title.clone()));
                ui.set_subtitle_text(SharedString::from(subtitle));
                ui.set_page_count(opened.page_count as i32);
                ui.set_page_index(opened.current_page as i32);
                ui.set_current_page_is_wide(initial_page_is_wide);
                // 打开新书回到整页（跨页拆分的半页不跨漫画；READ-32 附）
                ui.set_page_half(0);
                ui.set_page_half_side(SharedString::default());
                ui.set_page_slider(opened.current_page as f32);
                ui.set_page_error(SharedString::default());
                ui.set_page_loading(true);
                ui.set_has_prev_comic(has_prev);
                ui.set_has_next_comic(has_next);
                ui.set_next_title(SharedString::from(next_title));
                ui.set_show_end_prompt(false);
                ui.set_mode_index(mode_index(layout.mode));
                ui.set_direction_index(direction_index(layout.direction));
                ui.set_cover_single(layout.cover_single);
                // 逐书固定显示设置（READ-29 附）：裁边 / 拆分宽页与面板开关都按这本书的值来
                ui.set_book_pinned(opened.book_overrides.pinned);
                ui.set_crop_borders(effective_crop_borders);
                ui.set_split_wide_pages(effective_split_wide_pages);
                if let Ok(mut spec) = inner.spec.lock() {
                    spec.crop_borders = effective_crop_borders;
                }
                // UI 的 rotation 表示「当前页的有效旋转」（逐页覆盖优先，READ-10）
                let current_rotation = opened
                    .page_rotation
                    .get(&opened.current_page)
                    .copied()
                    .unwrap_or(opened.rotation);
                ui.set_rotation(i32::from(current_rotation));
                ui.set_brightness(f32::from(filters.brightness));
                ui.set_contrast(f32::from(filters.contrast));
                ui.set_gamma(f32::from(filters.gamma));
                ui.set_bookmark1(opened.bookmarks[0]);
                ui.set_bookmark2(opened.bookmarks[1]);
                ui.set_bookmark3(opened.bookmarks[2]);
                ui.set_at_end(opened.current_page >= opened.page_count);
                ui.set_toast_text(SharedString::from(crate::tr!(
                    "{} · 共 {} 页{}",
                    title,
                    opened.page_count,
                    if spreads.is_empty() {
                        String::new()
                    } else {
                        crate::tr!(" · {} 屏", spreads.len())
                    },
                )));
                // 打开瞬间页面区还没走过一次布局（Flickable 的 init 回调要等布局阶段），
                // 先把窗口尺寸 / 像素比拉进渲染参数：否则第一张图按默认 900×700、1×
                // 渲染，随后又被真实视口的结果替换——用户看到的就是「漫画先小后大、
                // 先糊后清」（2026-09-30 反馈）。
                sync_viewport_from_window(&ui, &inner);
                push_pages_if_continuous(&ui, &inner, true);
                if ui.get_show_thumbs() {
                    push_thumbs_for(&ui, &inner);
                }
                if ui.get_show_outline() {
                    push_outline_for(&ui, &inner);
                }
                if ui.get_show_problems() {
                    push_problems(&ui, &inner);
                }
                if ui.get_mode_index() == mode_index(ViewMode::Tile) {
                    // 平铺：按当前页直接铺一屏（不然要等 250ms 的窗口尺寸看门狗，
                    // 而且会白渲染一张平铺模式根本不显示的整页图）
                    set_tile_start(&inner, ui.get_page_index().max(1) as u32);
                    push_tile_screen(&ui, &inner);
                } else {
                    render_current(&ui, &inner);
                }
                // 宽幅跨页（READ-05 / docs/12 R11 第①步）：单页/双页打开时逐页尺寸还没探测，
                // 后台补齐后按新的屏划分重排（探测只读文件头，命中缓存时几乎瞬时）
                Self::ensure_wide_pages_async(Arc::clone(&inner), weak.clone());
                // 阅读账本：这部漫画开始计时；上一部没落库的时间在这里结清并通知书库。
                switch_reading_session(&inner, session_hash);
                // 最近列表跟着刷新：「⌃⌘O 打开最近一部」与空状态浮层都用它，别让它们停在启动那一刻
                load_recents_async(Arc::clone(&inner), weak.clone());
            });
        });
    }

    /// 视口变化：记录逻辑尺寸与设备像素比（Retina 上按 2× 交付，低性能模式会压到 1×）。
    fn update_viewport(self: &Rc<Self>, continuous: bool, width: f32, height: f32, device: f32) {
        let changed = {
            let Ok(mut spec) = self.inner.spec.lock() else {
                return;
            };
            spec.scale = device.clamp(1.0, MAX_SCALE);
            if continuous {
                // 小于 8px 的变化不重渲染（窗口拖动会连续产生 resize 事件）
                let changed = (spec.continuous.0 - width).abs() > 8.0;
                spec.continuous = (width.max(32.0), height.max(32.0));
                changed
            } else {
                let changed =
                    (spec.viewport.0 - width).abs() > 8.0 || (spec.viewport.1 - height).abs() > 8.0;
                spec.viewport = (width.max(32.0), height.max(32.0));
                changed
            }
        };
        if !changed {
            return;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if self.current().is_none() {
            return;
        }
        if self
            .current()
            .map(|current| current.layout.mode == ViewMode::Tile)
            .unwrap_or(false)
        {
            // 平铺模式（READ-29）：窗口尺寸变了重排同一屏（内容随尺寸自动调整）。
            // 不清页面缓存：缓存键含格子的视口尺寸，旧尺寸的条目不会被误用，
            // 留着才能在「拉大又缩小」时直接命中，字节预算由 LRU 自己兜住。
            push_tile_screen(&ui, &self.inner);
            return;
        }
        if continuous {
            // 宽度变了：清掉缓存重建页模型，让可见页按新宽度重新渲染
            clear_image_cache();
            push_pages_if_continuous(&ui, &self.inner, true);
        } else {
            render_current(&ui, &self.inner);
        }
    }

    /// 打开跳页弹窗（G / 菜单 / 右键菜单都走这里）：显示后把焦点交给输入框。
    fn open_jump_dialog(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !ui.get_has_comic() {
            return;
        }
        ui.set_jump_text(SharedString::default());
        ui.set_show_jump_dialog(true);
        ui.invoke_focus_jump_input();
    }

    /// 关闭跳页弹窗并把焦点交回页面（否则裸键会被输入框吃掉，2026-10-03 用户反馈）。
    fn close_jump_dialog(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_show_jump_dialog(false);
        ui.set_jump_text(SharedString::default());
        ui.invoke_focus_keys();
    }

    /// 加密文件（PDF / 压缩包）：确认密码并用它重开（`docs/16` P0 T3 / `docs/04` §9）。
    fn confirm_password(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let password = ui.get_password_text().to_string();
        if password.trim().is_empty() {
            ui.set_password_status(slint::SharedString::from(crate::tr!("请输入密码")));
            return;
        }
        let pending = self
            .inner
            .pending_locked_open
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        let Some(mut request) = pending else { return };
        ui.set_show_password_dialog(false);
        ui.set_password_text(slint::SharedString::default());
        ui.set_password_status(slint::SharedString::default());
        request.password = Some(password);
        self.request_open(request);
    }

    /// 加密文件：取消解锁（不降级到系统程序——用户已经明确不要打开它）。
    fn cancel_password(self: &Rc<Self>) {
        if let Ok(mut slot) = self.inner.pending_locked_open.lock() {
            slot.take();
        }
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_show_password_dialog(false);
        ui.set_password_text(slint::SharedString::default());
        ui.set_password_status(slint::SharedString::default());
    }

    /// 确认跳页：页码非法只提示、不关窗；合法则跳转后关窗并交还焦点。
    fn confirm_jump(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let Ok(page) = ui.get_jump_text().trim().parse::<u32>() else {
            set_status_toast(&self.ui, crate::tr!("页码必须是整数").to_string());
            return;
        };
        if page == 0 {
            set_status_toast(&self.ui, crate::tr!("页码从 1 开始").to_string());
            return;
        }
        self.goto_page(page);
        self.close_jump_dialog();
    }

    /// 跳页弹窗里的「首页」：与跳转同级，等效裸键 Home。
    fn jump_to_first(self: &Rc<Self>) {
        self.goto_page(1);
        self.close_jump_dialog();
    }

    fn goto_page(self: &Rc<Self>, page: u32) {
        self.goto_page_with_half(page, 0);
    }

    /// 跳页 + 指定半页（跨页拆分：`step_page` 往前翻落在横向页的第二半时用；READ-32 附）。
    fn goto_page_with_half(self: &Rc<Self>, page: u32, half: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let page = page.clamp(1, current.page_count.max(1));
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_page_index(page as i32);
        ui.set_current_page_is_wide(current.wide_pages.contains(&page));
        self.set_page_half(half);
        ui.set_page_slider(page as f32);
        ui.set_at_end(page >= current.page_count);
        ui.set_rotation(i32::from(rotation_degrees(current.rotation_for(page))));
        if current.layout.mode == ViewMode::Continuous {
            let width = page_width(self.spec_state());
            let gap = self.continuous_gap();
            ui.set_continuous_scroll_y(-scroll_offset(&ui, page, width, gap));
            request_continuous_page(&ui, &self.inner, &current, page, true);
            mark_active_thumb(&ui, page);
        } else if current.layout.mode == ViewMode::Tile {
            // 平铺模式（READ-29）：把该页所在的「一屏」铺出来
            set_tile_start(
                &self.inner,
                tile_screen_start(&ui, &self.inner, &current, page),
            );
            push_tile_screen(&ui, &self.inner);
            mark_active_thumb(&ui, page);
        } else {
            mark_active_thumb(&ui, page);
            render_current(&ui, &self.inner);
        }
        // 读到书签页时给个短提示（READ-17；浮层与进度条上的标记点见 reader.slint）
        if let Some(slot) = current
            .bookmarks
            .iter()
            .position(|bookmark| *bookmark == page as i32)
        {
            set_status_toast(&self.ui, crate::tr!("书签 {}", slot + 1));
        }
        persist_progress_async(
            Arc::clone(&self.inner),
            current.id.clone(),
            current.hash.clone(),
            page,
        );
    }

    /// 阅读方向上的翻屏（`delta` 正 = 往后翻；RTL 下页码方向反转，见 `reader::nav`）。
    fn step_page(self: &Rc<Self>, delta: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        // 末尾横幅开着时再按「下一页」= 用户确认进下一部（READ-03）；其它按键先收起横幅
        let prompt_was_showing = ui.get_show_end_prompt();
        if prompt_was_showing {
            ui.set_show_end_prompt(false);
        }
        let page = ui.get_page_index().max(1) as u32;
        // 跨页拆分（READ-32 附）：单页模式 + 开关 + 横向页 → 先在页内翻半页
        match split::split_step(
            ui.get_split_wide_pages(),
            current.layout.mode == ViewMode::Single,
            current.wide_pages.contains(&page),
            ui.get_page_half(),
            delta,
        ) {
            split::SplitStep::Half(half) => {
                self.set_page_half(half);
                render_current(&ui, &self.inner);
                return;
            }
            split::SplitStep::WholePage => {}
        }
        let next = if current.layout.mode == ViewMode::Tile {
            // 平铺模式（READ-29）：一次翻一屏（一屏 = 上下两条带装下的所有页）
            let start = tile_screen_start(&ui, &self.inner, &current, page);
            let forward = delta
                * if current.layout.direction == ReadingDirection::RightToLeft {
                    -1
                } else {
                    1
                };
            if forward > 0 {
                let screen = tile_screen(&ui, &self.inner, &current, start);
                screen.range().map(|(_, last)| last + 1).unwrap_or(start)
            } else {
                tile_previous_screen_start(&ui, &self.inner, &current, start)
            }
        } else {
            step_target(
                &current.spreads,
                page,
                delta,
                nav_direction(current.layout.direction),
                current.layout.mode == ViewMode::Continuous,
                current.page_count,
            )
        };
        if next != page {
            // 往阅读方向「前」翻时落在横向页的第二半（回读自然）；其它情况回整页
            let landing_half = if delta < 0
                && ui.get_split_wide_pages()
                && current.layout.mode == ViewMode::Single
                && current.wide_pages.contains(&next)
            {
                2
            } else {
                0
            };
            self.goto_page_with_half(next, landing_half);
            return;
        }
        // 已是最后一屏、用户还在往后翻：第一次提示「下一部」，再按一次才真的切换（READ-03）
        if delta > 0 && ui.get_has_next_comic() && self.at_content_end(&ui, &current) {
            if prompt_was_showing {
                self.open_adjacent(1);
            } else {
                ui.set_show_end_prompt(true);
            }
        }
    }

    /// 是否已到「本卷末尾」：单页 / 双页 / 平铺看最后屏，连续模式还要看是否滚到底
    /// （否则在最后一页的中途按 → 会误弹「已到末尾」提示）。
    fn at_content_end(self: &Rc<Self>, ui: &ReaderWindow, current: &Current) -> bool {
        if current.layout.mode != ViewMode::Continuous {
            return true;
        }
        let content_height = self.auto_scroll_content_height(ui);
        let limit = -(content_height - ui.window().size().height as f32);
        ui.get_continuous_scroll_y() <= limit + 8.0
    }

    /// 用户显式切换阅读模式（工具栏 / 菜单 / 快捷键）：切换后记为全局偏好（`view.mode`）。
    fn set_mode_from_user(self: &Rc<Self>, index: i32) {
        self.set_mode(index);
        // 「只对本书生效」固定过的书：模式只写这本书（layout 已按书落库），不动全局偏好。
        if self
            .current()
            .is_some_and(|current| current.book_overrides.pinned)
        {
            return;
        }
        let name = format_view_mode(view_mode_for_index(index));
        let _ = self.update_setting(SettingKey::ViewMode, SettingValue::Text(name.to_string()));
    }

    /// 平铺里单击某一格（READ-29）：只把该格设为高亮当前页，不切模式、不重排这一屏；
    /// 双击由 `on_open_tile_page` 负责进单页。
    fn select_tile_page(self: &Rc<Self>, page: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let page = page.clamp(1, current.page_count.max(1) as i32);
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_page_index(page);
        ui.set_current_page_is_wide(current.wide_pages.contains(&(page as u32)));
    }

    fn set_mode(self: &Rc<Self>, index: i32) {
        let Some(mut current) = self.current() else {
            return;
        };
        let mode = view_mode_for_index(index);
        if current.layout.mode == mode {
            return;
        }
        current.layout.mode = mode;
        current.refresh_spreads();
        self.update_layout(&current);
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_mode_index(index);
        // 换模式回到整页（拆页只在单页模式里用；READ-32 附）
        self.set_page_half(0);
        ui.set_zoom(1.0);
        if let Ok(mut spec) = self.inner.spec.lock() {
            spec.zoom = 1.0;
        }
        // 放大镜（READ-20）只在单页 / 双页有意义：切走就关掉，别留下「开着但看不见」的状态
        if !matches!(mode, ViewMode::Single | ViewMode::Double) {
            self.update_magnifier(|spec| spec.on = false);
        }
        clear_image_cache();
        match mode {
            ViewMode::Continuous => {
                ui.set_tile_items(ModelRc::new(VecModel::from(Vec::<ReaderTileItem>::new())));
                ui.set_page_hint(SharedString::default());
                push_pages_if_continuous(&ui, &self.inner, false);
                let inner = Arc::clone(&self.inner);
                let weak = self.ui.clone();
                let session_id = current.id.clone();
                // 逐页尺寸要在后台探测（读每个文件头），完成后再刷新占位比例
                std::thread::spawn(move || {
                    let sizes = inner.manager.page_sizes(&session_id).unwrap_or_default();
                    // 探测结果落库（docs/12 R11 第②步）：下次打开直接复用，不再逐页解码
                    inner.manager.save_page_sizes(&session_id, &sizes);
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = weak.upgrade() else { return };
                        // 先把尺寸写回状态，**必须放掉锁**再刷新页模型：
                        // `push_pages_if_continuous` 自己会去拿同一把 `state` 锁，
                        // 持锁再调就是自死锁（2026-09-29 由 reader_flow 的自动滚动用例抓到）。
                        {
                            let Ok(mut slot) = inner.state.lock() else {
                                return;
                            };
                            let Some(stored) = slot.as_mut() else { return };
                            stored.page_sizes = sizes.clone();
                            stored.wide_pages = crate::reader::wide_pages::detect_with_overrides(
                                &stored.page_sizes,
                                &stored.wide_page_overrides,
                            );
                            let page = ui.get_page_index().max(1) as u32;
                            ui.set_current_page_is_wide(stored.wide_pages.contains(&page));
                        }
                        push_pages_if_continuous(&ui, &inner, true);
                    });
                });
            }
            ViewMode::Tile => {
                // 平铺总览（READ-29）：先清空连续模式的行模型，再按当前视口铺一屏
                ui.set_pages(ModelRc::new(VecModel::from(Vec::<ReaderPageItem>::new())));
                set_tile_start(&self.inner, ui.get_page_index().max(1) as u32);
                push_tile_screen(&ui, &self.inner);
            }
            _ => {
                ui.set_pages(ModelRc::new(VecModel::from(Vec::<ReaderPageItem>::new())));
                ui.set_tile_items(ModelRc::new(VecModel::from(Vec::<ReaderTileItem>::new())));
                ui.set_page_hint(SharedString::default());
                render_current(&ui, &self.inner);
                // 切到单页/双页：确保宽幅跨页判定就绪（双页按它排版）
                Self::ensure_wide_pages_async(Arc::clone(&self.inner), self.ui.clone());
            }
        }
    }

    /// 自动滚动（`docs/06` READ-21 / GAP：此前未做）。
    ///
    /// 只在**连续滚动**模式下有意义（单页/双页/平铺没有可滚的轴，切换模式会自动停）。
    /// 低性能模式下按规格禁用并提示（`docs/06` R5 的 `isAutoScrollAllowed`）。
    /// 平铺模式（READ-29）的窗口尺寸看门狗：每 250ms 比一次窗口逻辑尺寸，变了就重排。
    ///
    /// 为什么不用控件回调：平铺模式下没有 Flickable 去上报视口，而 `changed width/height`
    /// 只在控件真正参与布局时才发（无头测试里就不发）。直接问窗口最可靠。
    /// 阅读账本心跳（15s）：把这一段时间算进当前漫画，攒够一批交给后台线程落库。
    fn start_reading_clock(self: &Rc<Self>) {
        let inner = Arc::clone(&self.inner);
        self._reading_clock_watch.start(
            slint::TimerMode::Repeated,
            READING_CLOCK_TICK,
            move || {
                let now = now_millis();
                // 无痕阅读（READ-31）：时间照常推进，但不计入账本（攒下的也丢掉）
                if inner.incognito.load(Ordering::Relaxed) {
                    if let Ok(mut clock) = inner.reading_clock.lock() {
                        clock.discard_pending(now);
                    }
                    return;
                }
                let idle = now.saturating_sub(inner.last_activity_ms.load(Ordering::Relaxed));
                let batch = {
                    let Ok(mut clock) = inner.reading_clock.lock() else {
                        return;
                    };
                    clock.tick(now, idle)
                };
                if let Some((hash, seconds)) = batch {
                    flush_reading_seconds(Arc::clone(&inner), hash, seconds);
                }
            },
        );
    }

    /// 后台补齐逐页尺寸并判定宽幅跨页（READ-05 / `docs/12` R11 第①步）。
    ///
    /// 单页/双页打开时逐页尺寸还没探测过；拿到后重排当前屏（页码不变，只是「屏」的划分变了）。
    /// 连续模式每页一屏、不需要；已经探测过（`page_sizes` 非空）就直接返回。
    /// 注意：这里只收 `Arc<Inner>` + `Weak`（两者都是 `Send`），因为调用点常常在
    /// `invoke_from_event_loop` 的闭包里——那里不能带 `Rc<App>`。
    fn ensure_wide_pages_async(inner: Arc<Inner>, weak: slint::Weak<ReaderWindow>) {
        let Some((session_id, mode, has_sizes)) = inner
            .state
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .map(|current| {
                (
                    current.id.clone(),
                    current.layout.mode,
                    !current.page_sizes.is_empty(),
                )
            })
        else {
            return;
        };
        if has_sizes || mode == ViewMode::Continuous {
            return;
        }
        std::thread::spawn(move || {
            let sizes = inner.manager.page_sizes(&session_id).unwrap_or_default();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                let Ok(mut slot) = inner.state.lock() else {
                    return;
                };
                let Some(stored) = slot.as_mut() else { return };
                // 换了本书 / 尺寸已经补过：丢弃这次结果
                if stored.id != session_id || !stored.page_sizes.is_empty() {
                    return;
                }
                stored.page_sizes = sizes;
                // 探测结果落库（docs/12 R11 第②步）：下次打开直接复用，不再逐页解码
                inner
                    .manager
                    .save_page_sizes(&session_id, &stored.page_sizes);
                let wide = crate::reader::wide_pages::detect_with_overrides(
                    &stored.page_sizes,
                    &stored.wide_page_overrides,
                );
                let is_double = stored.layout.mode == ViewMode::Double;
                if wide == stored.wide_pages {
                    return;
                }
                stored.wide_pages = wide;
                stored.refresh_spreads();
                let wide_count = stored.wide_pages.len();
                let page = ui.get_page_index().max(1) as u32;
                let page_is_wide = stored.wide_pages.contains(&page);
                drop(slot);
                ui.set_current_page_is_wide(page_is_wide);
                if wide_count > 0 {
                    set_status_toast(
                        &weak,
                        crate::tr!("检测到 {} 张横向页，已单独成屏", wide_count),
                    );
                }
                if is_double {
                    // 屏划分变了：按新的展开页重渲染当前屏
                    render_current(&ui, &inner);
                }
            });
        });
    }

    fn set_fit(self: &Rc<Self>, index: i32) {
        {
            let Ok(mut spec) = self.inner.spec.lock() else {
                return;
            };
            spec.original = index == 3;
            spec.fit = match index {
                1 => FitMode::Width,
                2 => FitMode::Height,
                _ => FitMode::Contain,
            };
            spec.zoom = 1.0;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_fit_index(index);
        ui.set_zoom(1.0);
        clear_image_cache();
        render_current(&ui, &self.inner);
    }

    fn set_direction(self: &Rc<Self>, index: i32) {
        let Some(mut current) = self.current() else {
            return;
        };
        current.layout.direction = if index == 1 {
            ReadingDirection::RightToLeft
        } else {
            ReadingDirection::LeftToRight
        };
        self.update_layout(&current);
        // 方向是全局偏好：落盘后打开任何漫画都沿用（docs/03 §7.1）；
        // 「只对本书生效」固定过的书例外——只写这本书（layout 已按书落库）。
        if !current.book_overrides.pinned {
            let name = format_reading_direction(current.layout.direction);
            let _ = self.update_setting(
                SettingKey::ReadingDirection,
                SettingValue::Text(name.into()),
            );
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_direction_index(index);
        clear_image_cache();
        render_current(&ui, &self.inner);
    }

    fn set_cover_single(self: &Rc<Self>, value: bool) {
        let Some(mut current) = self.current() else {
            return;
        };
        current.layout.cover_single = value;
        current.refresh_spreads();
        self.update_layout(&current);
        // 封面单独成页是全局偏好；固定过的书只写这本书（READ-29 附「只对本书生效」）。
        if !current.book_overrides.pinned {
            let _ = self.update_setting(SettingKey::ShowCoverSingle, SettingValue::Flag(value));
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_cover_single(value);
        clear_image_cache();
        render_current(&ui, &self.inner);
    }

    fn update_layout(&self, current: &Current) {
        let layout = current.layout;
        let spreads = current.spreads.clone();
        if let Ok(mut slot) = self.inner.state.lock()
            && let Some(stored) = slot.as_mut()
        {
            stored.layout = layout;
            stored.spreads = spreads;
        }
        let manager = Arc::clone(&self.inner.manager);
        let id = current.id.clone();
        std::thread::spawn(move || {
            if let Err(error) = manager.set_layout(&id, layout) {
                tracing::warn!(%error, "布局写入失败");
            }
        });
    }

    fn step_zoom(self: &Rc<Self>, factor: f32) {
        let zoom = self.spec_state().zoom * factor;
        self.set_zoom(zoom);
    }

    fn set_zoom(self: &Rc<Self>, zoom: f32) {
        let zoom = zoom.clamp(0.25, 8.0);
        if let Ok(mut spec) = self.inner.spec.lock() {
            spec.zoom = zoom;
            spec.original = false;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_zoom(zoom);
        ui.set_fit_index(0);
        render_current(&ui, &self.inner);
    }

    /// R / ⇧R：顺时针 / 逆时针转 90°（逐页旋转覆盖仍是待办，这里整体旋转）。
    /// 旋转当前页（READ-10：**逐页**状态，`R` 右旋 90°、`⇧R` 左旋 90°）。
    ///
    /// 与 core 的规则一致：该页角度与整本默认相同就删掉覆盖，否则写这一页的覆盖值；
    /// 「应用到全部页」见 [`Self::apply_rotation_to_all_pages`]。
    fn rotate_by(self: &Rc<Self>, steps: i32) {
        let Some(mut current) = self.current() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let page = ui.get_page_index().max(1) as u32;
        let global_degrees = rotation_degrees(current.rotation);
        let next = (i32::from(rotation_degrees(current.rotation_for(page))) + steps * 90)
            .rem_euclid(360) as u16;
        if next == global_degrees {
            current.page_rotations.remove(&page);
        } else {
            current.page_rotations.insert(page, next);
        }
        if let Ok(mut slot) = self.inner.state.lock()
            && let Some(stored) = slot.as_mut()
        {
            stored.page_rotations = current.page_rotations.clone();
        }
        ui.set_rotation(i32::from(next));
        clear_image_cache();
        persist_rotation(
            Arc::clone(&self.inner),
            current.id.clone(),
            Some(page),
            next,
        );
        self.rerender();
    }

    /// 把当前页的旋转应用到整本（清空逐页覆盖），菜单「旋转：应用到全部页」。
    fn apply_rotation_to_all_pages(self: &Rc<Self>) {
        let Some(mut current) = self.current() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let page = ui.get_page_index().max(1) as u32;
        let degrees = rotation_degrees(current.rotation_for(page));
        current.rotation = rotation_from_degrees(degrees);
        current.page_rotations.clear();
        if let Ok(mut slot) = self.inner.state.lock()
            && let Some(stored) = slot.as_mut()
        {
            stored.rotation = current.rotation;
            stored.page_rotations.clear();
        }
        ui.set_rotation(i32::from(degrees));
        clear_image_cache();
        persist_rotation(Arc::clone(&self.inner), current.id.clone(), None, degrees);
        set_status_toast(&self.ui, rotation_applied_toast(degrees));
        self.rerender();
    }

    /// ⇧⌘O：打开文件夹——取自然序第一部漫画；没有漫画文件就按图片目录打开。
    fn open_folder(self: &Rc<Self>) {
        let dialog = rfd::FileDialog::new().set_title(crate::tr!("打开文件夹"));
        let Some(folder) = dialog.pick_folder() else {
            return;
        };
        match first_comic_in_folder(&folder) {
            Some(path) => self.open_path(path, None, None),
            None => self.open_path(folder, None, None),
        }
    }

    /// ⌃⌘O：打开最近一部（状态库里的最近记录）。
    /// 最近列表里的点击入口（GAP-P2-7）：缺失项只提示，不打开。
    /// 从最近列表移除一条：只删展示记录（进度/书签/账本保留），随后刷新列表。
    fn remove_recent_entry(self: &Rc<Self>, hash: String) {
        match self.inner.manager.remove_recent(&hash) {
            Ok(_) => self.load_recents(),
            Err(error) => {
                tracing::warn!(%error, hash, "从最近列表移除失败");
            }
        }
    }

    fn open_recent_entry(self: &Rc<Self>, path: String, missing: bool) {
        if !missing {
            self.open_path(PathBuf::from(path), None, None);
            return;
        }
        // 缺失（GAP-P2-7）：选一个新位置「重新定位」，进度按内容哈希继续复用
        let Some(new_path) = rfd::FileDialog::new()
            .set_title(crate::tr!("重新定位这本漫画"))
            .pick_file()
        else {
            toast_async(
                &self.ui,
                crate::tr!("这个文件已不在原位置；可以重新定位后再打开").to_string(),
            );
            return;
        };
        let new_path = new_path.to_string_lossy().to_string();
        match self.inner.manager.relocate_recent(&path, &new_path) {
            Ok(true) => {
                self.load_recents();
                toast_async(&self.ui, crate::tr!("已重新定位：{}", new_path));
            }
            Ok(false) => toast_async(&self.ui, crate::tr!("最近列表里找不到这条记录").to_string()),
            Err(error) => {
                toast_async(&self.ui, crate::tr!("重新定位失败：{}", error));
            }
        }
    }

    fn open_recent(self: &Rc<Self>) {
        // 读已经加载好的最近列表（每次打开后都会后台刷新），不在 UI 线程查状态库
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        match ui.get_recents().row_data(0) {
            Some(entry) if !entry.missing => {
                self.open_path(PathBuf::from(entry.path.to_string()), None, None);
            }
            Some(_) => set_status_toast(
                &self.ui,
                crate::tr!("这个文件已不在原位置；可以重新定位后再打开").to_string(),
            ),
            None => set_status_toast(&self.ui, crate::tr!("还没有打开过漫画").to_string()),
        }
    }

    /// D：单页 ⇄ 双页；连续滚动时切回双页。
    fn toggle_mode(self: &Rc<Self>) {
        let Some(current) = self.current() else {
            return;
        };
        let next = match current.layout.mode {
            ViewMode::Single => 1,
            ViewMode::Double => 0,
            // 连续 / 平铺都是「离开本模式」：回到双页
            ViewMode::Continuous | ViewMode::Tile => 1,
        };
        self.set_mode_from_user(next);
    }

    /// M：漫画模式（右到左）⇄ 左到右。
    fn toggle_direction(self: &Rc<Self>) {
        let Some(current) = self.current() else {
            return;
        };
        let next = if current.layout.direction == ReadingDirection::LeftToRight {
            1
        } else {
            0
        };
        self.set_direction(next);
    }

    /// ⌘?：快捷键帮助浮层。
    fn toggle_help(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_help(!ui.get_show_help());
        }
    }

    /// Esc：先关浮层，都没有打开时按设置 `escapeAction` 的默认值退出（docs/03 第 7.1 节）。
    fn escape(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            // 先关「导出页码范围」这类对话框（入口在菜单里，Esc 是唯一的键盘退路）
            if ui.get_show_bookmarks() {
                ui.set_show_bookmarks(false);
                return;
            }
            if ui.get_show_export() {
                ui.set_show_export(false);
                return;
            }
            if ui.get_show_help() {
                ui.set_show_help(false);
                return;
            }
            if ui.get_show_settings() {
                ui.set_show_settings(false);
                return;
            }
            if ui.get_show_thumbs() {
                ui.set_show_thumbs(false);
                return;
            }
        }
        self.close_window();
    }

    /// ⌘W：关闭窗口（退出前把进度立刻落库，避免丢掉 350ms 防抖窗口里的最后一次翻页）。
    /// 多窗口（`docs/17` #17）下只关这一扇；没有阅读器窗口了才退事件循环。
    fn close_window(self: &Rc<Self>) {
        self.shutdown();
        crate::reader::close_reader_window(&self.ui);
    }

    /// 退出前的收尾（⌘W、红色关闭按钮、⌘Q 都走这里）：进度 + 阅读账本一起落库。
    pub fn shutdown(self: &Rc<Self>) {
        self.flush_progress();
        self.flush_reading_clock();
    }

    /// 启动检查更新（`docs/03` §7.1 `updates.checkOnStart`）：只查 GitHub Releases 的最新
    /// tag，发现新版本给一条 toast；网络请求在后台线程（`run()` 在窗口显示后调用）。
    pub fn check_updates_on_start(self: &Rc<Self>) {
        let weak = self.ui.clone();
        crate::common::update_check::spawn_check_on_start(
            self.settings.borrow().value(),
            move |message| set_status_toast(&weak, message),
        );
    }

    /// 把没落库的阅读时长同步写掉：进程马上结束，不能再交给后台线程。
    fn flush_reading_clock(self: &Rc<Self>) {
        let pending = {
            let Ok(mut clock) = self.inner.reading_clock.lock() else {
                return;
            };
            clock.switch_to(None, now_millis())
        };
        let Some((hash, seconds)) = pending else {
            return;
        };
        // 无痕阅读（READ-31）：退出前也不补记（`switch_to` 已经把欠账交出来了，直接丢）
        if self.inner.incognito.load(Ordering::Relaxed) {
            tracing::debug!(seconds, "无痕阅读：退出前丢弃阅读时长");
            return;
        }
        if let Err(error) = self.inner.manager.add_reading_seconds(&hash, seconds) {
            tracing::warn!(%error, "退出前写入阅读时长失败");
            return;
        }
        let socket = comic_core::open_channel::library_progress_socket_path(&self.inner.data_root);
        if let Err(error) = comic_core::open_channel::send_progress_notice(&socket, &hash) {
            tracing::debug!(%error, "书库没在监听进度通知（正常）");
        }
    }

    fn flush_progress(self: &Rc<Self>) {
        let Some(current) = self.current() else {
            return;
        };
        // 无痕阅读（READ-31）：退出前不写进度、不发书库通知
        if self.inner.incognito.load(Ordering::Relaxed) {
            tracing::debug!("无痕阅读：退出前跳过进度写入");
            return;
        }
        let page = self
            .ui
            .upgrade()
            .map(|ui| ui.get_page_index().max(1) as u32)
            .unwrap_or(1);
        if let Err(error) = self.inner.manager.set_progress(&current.id, page, false) {
            tracing::warn!(%error, "退出前写入进度失败");
        }
        let socket = comic_core::open_channel::library_progress_socket_path(&self.inner.data_root);
        if let Err(error) = comic_core::open_channel::send_progress_notice(&socket, &current.hash) {
            tracing::debug!(%error, "书库没在监听进度通知（正常）");
        }
    }

    /// 把会话的问题清单刷到「文件问题」面板（READ-30）。
    fn refresh_problems(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            push_problems(&ui, &self.inner);
        }
    }

    /// 跳到问题页（面板里的「跳转」）。
    fn goto_problem(self: &Rc<Self>, page: i32) {
        self.goto_page(page.max(1) as u32);
    }

    /// 跳过问题页：登记 skipped（之后交付占位图、不再重试），并跳到下一可读页。
    fn skip_problem(self: &Rc<Self>, page: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let page = page.max(1) as u32;
        match self.inner.manager.skip_problem(&current.id, page) {
            Ok(next) => {
                self.refresh_problems();
                clear_image_cache();
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_toast_text(SharedString::from(crate::tr!("已跳过第 {} 页", page)));
                }
                match next {
                    Some(next) if current.layout.mode != ViewMode::Continuous => {
                        self.goto_page(next);
                    }
                    _ => self.rerender(),
                }
            }
            Err(error) => set_status_toast(&self.ui, crate::tr!("跳过失败：{}", error)),
        }
    }

    /// 把当前图像调整存成新漫画的默认值（设置 `imageFiltersDefault`）。
    fn save_filters_default(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let filters = Filters {
            brightness: ui.get_brightness().round() as i16,
            contrast: ui.get_contrast().round() as i16,
            gamma: ui.get_gamma().round() as i16,
        };
        let text = if filters.is_none() {
            String::new()
        } else {
            format_filters(&filters)
        };
        let toast = if text.is_empty() {
            crate::tr!("已清除默认图像调整").to_string()
        } else {
            crate::tr!("已存为默认图像调整：{}", text,)
        };
        if self.update_setting(SettingKey::ImageFiltersDefault, SettingValue::Text(text)) {
            ui.set_toast_text(SharedString::from(toast));
        }
    }

    fn set_bookmark(self: &Rc<Self>, slot: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let page = ui.get_page_index().max(1);
        let index = (slot.clamp(1, 3) - 1) as usize;
        // 再按一次同一个书签 = 清除
        let value = if current.bookmarks[index] == page {
            -1
        } else {
            page
        };
        self.set_bookmark_value(index, value);
    }

    fn goto_bookmark(self: &Rc<Self>, slot: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let index = (slot.clamp(1, 3) - 1) as usize;
        let page = current.bookmarks[index];
        let current_page = self.ui.upgrade().map(|ui| ui.get_page_index());
        // 空位 → 设置；就在当前页 → 清除；否则跳过去（单键循环，见 README）
        if page <= 0 || current_page == Some(page) {
            self.set_bookmark(slot);
        } else {
            self.goto_page(page as u32);
        }
    }

    /// 打开书签对话框（READ-17）：组织三格数据 + 按需取缩略图。
    fn open_bookmarks_dialog(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(current) = self.current() else {
            return;
        };
        ui.set_show_bookmarks(true);
        for slot in current.bookmarks {
            if slot > 0 && slot as u32 <= current.page_count {
                self.request_thumb(slot as u32);
            }
        }
        push_bookmarks_for(&ui, &self.inner);
        push_named_bookmarks_for(&ui, &self.inner);
    }

    /// 命名书签变更后的统一收尾：更新会话缓存 + 对话框模型（READ-17 扩展）。
    fn apply_named_bookmarks(&self, ui: &ReaderWindow, named: Vec<NamedBookmark>) {
        if let Ok(mut slot) = self.inner.state.lock()
            && let Some(stored) = slot.as_mut()
        {
            stored.named_bookmarks = named;
        }
        push_named_bookmarks_for(ui, &self.inner);
    }

    /// 加一条命名书签（READ-17 扩展）：页 = 当前页，名字取对话框输入框。
    fn add_named_bookmark(self: &Rc<Self>, name: SharedString) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(current) = self.current() else {
            return;
        };
        let page = ui.get_page_index().max(1) as u32;
        match self
            .inner
            .manager
            .add_named_bookmark(&current.id, page, &name)
        {
            Ok(named) => {
                let trimmed = name.trim().to_string();
                ui.set_named_bookmark_text(SharedString::default());
                ui.set_named_bookmark_rename(-1);
                self.apply_named_bookmarks(&ui, named);
                set_status_toast(
                    &self.ui,
                    crate::tr!("已加命名书签：第 {} 页 · {}", page, trimmed),
                );
            }
            Err(error) => {
                set_status_toast(&self.ui, crate::tr!("加命名书签失败：{}", error));
            }
        }
    }

    /// 保存命名书签的改名（READ-17 扩展）。
    fn save_named_bookmark(self: &Rc<Self>, index: i32, name: SharedString) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(current) = self.current() else {
            return;
        };
        let index = index.max(0) as usize;
        match self
            .inner
            .manager
            .rename_named_bookmark(&current.id, index, &name)
        {
            Ok(named) => {
                ui.set_named_bookmark_text(SharedString::default());
                ui.set_named_bookmark_rename(-1);
                self.apply_named_bookmarks(&ui, named);
                set_status_toast(&self.ui, crate::tr!("已改名").to_string());
            }
            Err(error) => {
                set_status_toast(&self.ui, crate::tr!("改名失败：{}", error));
            }
        }
    }

    /// 进入 / 取消命名书签的改名状态（READ-17 扩展）。
    fn begin_named_bookmark_rename(self: &Rc<Self>, index: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(current) = self.current() else {
            return;
        };
        let Some(bookmark) = current.named_bookmarks.get(index.max(0) as usize) else {
            return;
        };
        ui.set_named_bookmark_text(SharedString::from(bookmark.name.clone()));
        ui.set_named_bookmark_rename(index.max(0));
    }

    fn cancel_named_bookmark_rename(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_named_bookmark_text(SharedString::default());
        ui.set_named_bookmark_rename(-1);
    }

    /// 跳到某条命名书签（READ-17 扩展）：关掉对话框再跳，和格位书签同一条路径。
    fn jump_named_bookmark(self: &Rc<Self>, index: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let Some(bookmark) = current.named_bookmarks.get(index.max(0) as usize) else {
            return;
        };
        let page = bookmark.page;
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_bookmarks(false);
        }
        self.goto_page_with_half(page, 0);
    }

    /// 删掉某条命名书签（READ-17 扩展）。
    fn delete_named_bookmark(self: &Rc<Self>, index: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(current) = self.current() else {
            return;
        };
        let index = index.max(0) as usize;
        match self.inner.manager.remove_named_bookmark(&current.id, index) {
            Ok(named) => {
                if ui.get_named_bookmark_rename() == index as i32 {
                    ui.set_named_bookmark_text(SharedString::default());
                    ui.set_named_bookmark_rename(-1);
                }
                self.apply_named_bookmarks(&ui, named);
                set_status_toast(&self.ui, crate::tr!("已删除命名书签").to_string());
            }
            Err(error) => {
                set_status_toast(&self.ui, crate::tr!("删除失败：{}", error));
            }
        }
    }

    /// 显式清除一格书签（对话框的「清除」；与 `set_bookmark` 的「同页再按 = 清除」互补）。
    fn clear_bookmark(self: &Rc<Self>, slot: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let index = (slot.clamp(1, 3) - 1) as usize;
        if current.bookmarks[index] <= 0 {
            return;
        }
        self.set_bookmark_value(index, -1);
    }

    /// 把某一格书签写成 `value`（-1 = 清除）并落库；`set_bookmark` 与 `clear_bookmark` 共用。
    fn set_bookmark_value(self: &Rc<Self>, index: usize, value: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Ok(mut slot) = self.inner.state.lock()
            && let Some(stored) = slot.as_mut()
        {
            stored.bookmarks[index] = value;
        }
        match index {
            0 => ui.set_bookmark1(value),
            1 => ui.set_bookmark2(value),
            _ => ui.set_bookmark3(value),
        }
        ui.set_toast_text(SharedString::from(if value > 0 {
            crate::tr!("已设置书签 {} → 第 {} 页", index + 1, value,)
        } else {
            crate::tr!("已清除书签 {}", index + 1)
        }));
        if ui.get_show_bookmarks() {
            push_bookmarks_for(&ui, &self.inner);
        }
        let manager = Arc::clone(&self.inner.manager);
        let id = current.id.clone();
        std::thread::spawn(move || {
            let page = (value > 0).then_some(value as u32);
            if let Err(error) = manager.set_bookmark(&id, index, page) {
                tracing::warn!(%error, "书签写入失败");
            }
        });
    }

    fn open_adjacent(self: &Rc<Self>, direction: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let queue_direction = if direction < 0 {
            QueueDirection::Previous
        } else {
            QueueDirection::Next
        };
        match self
            .inner
            .manager
            .adjacent_path(&current.id, queue_direction)
        {
            Ok(Some(path)) => self.open_path(path, None, None),
            Ok(None) => {
                set_status_toast(&self.ui, crate::tr!("这个方向没有相邻的漫画").to_string())
            }
            Err(error) => set_status_toast(&self.ui, crate::tr!("切换失败：{}", error)),
        }
    }

    fn request_continuous_page(self: &Rc<Self>, page: u32) {
        let Some(current) = self.current() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        request_continuous_page(&ui, &self.inner, &current, page, false);
    }

    /// 缩略图流开关（工具栏 / 菜单 / 裸键共用同一条路）。
    fn toggle_thumbs(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let show = !ui.get_show_thumbs();
        ui.set_show_thumbs(show);
        if show {
            // 右侧浮层互斥：同一时刻只开一个（缩略图 / 目录 / 调整 / 文件问题）
            ui.set_show_outline(false);
            ui.set_show_settings(false);
            ui.set_show_problems(false);
            self.push_thumbs(&ui);
        }
    }

    /// 无痕阅读开关（`docs/06` READ-31）：本次会话不写进度 / 时长 / 已读 / 最近与打开次数。
    ///
    /// 打开时先把「开启之前」攒下的阅读时长交出去（那段时间是真实阅读），之后的心跳全部丢弃；
    /// 书签 / 旋转 / 图像调整 / 版式这些**显式**操作照常落库（见 `docs/06` READ-31 的口径）。
    pub(super) fn toggle_incognito(self: &Rc<Self>) {
        let next = !self.inner.incognito.load(Ordering::Relaxed);
        if next {
            // 开启前攒下的时长（不到一批的欠账）先落库，别把真实阅读吞掉
            let current_hash = self.current().map(|current| current.hash.clone());
            let pending = self
                .inner
                .reading_clock
                .lock()
                .ok()
                .and_then(|mut clock| clock.switch_to(current_hash, now_millis()));
            if let Some((hash, seconds)) = pending {
                clock::flush_reading_seconds(Arc::clone(&self.inner), hash, seconds);
            }
        }
        self.inner.incognito.store(next, Ordering::Relaxed);
        self.inner.manager.set_incognito(next);
        tracing::info!(enabled = next, "无痕阅读已切换");
        if let Some(ui) = self.ui.upgrade() {
            ui.set_incognito(next);
        }
        set_status_toast(
            &self.ui,
            if next {
                crate::tr!("无痕阅读：开（本次不记进度 / 时长 / 最近）")
            } else {
                crate::tr!("无痕阅读：关（继续正常记录）")
            },
        );
    }

    /// 标记 / 取消当前页的跨页（`docs/06` READ-05 手动标记）。
    ///
    /// 点一下按当前有效状态取反：不在集合里 → 手动标记为跨页；在集合里 → 记一条「不跨页」
    /// 覆盖（即使启发式判成宽页）。标记写阅读状态库（跟内容哈希走），书库对账进 `page_index`
    /// 并写回 ComicInfo `<Pages>`；菜单勾选态 = 当前页是否在合并后的宽页集合里。
    pub(super) fn toggle_wide_page(self: &Rc<Self>) {
        let Some(mut current) = self.current() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let page = (ui.get_page_index().max(1) as u32).clamp(1, current.page_count.max(1));
        let value = !current.wide_pages.contains(&page);
        if let Err(error) =
            self.inner
                .manager
                .set_wide_page_override(&current.id, page, Some(value))
        {
            tracing::warn!(%error, page, "跨页标记没写进状态库");
            return;
        }
        current.wide_page_overrides.insert(page, value);
        current.wide_pages = crate::reader::wide_pages::detect_with_overrides(
            &current.page_sizes,
            &current.wide_page_overrides,
        );
        current.refresh_spreads();
        ui.set_current_page_is_wide(value);
        if let Ok(mut slot) = self.inner.state.lock() {
            *slot = Some(current);
        }
        tracing::info!(page, is_wide = value, "手动跨页标记已切换");
        toast_async(
            &self.ui,
            if value {
                crate::tr!("第 {} 页已标记为跨页（独占一屏）", page)
            } else {
                crate::tr!("第 {} 页已取消跨页标记", page)
            },
        );
        // 双页模式的屏划分可能变了：按新的展开页重渲染当前屏
        render_current(&ui, &self.inner);
    }

    fn request_thumb(self: &Rc<Self>, page: u32) {
        let Some(current) = self.current() else {
            return;
        };
        let generation = self.inner.generation.load(Ordering::SeqCst);
        if cached_thumb(generation, page).is_some() {
            return;
        }
        let (thumb_width, thumb_scale) = {
            let settings = self.settings.borrow();
            let value = settings.value();
            let width = if value.thumbnail_flow_preset == "overlapped" {
                THUMB_WIDTH_OVERLAPPED
            } else {
                THUMB_WIDTH
            };
            // 软件渲染开关（READ-13）：关掉 Retina 超采样，缩略图更快更省内存
            let scale = if value.thumbnail_flow_software {
                1.0
            } else {
                MAX_SCALE
            };
            (width, scale)
        };
        let spec = RenderSpec {
            viewport: (thumb_width, thumb_width * 1.5),
            scale: thumb_scale,
            fit: FitMode::Width,
            zoom: 1.0,
            original: false,
            filters: current.filters,
            rotations: [current.rotation_for(page), Rotation::None],
            direction: current.layout.direction,
            // 缩略图小、数量多，双线性足够且更快
            algorithm: ResizeAlgorithm::Bilinear,
            low_performance: false,
            crop_borders: false,
            region: None,
        };
        let key = RenderKey::new(
            generation,
            &current.id,
            &current.hash,
            &[page],
            &spec,
            true,
            1,
        );
        self.inner.pages.submit(Job {
            key,
            session: Arc::clone(&current.handle),
            pages: vec![page],
            spec,
            continuous: true,
            // 连续模式的按需请求：这是当前屏要显示的，不算预取
            prefetch: false,
            request_id: 0,
        });
    }

    fn push_thumbs(self: &Rc<Self>, ui: &ReaderWindow) {
        push_thumbs_for(ui, &self.inner);
    }

    fn rerender(self: &Rc<Self>) {
        clear_image_cache();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let continuous = self
            .current()
            .map(|current| current.layout.mode == ViewMode::Continuous)
            .unwrap_or(false);
        if continuous {
            push_pages_if_continuous(&ui, &self.inner, true);
        } else {
            render_current(&ui, &self.inner);
        }
    }
}

/// 逐页「高 / 宽」；尺寸缺失时按 1.4 兜底（与连续模式的占位比例一致）。
fn page_ratio(page_sizes: &[Option<(u32, u32)>], page: u32) -> f32 {
    page_sizes
        .get(page.saturating_sub(1) as usize)
        .and_then(|size| *size)
        .map(|(width, height)| {
            if width == 0 {
                1.4
            } else {
                height as f32 / width as f32
            }
        })
        .filter(|ratio| ratio.is_finite() && *ratio > 0.05)
        .unwrap_or(1.4)
}

/// 窗口的逻辑尺寸（物理尺寸 ÷ 缩放因子）。
fn logical_window_size(ui: &ReaderWindow) -> (f32, f32) {
    let window = ui.window();
    let scale = f64::from(window.scale_factor()).max(1.0) as f32;
    let size = window.size();
    (size.width as f32 / scale, size.height as f32 / scale)
}

/// 把窗口当前逻辑尺寸与设备像素比写进渲染参数。
///
/// 单页 / 双页 / 连续的页面区 = 窗口扣掉上下 bar（见 `sync_bars_inset`）；
/// 打开漫画时页面区还没上报过视口（Flickable 的 `init` 要等布局阶段），先同步一次
/// 才能让第一张交付图就是最终尺寸，而不是默认值。
fn sync_viewport_from_window(ui: &ReaderWindow, inner: &Arc<Inner>) {
    sync_bars_inset(ui);
    let (width, window_height) = logical_window_size(ui);
    // 页面区不是整窗：扣掉常显的顶栏 / 底栏（全屏时两者都是 0）
    let height = (window_height - ui.get_page_inset_top() - ui.get_page_inset_bottom()).max(32.0);
    if width < 32.0 || height < 32.0 {
        return;
    }
    let scale = ui.window().scale_factor().clamp(1.0, MAX_SCALE);
    if let Ok(mut spec) = inner.spec.lock() {
        spec.scale = scale;
        spec.viewport = (width, height);
        spec.continuous = (width, height);
    }
}

/// 连续模式下一页的宽度（页面区宽度去掉左右留白）。
fn page_width(spec: SpecState) -> f32 {
    (spec.continuous.0 - CONTINUOUS_PADDING).max(64.0)
}

/// 连续模式下滚到第 `page` 页需要的偏移（正值，写进 content-y 时取负）。
fn scroll_offset(ui: &ReaderWindow, page: u32, width: f32, gap: f32) -> f32 {
    let model = ui.get_pages();
    let mut offset = 0.0f32;
    for index in 0..(page.saturating_sub(1) as usize) {
        let Some(item) = model.row_data(index) else {
            break;
        };
        let ratio = if item.ratio > 0.01 { item.ratio } else { 1.4 };
        offset += width * ratio + CONTINUOUS_ROW_INSET_Y + gap;
    }
    offset
}

fn mode_index(mode: ViewMode) -> i32 {
    match mode {
        ViewMode::Single => 0,
        ViewMode::Double => 1,
        ViewMode::Continuous => 2,
        ViewMode::Tile => 3,
    }
}

/// 工具栏 / 菜单传来的模式下标 → [`ViewMode`]（[`mode_index`] 的逆映射）。
fn view_mode_for_index(index: i32) -> ViewMode {
    match index {
        0 => ViewMode::Single,
        2 => ViewMode::Continuous,
        3 => ViewMode::Tile,
        _ => ViewMode::Double,
    }
}

/// `ReadingDirection` → 导航用的方向枚举。
fn nav_direction(direction: ReadingDirection) -> NavDirection {
    match direction {
        ReadingDirection::LeftToRight => NavDirection::LeftToRight,
        ReadingDirection::RightToLeft => NavDirection::RightToLeft,
    }
}

/// 文件夹里自然序的第一部漫画（⇧⌘O 用；与阅读队列同一套自然序与扩展名过滤）。
fn first_comic_in_folder(folder: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(folder).ok()?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_supported_comic(path))
        .collect();
    comic_archive::natural_sort_by(&mut files, |path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    });
    files.into_iter().next()
}

fn is_supported_comic(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    let dotted = format!(".{}", extension.to_lowercase());
    comic_archive::supported_file_extensions().contains(&dotted.as_str())
}

fn direction_index(direction: ReadingDirection) -> i32 {
    match direction {
        ReadingDirection::LeftToRight => 0,
        ReadingDirection::RightToLeft => 1,
    }
}

fn rotation_degrees(rotation: Rotation) -> u16 {
    match rotation {
        Rotation::None => 0,
        Rotation::Cw90 => 90,
        Rotation::Cw180 => 180,
        Rotation::Cw270 => 270,
    }
}

fn rotation_from_degrees(degrees: u16) -> Rotation {
    match degrees % 360 {
        90 => Rotation::Cw90,
        180 => Rotation::Cw180,
        270 => Rotation::Cw270,
        _ => Rotation::None,
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    /// 应用全部页的提示文案（界面时序不稳时，这条单测保证文案本身是对的）。
    #[test]
    fn rotation_toast_names_the_action_and_angle() {
        let toast = super::rotation_applied_toast(90);
        assert!(toast.contains("应用到全部页"), "{toast}");
        assert!(toast.contains("90"), "{toast}");
    }
}
