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
    ExportFormat, ExportJob, ExportNaming, ExportRequest, LayoutOptions, OverwritePolicy,
    ProblemKind, QueueDirection, ReaderSession, ReadingDirection, SessionManager, ViewMode,
    spread_index, spreads_with_wide_pages,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, SharedString, VecModel};

use crate::common::{self as util, ByteLruCache};
use crate::reader::disk_cache::DiskPageCache;
use crate::reader::nav::{NavDirection, step_target};
use crate::reader::pages::{Job, MAX_SCALE, PageService, RenderKey, RenderSpec, RenderedPixels};
use crate::settings::{
    SettingKey, SettingValue, Settings, format_filters, format_reading_direction, format_view_mode,
    parse_filters, parse_hex_color, parse_reading_direction, parse_view_mode,
};
use crate::{
    ReaderBookmarkItem, ReaderPageItem, ReaderProblemItem, ReaderRecentItem, ReaderThumbItem,
    ReaderTileItem, ReaderWindow,
};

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
/// 渲染工作线程数。
const PAGE_WORKERS: usize = 3;
/// 连续滚动的设备像素比上限（一屏多页，2× 的目标太大）。
const CONTINUOUS_MAX_SCALE: f32 = 1.5;
/// 启动恢复全屏的最长等待（毫秒）：等原生窗口映射出来（尺寸从 preferred 变成工作区）。
/// 超时就按当前状态请求一次，避免慢机器上永远不恢复。
const FULLSCREEN_RESTORE_TIMEOUT_MS: u32 = 1200;
/// 平铺模式相邻屏预取的总页数上限（约 4 屏；格子小，代价可控）。
const TILE_PREFETCH_MAX_PAGES: usize = 48;
/// 阅读账本：结算心跳（秒）。
const READING_CLOCK_TICK: Duration = Duration::from_secs(15);
/// 阅读账本：这么长时间没有任何活动（翻页 / 键鼠）就不再把间隔算成阅读。
///
/// 15 分钟（2026-10-02 调整，原 5 分钟）：慢读一页文字量大的页面常常超过 5 分钟，
/// 原来的窗口会把这段真实阅读截掉；放宽到 15 分钟后「挂着去干别的」最多多算 15 分钟，
/// 两次误判的代价不对等。要再调就改这一个常量。
const READING_IDLE_CUTOFF_MS: u64 = 15 * 60 * 1000;
/// 阅读账本：攒够这么多秒就落库一次（崩掉最多丢这么多）。
const READING_FLUSH_SECONDS: i64 = 60;

/// 阅读时长账本（`docs/03` 第 6 节）：谁在计、攒了多少、上次结算在什么时候。
///
/// 语义（2026-10-01 用户要求「记录每本漫画的总浏览时长、次数」）：打开一部漫画就从它
/// 开始计时，每 [`READING_CLOCK_TICK`] 结算一次，**只有「最近有活动」的那段间隔**算进
/// 阅读时长——离开电脑或睡着时不会把一整夜算成阅读。次数由会话层在打开时 +1。
struct ReadingClock {
    /// 正在记账的漫画内容哈希；`None` = 当前没有打开的漫画。
    hash: Option<String>,
    /// 已结算但还没落库的秒数。
    pending_seconds: i64,
    /// 上次结算的 Unix 毫秒。
    last_tick_ms: u64,
}

impl ReadingClock {
    fn new(now_ms: u64) -> Self {
        Self {
            hash: None,
            pending_seconds: 0,
            last_tick_ms: now_ms,
        }
    }

    /// 结算到 `now_ms`：攒够一批时返回 `(hash, 秒数)` 交调用方落库。
    fn tick(&mut self, now_ms: u64, idle_ms: u64) -> Option<(String, i64)> {
        let elapsed_ms = now_ms.saturating_sub(self.last_tick_ms);
        self.last_tick_ms = now_ms;
        let hash = self.hash.clone()?;
        if elapsed_ms > 0 && idle_ms <= READING_IDLE_CUTOFF_MS {
            self.pending_seconds += (elapsed_ms / 1000) as i64;
        }
        if self.pending_seconds < READING_FLUSH_SECONDS {
            return None;
        }
        Some((hash, std::mem::take(&mut self.pending_seconds)))
    }

    /// 换一部漫画（`None` = 关掉漫画 / 退出）：把欠账交出来落库。
    fn switch_to(&mut self, hash: Option<String>, now_ms: u64) -> Option<(String, i64)> {
        self.last_tick_ms = now_ms;
        let flushed = match (self.hash.take(), std::mem::take(&mut self.pending_seconds)) {
            (Some(previous), seconds) if seconds > 0 => Some((previous, seconds)),
            _ => None,
        };
        self.hash = hash;
        flushed
    }
}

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
    page_sizes: Vec<Option<(u32, u32)>>,
    /// 宽幅跨页页码（升序，1 起）：这些页在双页模式里独占一屏（READ-05 / R11 第①步）
    wide_pages: Vec<u32>,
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
}

/// 记一次「有活动」：只重置空闲倒计时（显隐由状态机与 `⌘⇧T` 决定，见 `reader::toolbar`）。
fn note_activity(inner: &Arc<Inner>, _ui: &ReaderWindow) {
    inner
        .last_activity_ms
        .store(now_millis(), Ordering::Relaxed);
}

struct Inner {
    manager: Arc<SessionManager>,
    data_root: PathBuf,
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
    /// 平铺模式（READ-29）当前屏的起始页：窗口尺寸变化时按它重排
    tile_start: Mutex<u32>,
    /// 放大镜（READ-20）：规格（唯一写入方是 `App` 的放大镜方法）与最近一次专属渲染的键
    /// （回投时拿它丢过期结果：翻页 / 改倍数后旧图不能盖上来）。
    magnifier: Mutex<MagnifierSpec>,
    magnifier_key: Mutex<Option<RenderKey>>,
}

/// 应用句柄（UI 线程持有）。
pub struct App {
    ui: slint::Weak<ReaderWindow>,
    inner: Arc<Inner>,
    /// 设置只在 UI 线程读写（`App` 是 `Rc`）。
    settings: RefCell<Settings>,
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
}

impl App {
    pub fn new(
        ui: &ReaderWindow,
        manager: Arc<SessionManager>,
        data_root: PathBuf,
        cache_root: PathBuf,
        settings: Settings,
    ) -> Rc<Self> {
        // 磁盘交付缓存（GAP-P0-4）：POC 存未编码 RGBA，目录见 disk_cache 模块头
        let disk_cache = {
            let capacity_mb = settings.value().page_cache_mb;
            // 交付的是未编码 RGBA（与历史版本编码格式不同，见 disk_cache 模块头）
            let cache_dir = cache_root.join("reader").join("rgba");
            match DiskPageCache::open(
                &cache_dir.join("page-cache.db"),
                &cache_dir.join("pages"),
                u64::from(capacity_mb) * 1024 * 1024,
            ) {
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

        let inner = Arc::new(Inner {
            manager,
            data_root,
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
            tile_start: Mutex::new(1),
            magnifier: Mutex::new(MagnifierSpec::default()),
            magnifier_key: Mutex::new(None),
        });
        let _ = inner_slot.set(Arc::clone(&inner));

        let app = Rc::new(Self {
            ui: ui.as_weak(),
            inner,
            settings: RefCell::new(settings),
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
        });
        app.wire(ui);
        app.apply_settings();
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
        if let Ok(mut spec) = self.inner.spec.lock() {
            spec.algorithm = algorithm;
            spec.low_performance = low_performance;
            spec.prefetch_pages = prefetch_pages;
        }
        set_cache_budget_mb(budget_mb);
        if let Some(cache) = self.inner.disk_cache.as_ref() {
            cache.set_capacity_bytes(u64::from(page_cache_mb) * 1024 * 1024);
        }
        tracing::info!(
            ?algorithm,
            low_performance,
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
        let (path, start_page, mode) = parse_arguments();
        if let Some(path) = path {
            tracing::info!(path = %path.display(), "从命令行打开漫画");
            self.open_path(path, start_page, mode);
        } else {
            self.load_recents();
        }
    }

    /// 外部投递进来的路径（单实例转发 docs/12 P2-2 / Finder 打开 P2-3）：在 UI 线程切到这本漫画。
    pub fn open_external_path(self: &Rc<Self>, path: PathBuf) {
        tracing::info!(path = %path.display(), "外部打开：切换到这本漫画");
        self.open_path(path, None, None);
    }

    /// 保存当前页（READ-22「保存当前页」）：另存为原始分辨率的 JPG。
    pub fn save_current_page(self: &Rc<Self>) {
        let Some((session_id, page, title)) = self.current_export_target() else {
            toast_async(&self.ui, crate::tr!("还没有打开的漫画").to_string());
            return;
        };
        let default_name = crate::tr!(
            "{} 第 {} 页.jpg",
            title.trim_end_matches(".cbz").trim_end_matches(".zip"),
            page,
        );
        let Some(path) = rfd::FileDialog::new()
            .set_title(crate::tr!("保存当前页"))
            .set_file_name(&default_name)
            .add_filter(crate::tr!("JPEG 图片"), &["jpg", "jpeg"])
            .save_file()
        else {
            return;
        };
        let dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or(default_name);
        self.run_export(
            session_id,
            ExportRequest {
                range: page.to_string(),
                dir,
                format: ExportFormat::Jpeg,
                quality: 88,
                apply_filters: true,
                naming: ExportNaming::Exact { file_name },
                overwrite: OverwritePolicy::Overwrite,
            },
            &crate::tr!("保存当前页"),
        );
    }

    /// 导出全部页（READ-22「导出页码范围…」的可选目录版）：命名 = 书名 + 三位页码。
    pub fn export_all_pages(self: &Rc<Self>) {
        let Some((session_id, _page, title)) = self.current_export_target() else {
            toast_async(&self.ui, crate::tr!("还没有打开的漫画").to_string());
            return;
        };
        let Some(dir) = rfd::FileDialog::new()
            .set_title(crate::tr!("导出到目录"))
            .pick_folder()
        else {
            return;
        };
        let prefix = title
            .trim_end_matches(".cbz")
            .trim_end_matches(".zip")
            .to_string();
        let request = ExportRequest {
            range: String::new(), // 空串 = 全部页
            dir,
            format: ExportFormat::Jpeg,
            quality: 88,
            apply_filters: true,
            naming: ExportNaming::Pattern { prefix },
            overwrite: OverwritePolicy::Overwrite,
        };
        self.export_after_conflict_check(session_id, request, &crate::tr!("导出全部页"));
    }

    /// 打开「导出页码范围」对话框（READ-22）：范围留空 = 全部页。
    fn open_export_dialog(self: &Rc<Self>) {
        let Some((_session_id, _page, _title)) = self.current_export_target() else {
            toast_async(&self.ui, crate::tr!("还没有打开的漫画").to_string());
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_export_range(SharedString::default());
        ui.set_export_format(0);
        ui.set_export_apply_filters(true);
        ui.set_show_export(true);
        self.validate_export_range("", self.current_page_count().max(1));
    }

    /// 校验范围表达式并把结果写进对话框（hint / 能否导出）。
    fn validate_export_range(self: &Rc<Self>, text: &str, page_count: u32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let page_count = page_count.max(1);
        if text.trim().is_empty() {
            ui.set_export_hint(SharedString::from(crate::tr!(
                "将导出全部 {} 页",
                page_count
            )));
            ui.set_export_hint_error(false);
            ui.set_export_can_confirm(true);
            return;
        }
        match comic_reader_core::parse_range(text, page_count) {
            Ok(pages) => {
                ui.set_export_hint(SharedString::from(crate::tr!(
                    "将导出 {} 页（第 {} 页起）",
                    pages.len(),
                    pages.first().copied().unwrap_or(1)
                )));
                ui.set_export_hint_error(false);
                ui.set_export_can_confirm(!pages.is_empty());
            }
            Err(error) => {
                ui.set_export_hint(SharedString::from(crate::tr!("{}", error)));
                ui.set_export_hint_error(true);
                ui.set_export_can_confirm(false);
            }
        }
    }

    /// 确认导出：选目录 → 组装请求 → 同名预检 → 后台导出。
    fn confirm_export(self: &Rc<Self>) {
        let Some((session_id, _page, title)) = self.current_export_target() else {
            return;
        };
        let page_count = self.current_page_count().max(1);
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let range = ui.get_export_range().to_string();
        let format = match ui.get_export_format() {
            1 => ExportFormat::Png,
            2 => ExportFormat::Webp,
            _ => ExportFormat::Jpeg,
        };
        let apply_filters = ui.get_export_apply_filters();
        ui.set_show_export(false);
        let Some(dir) = rfd::FileDialog::new()
            .set_title(crate::tr!("导出到目录"))
            .pick_folder()
        else {
            return;
        };
        let prefix = title
            .trim_end_matches(".cbz")
            .trim_end_matches(".zip")
            .to_string();
        let request = ExportRequest {
            range: range.clone(),
            dir,
            format,
            quality: if format == ExportFormat::Jpeg {
                88
            } else {
                100
            },
            apply_filters,
            naming: ExportNaming::Pattern { prefix },
            overwrite: OverwritePolicy::Overwrite,
        };
        // 范围在确认前再校验一次：非法就不发起导出（对话框里已经红字说明）
        if !range.trim().is_empty() && comic_reader_core::parse_range(&range, page_count).is_err() {
            self.validate_export_range(&range, page_count);
            ui.set_show_export(true);
            return;
        }
        self.export_after_conflict_check(session_id, request, &crate::tr!("导出页码范围"));
    }

    /// 当前打开的漫画页数（没有会话时 0）。
    fn current_page_count(self: &Rc<Self>) -> u32 {
        self.current()
            .map(|current| current.page_count)
            .unwrap_or(0)
    }

    /// 同名文件预检（覆盖 / 跳过 / 取消）→ 后台导出；两条导出入口共用。
    fn export_after_conflict_check(
        self: &Rc<Self>,
        session_id: String,
        request: ExportRequest,
        label: &str,
    ) {
        // 同名文件预检（READ-22 的「覆盖 / 跳过 / 取消」）
        let conflicts = self.inner.manager.export_conflicts(&session_id, &request);
        let overwrite = match conflicts {
            Ok(list) if list.is_empty() => OverwritePolicy::Overwrite,
            Ok(list) => {
                let answer = rfd::MessageDialog::new()
                    .set_title(crate::tr!("有同名文件"))
                    .set_description(crate::tr!(
                        "目标目录里已有 {} 个同名文件。覆盖（是）/ 跳过（否）/ 取消？",
                        list.len(),
                    ))
                    .set_buttons(rfd::MessageButtons::YesNoCancel)
                    .show();
                match answer {
                    rfd::MessageDialogResult::Yes => OverwritePolicy::Overwrite,
                    rfd::MessageDialogResult::No => OverwritePolicy::Skip,
                    _ => return,
                }
            }
            Err(error) => {
                toast_async(&self.ui, crate::tr!("导出预检失败：{}", error));
                return;
            }
        };
        self.run_export(
            session_id,
            ExportRequest {
                overwrite,
                ..request
            },
            label,
        );
    }

    /// 取消正在进行的导出（菜单「取消导出」）。
    pub fn cancel_export(self: &Rc<Self>) {
        let cancel = self
            .inner
            .export_cancel
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        match cancel {
            Some(flag) => {
                flag.store(true, Ordering::Relaxed);
                toast_async(&self.ui, crate::tr!("正在取消导出…").to_string());
            }
            None => toast_async(&self.ui, crate::tr!("没有正在进行的导出").to_string()),
        }
    }

    /// 当前会话的（session_id, 当前页, 标题）；没有打开漫画时为 None。
    fn current_export_target(&self) -> Option<(String, u32, String)> {
        let inner = Arc::clone(&self.inner);
        let current = inner.state.lock().ok().and_then(|slot| slot.clone())?;
        let page = self
            .ui
            .upgrade()
            .map(|ui| ui.get_page_index().max(1) as u32)
            .unwrap_or(1);
        let title = self
            .ui
            .upgrade()
            .map(|ui| ui.get_title_text().to_string())
            .unwrap_or_default();
        Some((current.id.clone(), page, title))
    }

    /// 后台导出 + 进度写进轻提示（每 300ms 一次）；取消标记一置就停。
    fn run_export(self: &Rc<Self>, session_id: String, request: ExportRequest, label: &str) {
        let filters = self
            .inner
            .state
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|current| current.filters))
            .unwrap_or_default();
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut slot) = self.inner.export_cancel.lock() {
            if slot.is_some() {
                toast_async(&self.ui, crate::tr!("已经有一个导出在进行").to_string());
                return;
            }
            *slot = Some(Arc::clone(&cancel));
        }
        let manager = Arc::clone(&self.inner.manager);
        let weak = self.ui.clone();
        let inner = Arc::clone(&self.inner);
        let label = label.to_string();
        toast_async(&self.ui, crate::tr!("{}：正在准备…", label));
        std::thread::spawn(move || {
            let mut last = 0u64;
            let progress_weak = weak.clone();
            let label_for_progress = label.clone();
            let mut on_progress = |progress: comic_reader_core::ExportProgress| {
                let now = now_millis();
                let finished = progress.done >= progress.total;
                if !finished && now.saturating_sub(last) < 300 {
                    return !cancel.load(Ordering::Relaxed);
                }
                last = now;
                let text = crate::tr!(
                    "{}：{}/{}（第 {} 页）",
                    label_for_progress,
                    progress.done,
                    progress.total,
                    progress.page,
                );
                let weak = progress_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_toast_text(SharedString::from(text));
                    }
                });
                !cancel.load(Ordering::Relaxed)
            };
            let job = ExportJob {
                request: &request,
                filters,
                on_progress: Some(&mut on_progress),
            };
            let outcome = manager.export_pages(&session_id, job);
            if let Ok(mut slot) = inner.export_cancel.lock() {
                *slot = None;
            }
            let message = match outcome {
                Ok(summary) => crate::tr!(
                    "{}完成：写出 {} · 跳过 {} · 失败 {}{} → {}",
                    label,
                    summary.written,
                    summary.skipped,
                    summary.failed,
                    if summary.cancelled {
                        "（已取消）"
                    } else {
                        ""
                    },
                    summary.dir.display(),
                ),
                Err(error) => crate::tr!("{}失败：{}", label, error),
            };
            tracing::info!("{message}");
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_toast_text(SharedString::from(message));
                }
            });
        });
    }

    fn wire(self: &Rc<Self>, ui: &ReaderWindow) {
        let this = Rc::clone(self);
        ui.on_open_file(move || this.pick_file());

        let this = Rc::clone(self);
        ui.on_open_path(move |path| this.open_path(PathBuf::from(path.to_string()), None, None));

        let this = Rc::clone(self);
        ui.on_open_recent_entry(move |path, missing| {
            this.open_recent_entry(path.to_string(), missing);
        });

        let this = Rc::clone(self);
        ui.on_dropped_files(move |transfer| this.drop_files(&transfer));

        let this = Rc::clone(self);
        ui.on_prev_page(move || this.step_page(-1));

        let this = Rc::clone(self);
        ui.on_next_page(move || this.step_page(1));

        let this = Rc::clone(self);
        ui.on_first_page(move || this.goto_page(1));

        let this = Rc::clone(self);
        ui.on_last_page(move || {
            if let Some(current) = this.current() {
                this.goto_page(current.page_count.max(1));
            }
        });

        let this = Rc::clone(self);
        ui.on_goto_page(move |page| this.goto_page(page.max(1) as u32));

        let this = Rc::clone(self);
        ui.on_goto_page_text(move |text| {
            if let Ok(page) = text.trim().parse::<u32>() {
                this.goto_page(page.max(1));
            }
        });

        let this = Rc::clone(self);
        ui.on_set_mode(move |index| this.set_mode_from_user(index));

        let this = Rc::clone(self);
        ui.on_set_fit(move |index| this.set_fit(index));

        let this = Rc::clone(self);
        ui.on_set_direction(move |index| this.set_direction(index));

        let this = Rc::clone(self);
        ui.on_set_cover_single(move |value| this.set_cover_single(value));

        let this = Rc::clone(self);
        ui.on_zoom_in(move || this.step_zoom(1.25));

        let this = Rc::clone(self);
        ui.on_zoom_out(move || this.step_zoom(1.0 / 1.25));

        let this = Rc::clone(self);
        ui.on_zoom_reset(move || this.set_zoom(1.0));

        let this = Rc::clone(self);
        ui.on_rotate(move || this.rotate_by(1));

        let this = Rc::clone(self);
        ui.on_rotate_by(move |steps| this.rotate_by(steps));

        let this = Rc::clone(self);
        ui.on_apply_rotation_to_all(move || this.apply_rotation_to_all_pages());

        let this = Rc::clone(self);
        ui.on_open_folder(move || this.open_folder());
        let this = Rc::clone(self);
        ui.on_save_current_page(move || this.save_current_page());

        let this = Rc::clone(self);
        ui.on_export_all_pages(move || this.export_all_pages());

        let this = Rc::clone(self);
        ui.on_open_export_dialog(move || this.open_export_dialog());

        let this = Rc::clone(self);
        ui.on_export_range_changed(move |text| {
            let page_count = this.current_page_count().max(1);
            this.validate_export_range(&text, page_count);
        });

        let this = Rc::clone(self);
        ui.on_set_export_format(move |index| {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_export_format(index.clamp(0, 2));
            }
        });

        let this = Rc::clone(self);
        ui.on_toggle_export_filters(move || {
            if let Some(ui) = this.ui.upgrade() {
                let next = !ui.get_export_apply_filters();
                ui.set_export_apply_filters(next);
            }
        });

        let this = Rc::clone(self);
        ui.on_close_export_dialog(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_show_export(false);
            }
        });

        let this = Rc::clone(self);
        ui.on_confirm_export(move || this.confirm_export());

        let this = Rc::clone(self);
        ui.on_cancel_export(move || this.cancel_export());

        let this = Rc::clone(self);
        ui.on_open_recent(move || this.open_recent());

        let this = Rc::clone(self);
        ui.on_toggle_mode(move || this.toggle_mode());

        let this = Rc::clone(self);
        ui.on_toggle_direction(move || this.toggle_direction());

        let this = Rc::clone(self);
        ui.on_fit_reset(move || this.set_fit(0));

        let this = Rc::clone(self);
        ui.on_toggle_help(move || this.toggle_help());

        let this = Rc::clone(self);
        ui.on_escape_pressed(move || this.escape());

        let this = Rc::clone(self);
        ui.on_close_window(move || this.close_window());

        let this = Rc::clone(self);
        ui.on_toggle_toolbar(move || {
            if let Some(ui) = this.ui.upgrade() {
                // 手动切换：全屏下这是临时唤出（空闲 2s 后再由看门狗收起）；
                // 窗口模式下收起后不会再自动弹出（docs/06 READ-14）
                let next = {
                    let Ok(mut slot) = this.inner.toolbar_watch.lock() else {
                        return;
                    };
                    let next = slot.visibility.on_manual_toggle();
                    slot.visibility = next;
                    next
                };
                apply_toolbar_visibility(&ui, next);
                tracing::debug!(show = next.is_visible(), "手动切换工具栏");
                this.mark_activity();
            }
        });

        let this = Rc::clone(self);
        ui.on_toggle_fullscreen(move || this.toggle_fullscreen());

        let this = Rc::clone(self);
        ui.on_ui_activity(move || this.mark_activity());

        let this = Rc::clone(self);
        ui.on_filters_changed(move || this.apply_filters());

        let this = Rc::clone(self);
        ui.on_reset_filters(move || this.reset_filters());

        let this = Rc::clone(self);
        ui.on_set_background(move |index| this.set_background(index));

        let this = Rc::clone(self);
        ui.on_set_scaling(move |index| this.set_scaling(index));

        let this = Rc::clone(self);
        ui.on_set_prefetch(move |pages| this.set_prefetch(pages));

        let this = Rc::clone(self);
        ui.on_set_memory_budget(move |megabytes| this.set_memory_budget(megabytes));

        let this = Rc::clone(self);
        ui.on_toggle_low_performance(move || this.toggle_low_performance());

        let this = Rc::clone(self);
        ui.on_set_continuous_mode(move |index| this.set_continuous_mode(index));

        let this = Rc::clone(self);
        ui.on_set_thumb_preset(move |index| this.set_thumb_preset(index));

        let this = Rc::clone(self);
        ui.on_toggle_thumb_software(move || this.toggle_thumb_software());

        let this = Rc::clone(self);
        ui.on_toggle_external_fallback(move || this.toggle_external_archive_fallback());

        let this = Rc::clone(self);
        ui.on_set_page_cache(move |megabytes| this.set_page_cache(megabytes));

        let this = Rc::clone(self);
        ui.on_clear_page_cache(move || this.clear_page_cache());

        let this = Rc::clone(self);
        ui.on_save_filters_default(move || this.save_filters_default());

        let this = Rc::clone(self);
        ui.on_set_bookmark(move |slot| this.set_bookmark(slot));

        let this = Rc::clone(self);
        ui.on_open_bookmarks_dialog(move || this.open_bookmarks_dialog());

        let this = Rc::clone(self);
        ui.on_close_bookmarks_dialog(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_show_bookmarks(false);
            }
        });

        let this = Rc::clone(self);
        ui.on_clear_bookmark(move |slot| this.clear_bookmark(slot));

        let this = Rc::clone(self);
        ui.on_goto_bookmark(move |slot| this.goto_bookmark(slot));

        let this = Rc::clone(self);
        ui.on_open_adjacent(move |direction| this.open_adjacent(direction));

        let this = Rc::clone(self);
        ui.on_viewport_changed(move |width, height| {
            let scale = device_scale(&this.ui);
            this.update_viewport(false, width, height, scale);
        });

        let this = Rc::clone(self);
        ui.on_continuous_viewport_changed(move |width, height| {
            let scale = device_scale(&this.ui);
            this.update_viewport(true, width, height, scale);
        });

        let this = Rc::clone(self);
        ui.on_request_page(move |page| this.request_continuous_page(page.max(1) as u32));

        // 自动滚动（READ-21）
        let this = Rc::clone(self);
        ui.on_toggle_auto_scroll(move || this.toggle_auto_scroll());

        let this = Rc::clone(self);
        ui.on_set_auto_scroll_speed(move |tenths| {
            this.set_auto_scroll_speed(tenths as f32 / 10.0);
        });

        // 平铺里双击某一页（READ-29）：切到单页模式读它；单击只改高亮（见 select_tile_page）
        let this = Rc::clone(self);
        ui.on_open_tile_page(move |page| {
            this.set_mode(0);
            this.goto_page(page.max(1) as u32);
        });
        let this = Rc::clone(self);
        ui.on_select_tile_page(move |page| this.select_tile_page(page));

        // 末尾提示（READ-03）：关掉横幅；再按一次「下一页」或点「打开下一部」才切换
        let this = Rc::clone(self);
        ui.on_dismiss_end_prompt(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_show_end_prompt(false);
            }
        });

        // 放大镜（READ-20）
        let this = Rc::clone(self);
        ui.on_toggle_magnifier(move || this.toggle_magnifier());

        let this = Rc::clone(self);
        ui.on_magnifier_size(move |delta| this.magnifier_size(delta as f32));

        let this = Rc::clone(self);
        ui.on_magnifier_zoom_step(move |delta| this.magnifier_zoom_step(delta as f32 / 10.0));

        let this = Rc::clone(self);
        ui.on_set_magnifier_shape(move |shape| this.set_magnifier_shape(shape));

        let this = Rc::clone(self);
        ui.on_toggle_magnifier_edge_ease(move || this.toggle_magnifier_edge_ease());

        let this = Rc::clone(self);
        ui.on_request_thumb(move |page| this.request_thumb(page.max(1) as u32));

        let this = Rc::clone(self);
        ui.on_toggle_thumbs(move || {
            if let Some(ui) = this.ui.upgrade() {
                let show = !ui.get_show_thumbs();
                ui.set_show_thumbs(show);
                if show {
                    this.push_thumbs(&ui);
                }
            }
        });

        let this = Rc::clone(self);
        ui.on_toggle_settings(move || {
            if let Some(ui) = this.ui.upgrade() {
                let show = !ui.get_show_settings();
                ui.set_show_settings(show);
                if show {
                    ui.set_show_problems(false);
                }
                if show {
                    // 面板里的「磁盘缓存」占用在打开时刷新一次（写入是后台线程，值会变）
                    this.refresh_cache_stats();
                }
            }
        });

        let this = Rc::clone(self);
        ui.on_toggle_problems(move || {
            if let Some(ui) = this.ui.upgrade() {
                let show = !ui.get_show_problems();
                ui.set_show_problems(show);
                if show {
                    ui.set_show_settings(false);
                }
            }
            this.refresh_problems();
        });

        let this = Rc::clone(self);
        ui.on_skip_problem(move |page| this.skip_problem(page));

        let this = Rc::clone(self);
        ui.on_goto_problem(move |page| this.goto_problem(page));

        let this = Rc::clone(self);
        ui.on_dismiss_toast(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_toast_text(SharedString::default());
            }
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
    fn mark_activity(self: &Rc<Self>) {
        // 自动滚动自己推进 `content-y` 也会走到这里（`auto_scroll_step` 标记）：
        // 那不算用户活动——既不该唤出工具栏，也不该重置隐藏倒计时，否则全屏下永远收不起来。
        if self.auto_scroll_step.get() {
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            note_activity(&self.inner, &ui);
        }
        // 自动滚动（READ-21）：用户的滚轮/按键/指针活动立即暂停；
        if self.auto_scroll.get() {
            self.auto_scroll.set(false);
            tracing::info!("用户操作，自动滚动暂停");
            set_status_toast(&self.ui, crate::tr!("自动滚动已暂停"));
        }
    }

    /// 启动时按设置恢复上次的全屏状态（`display.fullscreenOnStart`，READ-14）。
    ///
    /// **必须在窗口真正映射出来之后请求**：`ui.show()` 只是把「显示」写进窗口属性，
    /// 原生窗口要到事件循环第一轮才创建、渲染器就绪后才 order-front；在那之前调
    /// `set_fullscreen`，AppKit 的 `toggleFullScreen` 对未映射的窗口是静默无效的，
    /// 而 Slint/winit 侧已经把「已请求」记成「已全屏」——于是看起来仍是窗口模式
    /// （用户 2026-09-30 反馈：上次全屏 + 平铺，打开下一部却是窗口）。
    ///
    /// 所以这里用一个短时看门狗分步执行：窗口尺寸从 preferred 变成工作区尺寸
    /// （说明原生窗口已经建好并应用了最大化）之后才请求全屏；最多等 2 秒。
    pub fn restore_fullscreen_on_start(self: &Rc<Self>) {
        if !self.settings.borrow().value().fullscreen_on_start {
            return;
        }
        if std::env::args().any(|argument| argument == "--windowed") {
            tracing::info!("--windowed：按调试约定跳过启动恢复全屏");
            return;
        }
        let this = Rc::clone(self);
        let initial = self.window_initial_size.get();
        let waited_ms = Rc::new(Cell::new(0u32));
        self._fullscreen_restore_watch.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(50),
            move || {
                let Some(ui) = this.ui.upgrade() else {
                    return;
                };
                let waited = waited_ms.get() + 50;
                waited_ms.set(waited);
                let logical = logical_window_size(&ui);
                // 「尺寸已经不是 show() 之前那个 preferred 尺寸」= 原生窗口已建好并应用了
                // 最大化（apply_work_area 在 show 之前调用）；等不到就按时限兜底。
                let mapped =
                    (logical.0 - initial.0).abs() > 8.0 || (logical.1 - initial.1).abs() > 8.0;
                if !mapped && waited < FULLSCREEN_RESTORE_TIMEOUT_MS {
                    return;
                }
                this._fullscreen_restore_watch.stop();
                this.apply_fullscreen_state(true);
                tracing::info!(
                    waited_ms = waited,
                    mapped,
                    width = logical.0,
                    height = logical.1,
                    "按设置恢复全屏"
                );
            },
        );
    }

    /// 全屏状态的唯一写入口：窗口状态、UI 镜像、工具栏可见性与设置落盘一次写完。
    fn apply_fullscreen_state(self: &Rc<Self>, fullscreen: bool) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if ui.window().is_fullscreen() != fullscreen {
            ui.window().set_fullscreen(fullscreen);
        }
        ui.set_fullscreen(fullscreen);
        // 进全屏：顶部工具栏与底部 bar 一律收掉（用户 2026-10-01 要求，全屏时不要这两个 bar）；
        // 回窗口模式：恢复显示。要看工具栏时按 ⌘⇧T / 菜单「显示/隐藏工具栏」，
        // 全屏下唤出的工具栏空闲 2s 后会由看门狗再次收起。
        if let Ok(mut slot) = self.inner.toolbar_watch.lock() {
            slot.visibility = slot.visibility.on_fullscreen_change(fullscreen);
            apply_toolbar_visibility(&ui, slot.visibility);
        }
        if fullscreen {
            set_status_toast(
                &self.ui,
                crate::tr!("全屏下不显示工具栏与底栏：右键打开菜单，⌘⇧T 可临时唤出"),
            );
        }
        // 全屏状态落盘：下次启动按设置恢复（display.fullscreenOnStart）。
        let _ = self.update_setting(
            SettingKey::FullscreenOnStart,
            SettingValue::Flag(fullscreen),
        );
    }

    /// ⌃⌘F：进入 / 退出 macOS 原生全屏（READ-14）。
    fn toggle_fullscreen(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let entering = !ui.window().is_fullscreen();
        self.apply_fullscreen_state(entering);
        self.mark_activity();
        tracing::info!(fullscreen = entering, "切换全屏");
    }

    /// 系统全屏（绿灯按钮 / 系统 Esc）的同步与落盘：Slint 的 winit 后端会把原生
    /// 全屏状态回写到 `Window::is_fullscreen`，这里把它收进应用状态并落盘，
    /// 这样「退出全屏后关掉阅读器，下次打开」不会又弹回全屏。
    fn start_window_state_watch(self: &Rc<Self>) {
        let weak = self.ui.clone();
        let this = Rc::clone(self);
        self._window_state_watch.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(250),
            move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let fullscreen = ui.window().is_fullscreen();
                if ui.get_fullscreen() == fullscreen {
                    return;
                }
                tracing::info!(fullscreen, "全屏状态由系统改变，已同步并落盘");
                this.apply_fullscreen_state(fullscreen);
                this.mark_activity();
            },
        );
    }

    /// 工具栏自动隐藏看门狗（READ-14）：
    /// - **只有全屏**才自动收起（窗口模式一直显示），空闲 `toolbar::IDLE_MS` 后隐藏；
    /// - 自动收起后，鼠标移动 / 按键 / 滚动 / 点击都会唤回（见 `note_activity`）；
    /// - 同时把系统的全屏状态（绿灯按钮 / 系统 Esc）同步回 UI。
    fn start_toolbar_watchdog(self: &Rc<Self>) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        let spawned = std::thread::Builder::new()
            .name("reader-toolbar-watch".to_string())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    let inner = Arc::clone(&inner);
                    let weak = weak.clone();
                    let sent = slint::invoke_from_event_loop(move || {
                        let Some(ui) = weak.upgrade() else {
                            return;
                        };
                        // 全屏状态的同步与落盘在 `start_window_state_watch`；这里只用它做自动隐藏判定。
                        let fullscreen = ui.window().is_fullscreen();
                        // 鼠标位置一变就算「有活动」：Slint 的指针事件会被正文里的 TouchArea 吃掉，
                        // 光靠 ui-activity 唤不出工具栏（用户 2026-09-29 反馈）。
                        let mouse_moved = {
                            let Ok(mut slot) = inner.toolbar_watch.lock() else {
                                return;
                            };
                            match mouse_location() {
                                Some(current) => {
                                    let previous = slot.last_mouse;
                                    let moved =
                                        crate::reader::toolbar::mouse_moved(previous, current);
                                    if previous.is_none() {
                                        tracing::debug!(
                                            x = current.0,
                                            y = current.1,
                                            "鼠标位置轮询已就绪"
                                        );
                                    }
                                    slot.last_mouse = Some(current);
                                    if moved {
                                        // 指针一动：本轮空闲结束，下次空闲到点可以再隐藏
                                        slot.cursor_hidden = false;
                                    }
                                    moved
                                }
                                None => false,
                            }
                        };
                        if mouse_moved {
                            let was_hidden = !ui.get_show_toolbar();
                            note_activity(&inner, &ui);
                            if was_hidden && ui.get_show_toolbar() {
                                tracing::debug!("鼠标移动唤出工具栏");
                            }
                        }
                        let idle = now_millis()
                            .saturating_sub(inner.last_activity_ms.load(Ordering::Relaxed));
                        let (previous, next) = {
                            let Ok(mut slot) = inner.toolbar_watch.lock() else {
                                return;
                            };
                            let previous = slot.visibility;
                            let next = previous.tick(fullscreen, idle);
                            slot.visibility = next;
                            (previous, next)
                        };
                        // 状态机是唯一真相：可见性只由它推导（Slint 属性重复写同一个值没有副作用）
                        apply_toolbar_visibility(&ui, next);
                        if previous != next {
                            tracing::debug!(idle, fullscreen, "工具栏自动隐藏");
                        }
                        // 全屏 + 空闲到点：隐藏鼠标指针（macOS 原生语义：下一次鼠标移动自动恢复）
                        let hide_cursor = {
                            let Ok(mut slot) = inner.toolbar_watch.lock() else {
                                return;
                            };
                            let hide = crate::reader::cursor::should_hide(
                                fullscreen,
                                idle,
                                slot.cursor_hidden,
                            );
                            if hide {
                                slot.cursor_hidden = true;
                            }
                            hide
                        };
                        if hide_cursor {
                            crate::reader::cursor::hide_until_mouse_moves();
                            tracing::debug!(idle, "全屏空闲：已隐藏鼠标指针");
                        }
                    });
                    if sent.is_err() {
                        break;
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "工具栏看门狗线程启动失败");
        }
    }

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
        // PDF：Slint 没有 WebView，内嵌渲染要走 pdfium（GAP-P0-6 spike 已验证可行）；
        // 正式接入前先做能力探测，然后降级为「用系统程序打开」（docs/11 §3.6）。
        if util::is_pdf(&path) {
            self.open_pdf_fallback(path);
            return;
        }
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
        drop(settings_value);
        set_status_toast(&weak, crate::tr!("正在打开 {}…", path.display()));
        std::thread::spawn(move || {
            let open_started = Instant::now();
            let opened = match inner.manager.open_with_queue(&path, start_page, None) {
                Ok(opened) => opened,
                Err(error) => {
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
                // 全局偏好优先于该书上次保存的模式（docs/06 READ-29）。
                layout.mode = mode;
            }
            // 方向 / 封面单独成页同样是全局偏好（docs/03 §7.1），对任何漫画生效。
            layout.direction = preferred_direction;
            layout.cover_single = preferred_cover_single;
            // 连续 / 平铺都要逐页尺寸：连续算占位高度、平铺算每格的大小
            // （缺尺寸时平铺先用 1.4 兜底，拿到真实比例后整屏会再重排一次）。
            let sizes_started = Instant::now();
            let page_sizes = if matches!(layout.mode, ViewMode::Continuous | ViewMode::Tile) {
                inner
                    .manager
                    .page_sizes(&opened.session_id)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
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
                    wide_pages: crate::reader::wide_pages::detect(&page_sizes),
                    page_rotations: opened.page_rotation.clone(),
                };
                current.refresh_spreads();
                let spreads = current.spreads.clone();

                if let Ok(mut slot) = inner.state.lock() {
                    *slot = Some(current);
                }
                inner.generation.fetch_add(1, Ordering::SeqCst);
                clear_image_cache();
                inner.pages.clear_decode_cache();
                inner.pages.clear_inflight();

                ui.set_has_comic(true);
                ui.set_title_text(SharedString::from(title.clone()));
                ui.set_subtitle_text(SharedString::from(subtitle));
                ui.set_page_count(opened.page_count as i32);
                ui.set_page_index(opened.current_page as i32);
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
                        format!(" · {} 屏", spreads.len())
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

    /// PDF 降级路径：探测 pdfium（有就直接渲染一页验能力并记录页数），然后交给系统程序打开。
    fn open_pdf_fallback(self: &Rc<Self>, path: PathBuf) {
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let probe = match crate::reader::pdf::locate_library() {
                Some(library) => match crate::reader::pdf::PdfSpike::new(&library, &path) {
                    Ok(spike) => match spike.page_count() {
                        Ok(pages) => {
                            tracing::info!(
                                library = %library.display(),
                                pages,
                                "PDF spike：pdfium 可用，已读出页数（内嵌渲染尚未接入）"
                            );
                            crate::tr!("已读出 {} 页，但内嵌 PDF 渲染尚未接入", pages,)
                        }
                        Err(error) => {
                            tracing::warn!(%error, "PDF spike：打开失败");
                            error
                        }
                    },
                    Err(error) => {
                        tracing::warn!(%error, "PDF spike：加载 pdfium 失败");
                        error
                    }
                },
                None => {
                    tracing::warn!("PDF spike：没有找到 pdfium 动态库");
                    crate::tr!("没有找到 pdfium 动态库").to_string()
                }
            };
            let opened = util::open_externally(&path);
            let message = match opened {
                Ok(()) => crate::tr!("PDF：{}；已用系统程序打开", probe),
                Err(error) => format!("PDF：{probe}；{error}"),
            };
            set_status_toast(&weak, message);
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

    fn goto_page(self: &Rc<Self>, page: u32) {
        let Some(current) = self.current() else {
            return;
        };
        let page = page.clamp(1, current.page_count.max(1));
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_page_index(page as i32);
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
            self.goto_page(next);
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
                            stored.wide_pages =
                                crate::reader::wide_pages::detect(&stored.page_sizes);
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
    fn toggle_auto_scroll(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if self.auto_scroll.get() {
            self.auto_scroll.set(false);
            tracing::info!("自动滚动已暂停");
            set_status_toast(&self.ui, crate::tr!("自动滚动已暂停"));
            return;
        }
        let Some(current) = self.current() else {
            return;
        };
        if current.layout.mode != ViewMode::Continuous {
            set_status_toast(
                &self.ui,
                crate::tr!("自动滚动只在连续滚动模式下可用（按 C 切换）"),
            );
            return;
        }
        if self.settings.borrow().value().low_performance_mode {
            set_status_toast(
                &self.ui,
                crate::tr!("自动滚动在低性能模式下被禁用（可在设置里关掉低性能模式）"),
            );
            return;
        }
        if self.auto_scroll_content_height(&ui) <= ui.window().size().height as f32 {
            set_status_toast(&self.ui, crate::tr!("这一屏没有可滚动的内容"));
            return;
        }
        self.auto_scroll.set(true);
        self.inner
            .last_activity_ms
            .store(now_millis(), Ordering::Relaxed);
        tracing::info!(speed = self.auto_scroll_speed.get(), "自动滚动已启动");
        set_status_toast(&self.ui, crate::tr!("自动滚动中（滚轮或按键暂停）"));
    }

    /// 调整自动滚动速度（0.5×–8×，设置面板/快捷键都走这里）。
    fn set_auto_scroll_speed(self: &Rc<Self>, speed: f32) {
        let speed = speed.clamp(AUTO_SCROLL_MIN_SPEED, AUTO_SCROLL_MAX_SPEED);
        self.auto_scroll_speed.set(speed);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_auto_scroll_speed((speed * 10.0).round() as i32);
        }
        set_status_toast(
            &self.ui,
            crate::tr!("自动滚动速度：{}×", format!("{speed:.1}")),
        );
    }

    /// 连续模式的内容总高（逻辑像素）：`Σ(页宽/比例 + 间距)`——用于判断「到末尾」。
    fn auto_scroll_content_height(self: &Rc<Self>, ui: &ReaderWindow) -> f32 {
        let spec = self.spec_state();
        let width = page_width(spec);
        let gap = self.continuous_gap();
        let model = ui.get_pages();
        let mut total = 0.0f32;
        for index in 0..model.row_count() {
            let Some(item) = model.row_data(index) else {
                break;
            };
            let ratio = if item.ratio > 0.01 { item.ratio } else { 1.4 };
            let row = if item.status == 2 {
                120.0
            } else {
                width / ratio + gap
            };
            total += row;
        }
        total
    }

    /// 自动滚动的定时器：每 ≈16ms 推进 `content-y`；到末尾自动停止并提示。
    fn start_auto_scroll_timer(self: &Rc<Self>) {
        let weak = self.ui.clone();
        let app = Rc::clone(self);
        self._auto_scroll_timer
            .start(slint::TimerMode::Repeated, AUTO_SCROLL_TICK, move || {
                if !app.auto_scroll.get() {
                    return;
                }
                let Some(ui) = weak.upgrade() else { return };
                // 切走模式 / 换书：自动停止
                if ui.get_mode_index() != 2 || !ui.get_has_comic() {
                    app.auto_scroll.set(false);
                    return;
                }
                let step = app.auto_scroll_speed.get()
                    * AUTO_SCROLL_BASE_PX_PER_SEC
                    * (AUTO_SCROLL_TICK.as_secs_f32());
                let current = ui.get_continuous_scroll_y();
                let next = current - step;
                let limit =
                    -(app.auto_scroll_content_height(&ui) - ui.window().size().height as f32);
                if next <= limit {
                    // 到末尾：停在末尾并提示
                    app.auto_scroll_step.set(true);
                    ui.set_continuous_scroll_y(limit.max(current));
                    app.auto_scroll_step.set(false);
                    app.auto_scroll.set(false);
                    set_status_toast(&app.ui, crate::tr!("自动滚动：已到末尾"));
                    return;
                }
                app.auto_scroll_step.set(true);
                ui.set_continuous_scroll_y(next);
                app.auto_scroll_step.set(false);
            });
    }

    /// 放大镜（READ-20）：开关。只在单页 / 双页模式有意义；低性能模式自动缩小并提示一次。
    fn toggle_magnifier(self: &Rc<Self>) {
        let Some(spec) = self.update_magnifier(|spec| spec.on = !spec.on) else {
            return;
        };
        if !spec.on {
            tracing::info!("放大镜已关闭");
            set_status_toast(&self.ui, crate::tr!("放大镜已关闭"));
            return;
        }
        let Some(current) = self.current() else {
            self.update_magnifier(|spec| spec.on = false);
            return;
        };
        if !matches!(current.layout.mode, ViewMode::Single | ViewMode::Double) {
            self.update_magnifier(|spec| spec.on = false);
            set_status_toast(&self.ui, crate::tr!("放大镜只在单页 / 双页模式下可用"));
            return;
        }
        if self.settings.borrow().value().low_performance_mode
            && spec.width > MAGNIFIER_LOW_PERF_MAX_WIDTH
        {
            self.update_magnifier(|spec| spec.width = MAGNIFIER_LOW_PERF_MAX_WIDTH);
            if !self.magnifier_low_perf_noted.replace(true) {
                set_status_toast(&self.ui, crate::tr!("低性能模式：放大镜已自动缩小"));
            }
        }
        tracing::info!(
            width = spec.width,
            zoom = spec.zoom,
            shape = spec.shape,
            "放大镜已开启"
        );
        set_status_toast(&self.ui, crate::tr!("放大镜已开启（移动鼠标查看细节）"));
        if let Some(ui) = self.ui.upgrade() {
            request_magnifier_render(&ui, &self.inner);
        }
    }

    /// 写放大镜规格（唯一写入方）：改完立刻同步 UI 属性。
    fn update_magnifier(
        self: &Rc<Self>,
        update: impl FnOnce(&mut MagnifierSpec),
    ) -> Option<MagnifierSpec> {
        let spec = {
            let mut guard = self.inner.magnifier.lock().ok()?;
            update(&mut guard);
            *guard
        };
        if let Some(ui) = self.ui.upgrade() {
            push_magnifier_ui(&ui, &spec);
        }
        Some(spec)
    }

    /// 放大镜尺寸进一档（`[` / `]`，±40px，保持高宽比）。尺寸只换镜片大小，不用重渲染。
    fn magnifier_size(self: &Rc<Self>, delta: f32) {
        let Some(spec) = self.update_magnifier(|spec| {
            // 只按「方向」走一档：具体步进由常量说了算，UI 传什么数都不会越档
            let step = match delta.partial_cmp(&0.0) {
                Some(std::cmp::Ordering::Less) => -MAGNIFIER_SIZE_STEP,
                Some(std::cmp::Ordering::Greater) => MAGNIFIER_SIZE_STEP,
                _ => 0.0,
            };
            spec.width = (spec.width + step).clamp(MAGNIFIER_MIN_SIZE, MAGNIFIER_MAX_SIZE);
        }) else {
            return;
        };
        if !spec.on {
            return;
        }
        set_status_toast(
            &self.ui,
            crate::tr!(
                "放大镜尺寸：{}×{}",
                spec.width.round() as i32,
                spec.height() as i32
            ),
        );
    }

    /// 放大镜倍数进一档（⌥[ / ⌥]，±0.5×）。倍数变了要重取专属交付图。
    fn magnifier_zoom_step(self: &Rc<Self>, delta: f32) {
        let Some(spec) = self.update_magnifier(|spec| {
            let steps = (spec.zoom / MAGNIFIER_ZOOM_STEP).round();
            let stepped = (steps + delta / MAGNIFIER_ZOOM_STEP).round() * MAGNIFIER_ZOOM_STEP;
            spec.zoom = stepped.clamp(MAGNIFIER_MIN_ZOOM, MAGNIFIER_MAX_ZOOM);
        }) else {
            return;
        };
        if !spec.on {
            return;
        }
        set_status_toast(
            &self.ui,
            crate::tr!("放大镜倍数：{}×", format!("{:.1}", spec.zoom)),
        );
        if let Some(ui) = self.ui.upgrade() {
            request_magnifier_render(&ui, &self.inner);
        }
    }

    /// 放大镜形状（0 = 矩形 / 1 = 圆形 / 2 = 圆环），设置面板用。
    fn set_magnifier_shape(self: &Rc<Self>, shape: i32) {
        self.update_magnifier(|spec| spec.shape = shape.clamp(0, 2));
    }

    /// 放大镜边缘缓动开关（设置面板用）。
    fn toggle_magnifier_edge_ease(self: &Rc<Self>) {
        let Some(spec) = self.update_magnifier(|spec| spec.edge_ease = !spec.edge_ease) else {
            return;
        };
        set_status_toast(
            &self.ui,
            if spec.edge_ease {
                crate::tr!("放大镜边缘缓动：开")
            } else {
                crate::tr!("放大镜边缘缓动：关")
            },
        );
    }

    /// 平铺模式（READ-29）的窗口尺寸看门狗：每 250ms 比一次窗口逻辑尺寸，变了就重排。
    ///
    /// 为什么不用控件回调：平铺模式下没有 Flickable 去上报视口，而 `changed width/height`
    /// 只在控件真正参与布局时才发（无头测试里就不发）。直接问窗口最可靠。
    fn start_tile_size_watch(self: &Rc<Self>) {
        let weak = self.ui.clone();
        let inner = Arc::clone(&self.inner);
        let seen = Rc::new(RefCell::new((0.0f32, 0.0f32)));
        let seen_for_timer = Rc::clone(&seen);
        self._tile_size_watch.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(250),
            move || {
                let Some(ui) = weak.upgrade() else { return };
                if ui.get_mode_index() != 3 {
                    // 离开平铺模式：下次进来重新比一次
                    *seen_for_timer.borrow_mut() = (0.0, 0.0);
                    return;
                }
                let size = logical_window_size(&ui);
                {
                    let mut last = seen_for_timer.borrow_mut();
                    if (last.0 - size.0).abs() < 1.0 && (last.1 - size.1).abs() < 1.0 {
                        return;
                    }
                    *last = size;
                }
                // 同 `update_viewport` 的平铺分支：缓存键带视口尺寸，不清缓存。
                push_tile_screen(&ui, &inner);
            },
        );
    }

    /// 阅读账本心跳（15s）：把这一段时间算进当前漫画，攒够一批交给后台线程落库。
    fn start_reading_clock(self: &Rc<Self>) {
        let inner = Arc::clone(&self.inner);
        self._reading_clock_watch.start(
            slint::TimerMode::Repeated,
            READING_CLOCK_TICK,
            move || {
                let now = now_millis();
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
                let wide = crate::reader::wide_pages::detect(&stored.page_sizes);
                let is_double = stored.layout.mode == ViewMode::Double;
                if wide == stored.wide_pages {
                    return;
                }
                stored.wide_pages = wide;
                stored.refresh_spreads();
                let wide_count = stored.wide_pages.len();
                drop(slot);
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
        // 方向是全局偏好：落盘后打开任何漫画都沿用（docs/03 §7.1）。
        let name = format_reading_direction(current.layout.direction);
        let _ = self.update_setting(
            SettingKey::ReadingDirection,
            SettingValue::Text(name.into()),
        );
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
        // 封面单独成页是全局偏好：落盘后打开任何漫画都沿用。
        let _ = self.update_setting(SettingKey::ShowCoverSingle, SettingValue::Flag(value));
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
    fn open_recent_entry(self: &Rc<Self>, path: String, missing: bool) {
        if missing {
            toast_async(
                &self.ui,
                crate::tr!("这个文件已不在原位置；可以重新定位后再打开").to_string(),
            );
            return;
        }
        self.open_path(PathBuf::from(path), None, None);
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
    fn close_window(self: &Rc<Self>) {
        self.shutdown();
        if let Err(error) = slint::quit_event_loop() {
            tracing::warn!(%error, "退出事件循环失败");
        }
    }

    /// 退出前的收尾（⌘W、红色关闭按钮、⌘Q 都走这里）：进度 + 阅读账本一起落库。
    pub fn shutdown(self: &Rc<Self>) {
        self.flush_progress();
        self.flush_reading_clock();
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

    fn apply_filters(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let filters = Filters {
            brightness: ui.get_brightness().round() as i16,
            contrast: ui.get_contrast().round() as i16,
            gamma: ui.get_gamma().round() as i16,
        };
        let Some(current) = self.current() else {
            return;
        };
        if let Ok(mut slot) = self.inner.state.lock()
            && let Some(stored) = slot.as_mut()
        {
            stored.filters = filters;
        }
        clear_image_cache();
        save_image_options(
            Arc::clone(&self.inner),
            current.id.clone(),
            filters,
            current.rotation,
        );
        self.rerender();
    }

    fn reset_filters(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_brightness(0.0);
        ui.set_contrast(0.0);
        ui.set_gamma(0.0);
        self.apply_filters();
    }

    /// 阅读背景（设置 `background.color`）：三档预设，写入设置后即时生效。
    fn set_background(self: &Rc<Self>, index: i32) {
        let hex = match index {
            1 => "#000000",
            2 => "#f2f0eb",
            _ => "#202020",
        };
        if self.update_setting(SettingKey::BackgroundColor, SettingValue::Text(hex.into())) {
            self.rerender();
        }
    }

    /// 缩放算法（设置 `image.scaling`）：0 = 最近邻，1 = 双线性，2 = Lanczos3。
    fn set_scaling(self: &Rc<Self>, index: i32) {
        let name = match index {
            0 => "nearest",
            1 => "bilinear",
            _ => "lanczos3",
        };
        if self.update_setting(SettingKey::ImageScaling, SettingValue::Text(name.into())) {
            self.rerender();
        }
    }

    /// 预取页数（设置 `prefetchPages`，前后各取 N 屏）。
    fn set_prefetch(self: &Rc<Self>, pages: i32) {
        let pages = pages.clamp(0, 8);
        if self.update_setting(
            SettingKey::PrefetchPages,
            SettingValue::Number(f64::from(pages)),
        ) {
            self.rerender();
        }
    }

    /// 图像内存预算（设置 `memoryBudgetMb`）：立即按新预算裁剪页面缓存。
    fn set_memory_budget(self: &Rc<Self>, megabytes: i32) {
        let megabytes = megabytes.clamp(128, 8192);
        self.update_setting(
            SettingKey::MemoryBudgetMb,
            SettingValue::Number(f64::from(megabytes)),
        );
    }

    /// 低性能模式（设置 `lowPerformanceMode`）：交付分辨率 -30%、不做 Retina 超采样。
    fn toggle_low_performance(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().low_performance_mode;
        if self.update_setting(SettingKey::LowPerformanceMode, SettingValue::Flag(next)) {
            self.rerender();
        }
    }

    /// 连续滚动呈现方式：0 = 普通（页间距 8px），1 = 条漫（无间距，READ-28）。
    fn set_continuous_mode(self: &Rc<Self>, index: i32) {
        let name = if index == 1 { "webtoon" } else { "normal" };
        if self.update_setting(SettingKey::ContinuousMode, SettingValue::Text(name.into())) {
            self.rerender();
        }
    }

    /// 缩略图流预设：0 = stripe（默认），1 = overlapped（更大、带重叠）。
    fn set_thumb_preset(self: &Rc<Self>, index: i32) {
        let name = if index == 1 { "overlapped" } else { "stripe" };
        if self.update_setting(
            SettingKey::ThumbnailFlowPreset,
            SettingValue::Text(name.into()),
        ) {
            clear_thumb_cache();
            if let Some(ui) = self.ui.upgrade() {
                push_thumbs_for(&ui, &self.inner);
            }
        }
    }

    /// 缩略图软件渲染开关（READ-13 的降级开关）：关掉 Retina 超采样。
    fn toggle_thumb_software(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().thumbnail_flow_software;
        if self.update_setting(SettingKey::ThumbnailFlowSoftware, SettingValue::Flag(next)) {
            clear_thumb_cache();
            if let Some(ui) = self.ui.upgrade() {
                push_thumbs_for(&ui, &self.inner);
            }
        }
    }

    /// 外部 7z / unrar 后备（设置 `externalArchiveFallback`）：内置解压失败时调用系统工具。
    fn toggle_external_archive_fallback(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().external_archive_fallback;
        self.update_setting(
            SettingKey::ExternalArchiveFallback,
            SettingValue::Flag(next),
        );
    }

    /// 磁盘交付缓存预算（设置 `pageCacheMb`；0 = 关闭并清空，docs/04 第 7.4 节）。
    fn set_page_cache(self: &Rc<Self>, megabytes: i32) {
        let megabytes = megabytes.clamp(0, 8192);
        if self.update_setting(
            SettingKey::PageCacheMb,
            SettingValue::Number(f64::from(megabytes)),
        ) {
            self.refresh_cache_stats();
        }
    }

    fn clear_page_cache(self: &Rc<Self>) {
        if let Some(cache) = self.inner.disk_cache.as_ref() {
            cache.clear();
            tracing::info!("磁盘交付缓存已清空");
        }
        self.refresh_cache_stats();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_toast_text(SharedString::from(crate::tr!("磁盘缓存已清空")));
        }
    }

    /// 把磁盘缓存的「已用 / 上限 / 条数」刷到设置面板。
    fn refresh_cache_stats(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(cache) = self.inner.disk_cache.as_ref() else {
            ui.set_cache_stats(SharedString::from(crate::tr!(
                "磁盘缓存不可用（降级为只用内存）"
            )));
            return;
        };
        let stats = cache.stats();
        ui.set_cache_stats(SharedString::from(crate::tr!(
            "已用 {} / 上限 {} · {} 条",
            util::format_bytes(stats.bytes as i64),
            util::format_bytes(stats.capacity_bytes as i64),
            stats.entries,
        )));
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

/// 命令行参数：`<path> [--page N] [--mode single|double|continuous]`。
fn parse_arguments() -> (Option<PathBuf>, Option<u32>, Option<ViewMode>) {
    let mut path = None;
    let mut page = None;
    let mut mode = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--page" => page = arguments.next().and_then(|value| value.parse().ok()),
            "--mode" => {
                mode = match arguments.next().as_deref() {
                    Some("single") => Some(ViewMode::Single),
                    Some("continuous") => Some(ViewMode::Continuous),
                    Some("double") => Some(ViewMode::Double),
                    Some("tile") => Some(ViewMode::Tile),
                    _ => None,
                }
            }
            other if !other.starts_with('-') => path = Some(PathBuf::from(other)),
            _ => {}
        }
    }
    (path, page, mode)
}

/// 命令行里的漫画路径（启动早期判断「要不要把请求转发给已有实例」时用）。
pub fn cli_path() -> Option<PathBuf> {
    parse_arguments().0
}

/// 把放大镜规格写进 UI 属性（唯一写入方：`App::update_magnifier`）。
fn push_magnifier_ui(ui: &ReaderWindow, spec: &MagnifierSpec) {
    ui.set_show_magnifier(spec.on);
    ui.set_magnifier_width(spec.width);
    ui.set_magnifier_height(spec.height());
    ui.set_magnifier_zoom(spec.zoom);
    ui.set_magnifier_shape(spec.shape);
    ui.set_magnifier_edge_ease(spec.edge_ease);
}

/// 放大镜（READ-20）的专属交付：把「当前这一屏」按倍数渲染成一张更清晰的图。
///
/// 渲染参数以**当前显示尺寸**为视口（`fit = 页面`），交付尺寸因此正好是显示尺寸 × 倍数；
/// 指针移动不需要重渲染（Slint 侧只挪镜片），翻页 / 缩放 / 滤镜 / 倍数变化才重新请求。
/// 任务按 `prefetch = true` 投递：用户翻走之后它会被渲染池直接丢掉，不再占内存。
fn request_magnifier_render(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let spec = inner.magnifier.lock().map(|spec| *spec).unwrap_or_default();
    if !spec.on {
        if let Ok(mut slot) = inner.magnifier_key.lock() {
            *slot = None;
        }
        ui.set_magnifier_ready(false);
        return;
    }
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    if !matches!(current.layout.mode, ViewMode::Single | ViewMode::Double) {
        ui.set_magnifier_ready(false);
        return;
    }
    let display = (ui.get_page_display_width(), ui.get_page_display_height());
    if display.0 < 16.0 || display.1 < 16.0 {
        // 主图还没交付：等 `apply_page_image` 之后再请求一次
        ui.set_magnifier_ready(false);
        return;
    }
    let spec_state = inner.spec.lock().map(|spec| *spec).unwrap_or_default();
    let page = ui.get_page_index().max(1) as u32;
    let pages = current.spread_of(page);
    let render_spec = RenderSpec {
        viewport: display,
        scale: spec_state.scale,
        fit: FitMode::Contain,
        zoom: spec.zoom,
        original: false,
        filters: current.filters,
        rotations: current.rotations_for(&pages),
        direction: current.layout.direction,
        algorithm: spec_state.algorithm,
        low_performance: spec_state.low_performance,
    };
    let key = RenderKey::new(
        inner.generation.load(Ordering::SeqCst),
        &current.id,
        &current.hash,
        &pages,
        &render_spec,
        false,
        MAGNIFIER_PURPOSE,
    );
    if let Ok(mut slot) = inner.magnifier_key.lock() {
        *slot = Some(key.clone());
    }
    if let Some((image, display)) = cached_page(&key) {
        ui.set_magnifier_image(image);
        ui.set_magnifier_image_width(display.0);
        ui.set_magnifier_image_height(display.1);
        ui.set_magnifier_ready(true);
        return;
    }
    // 同一份渲染已经在路上：先显示回退图（主图放大），拿到结果再换（去重由 PageService 记账）
    ui.set_magnifier_ready(false);
    inner.pages.submit(Job {
        key,
        session: Arc::clone(&current.handle),
        pages,
        spec: render_spec,
        continuous: false,
        prefetch: true,
        request_id: 0,
    });
}

/// 提交当前展开页的渲染（UI 线程）。
fn render_current(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    if current.page_count == 0 {
        return;
    }
    let spec_state = inner.spec.lock().map(|spec| *spec).unwrap_or_default();
    let page = ui.get_page_index().max(1) as u32;
    let pages = current.spread_of(page);
    tracing::debug!(page, ?pages, mode = ?current.layout.mode, "render_current");
    submit_unit(ui, inner, &current, pages, false);
    // 预取前后各 N 屏（设置 `prefetchPages`；0 = 不预取）
    if current.spreads.is_empty() {
        return;
    }
    let index = spread_index(page, &current.spreads) as i32;
    for offset in 1..=i32::from(spec_state.prefetch_pages) {
        for candidate in [index - offset, index + offset] {
            if candidate < 0 {
                continue;
            }
            let Some(spread) = current.spreads.get(candidate as usize) else {
                continue;
            };
            submit_unit(ui, inner, &current, spread.clone(), true);
        }
    }
}

/// 提交一个渲染单元（`prefetch=true` 时不改 UI 状态）。
fn submit_unit(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    pages: Vec<u32>,
    prefetch: bool,
) {
    let spec_state = inner.spec.lock().map(|spec| *spec).unwrap_or_default();
    let spec = RenderSpec {
        viewport: spec_state.viewport,
        scale: spec_state.scale.clamp(1.0, MAX_SCALE),
        fit: spec_state.fit,
        zoom: spec_state.zoom,
        original: spec_state.original,
        filters: current.filters,
        rotations: current.rotations_for(&pages),
        direction: current.layout.direction,
        algorithm: spec_state.algorithm,
        low_performance: spec_state.low_performance,
    };
    let generation = inner.generation.load(Ordering::SeqCst);
    let key = RenderKey::new(
        generation,
        &current.id,
        &current.hash,
        &pages,
        &spec,
        false,
        0,
    );
    if let Some((image, display)) = cached_page(&key) {
        tracing::debug!(?pages, "命中页面缓存");
        if !prefetch {
            apply_page_image(ui, image, display);
        }
        return;
    }
    tracing::debug!(
        ?pages,
        prefetch,
        viewport = ?spec.viewport,
        scale = spec.scale,
        zoom = spec.zoom,
        algorithm = ?spec.algorithm,
        low_performance = spec.low_performance,
        "提交渲染任务"
    );
    let queued = inner.pages.submit(Job {
        key,
        session: Arc::clone(&current.handle),
        pages,
        spec,
        continuous: false,
        prefetch,
        request_id: 0,
    });
    // 已经在途的同一份渲染不用再点亮「正在渲染…」（结果回投时会走到同一屏）
    if !prefetch && queued {
        ui.set_page_loading(true);
        ui.set_page_error(SharedString::default());
    }
}

/// 连续模式：请求一页（按视口宽度适配）。
fn request_continuous_page(
    _ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    page: u32,
    _force: bool,
) {
    let spec_state = inner.spec.lock().map(|spec| *spec).unwrap_or_default();
    let spec = RenderSpec {
        viewport: (page_width(spec_state), spec_state.continuous.1),
        scale: spec_state.scale.clamp(1.0, CONTINUOUS_MAX_SCALE),
        fit: FitMode::Width,
        zoom: 1.0,
        original: false,
        filters: current.filters,
        rotations: [current.rotation_for(page), Rotation::None],
        direction: current.layout.direction,
        algorithm: spec_state.algorithm,
        low_performance: spec_state.low_performance,
    };
    let generation = inner.generation.load(Ordering::SeqCst);
    let key = RenderKey::new(
        generation,
        &current.id,
        &current.hash,
        &[page],
        &spec,
        true,
        0,
    );
    if cached_page(&key).is_some() {
        return;
    }
    inner.pages.submit(Job {
        key,
        session: Arc::clone(&current.handle),
        pages: vec![page],
        spec,
        continuous: true,
        // 连续模式滚到哪就请求哪一页：算当前屏请求（不过期丢弃）
        prefetch: false,
        request_id: 0,
    });
}

/// 渲染结果 → UI（在 UI 线程执行）。
fn apply_render(inner: Arc<Inner>, weak: slint::Weak<ReaderWindow>, result: RenderedPixels) {
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = weak.upgrade() else { return };
        tracing::debug!(
            pages = ?result.key.pages,
            error = ?result.error,
            width = result.width,
            height = result.height,
            display = ?result.display,
            "渲染结果"
        );
        if result.key.generation != inner.generation.load(Ordering::SeqCst) {
            tracing::debug!("丢弃过期渲染结果");
            return;
        }
        if let Some(error) = result.error {
            match result.key.purpose {
                1 => {
                    if let Some(page) = result.key.pages.first() {
                        mark_thumb_failed(&ui, *page);
                    }
                }
                2 => {
                    // 平铺模式：这一格标红，其余格子照常
                    if let Some(page) = result.key.pages.first() {
                        update_tile_item(&ui, *page, Image::default(), 2);
                    }
                }
                3 => {
                    // 放大镜：失败就退回「主图放大」路径（不弹错，翻页照常）
                    tracing::debug!(pages = ?result.key.pages, "放大镜专属渲染失败，回退到主图放大");
                    ui.set_magnifier_ready(false);
                }
                _ if result.key.continuous => {
                    if let Some(page) = result.key.pages.first() {
                        mark_page_failed(&ui, *page);
                    }
                }
                _ => {
                    ui.set_page_loading(false);
                    ui.set_page_error(SharedString::from(error));
                }
            }
            // 失败页登记进会话后，顺手刷新「文件问题」面板（面板没开也更新计数）
            push_problems(&ui, &inner);
            return;
        }
        let image = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
            &result.pixels,
            result.width,
            result.height,
        ));
        match result.key.purpose {
            // 缩略图
            1 => {
                if let Some(page) = result.key.pages.first() {
                    store_thumb(result.key.generation, *page, image.clone());
                    update_thumb_item(&ui, *page, image);
                    // 书签对话框开着时同步刷新缩略图（READ-17）
                    if ui.get_show_bookmarks() {
                        push_bookmarks_for(&ui, &inner);
                    }
                }
            }
            2 => {
                // 平铺格子（READ-29）：进页面缓存，也回填到格子
                let bytes = result.width as usize * result.height as usize * 4;
                store_page(result.key.clone(), image.clone(), result.display, bytes);
                if let Some(page) = result.key.pages.first() {
                    update_tile_item(&ui, *page, image, 1);
                }
            }
            3 => {
                // 放大镜（READ-20）：进缓存；只认「最近一次请求」的结果，旧图不盖新页
                let bytes = result.width as usize * result.height as usize * 4;
                store_page(result.key.clone(), image.clone(), result.display, bytes);
                let fresh = inner
                    .magnifier_key
                    .lock()
                    .map(|slot| slot.as_ref() == Some(&result.key))
                    .unwrap_or(false);
                if fresh && ui.get_show_magnifier() {
                    ui.set_magnifier_image(image);
                    ui.set_magnifier_image_width(result.display.0);
                    ui.set_magnifier_image_height(result.display.1);
                    ui.set_magnifier_ready(true);
                }
            }
            _ => {
                let bytes = result.width as usize * result.height as usize * 4;
                store_page(result.key.clone(), image.clone(), result.display, bytes);
                if result.key.continuous {
                    if let Some(page) = result.key.pages.first() {
                        let ratio = if result.display.0 > 1.0 {
                            result.display.1 / result.display.0
                        } else {
                            1.4
                        };
                        update_continuous_item(&ui, *page, image, ratio);
                    }
                } else {
                    // 只有“当前这一屏”才写进显示区；预取的结果只进缓存
                    let showing = inner
                        .state
                        .lock()
                        .ok()
                        .and_then(|state| state.clone())
                        .map(|current| current.spread_of(ui.get_page_index().max(1) as u32))
                        .unwrap_or_default();
                    if showing == result.key.pages {
                        apply_page_image(&ui, image, result.display);
                        // 放大镜开着：主图换了就重取专属交付（翻页 / 缩放 / 滤镜都会走到这里）
                        request_magnifier_render(&ui, &inner);
                    } else {
                        tracing::debug!(pages = ?result.key.pages, "预取结果只进缓存");
                    }
                }
            }
        }
    });
}

fn apply_page_image(ui: &ReaderWindow, image: Image, display: (f32, f32)) {
    ui.set_page_image(image);
    ui.set_page_display_width(display.0);
    ui.set_page_display_height(display.1);
    ui.set_page_loading(false);
    ui.set_page_error(SharedString::default());
}

fn update_continuous_item(ui: &ReaderWindow, page: u32, image: Image, ratio: f32) {
    let model = ui.get_pages();
    let index = page.saturating_sub(1) as usize;
    let Some(mut item) = model.row_data(index) else {
        return;
    };
    if item.index != page as i32 {
        return;
    }
    item.image = image;
    item.status = 1;
    if ratio > 0.01 {
        item.ratio = ratio;
    }
    model.set_row_data(index, item);
}

fn mark_page_failed(ui: &ReaderWindow, page: u32) {
    let model = ui.get_pages();
    let index = page.saturating_sub(1) as usize;
    let Some(mut item) = model.row_data(index) else {
        return;
    };
    item.status = 2;
    model.set_row_data(index, item);
}

fn update_thumb_item(ui: &ReaderWindow, page: u32, image: Image) {
    let model = ui.get_thumbs();
    let index = page.saturating_sub(1) as usize;
    let Some(mut item) = model.row_data(index) else {
        return;
    };
    if item.index != page as i32 {
        return;
    }
    item.image = image;
    item.status = 1;
    model.set_row_data(index, item);
}

/// 会话的问题清单 → 「文件问题」面板模型（READ-30；原因已由 core 脱敏）。
fn push_problems(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let problems = inner
        .state
        .lock()
        .ok()
        .and_then(|state| state.as_ref().map(|current| current.id.clone()))
        .and_then(|session_id| inner.manager.problems(&session_id).ok())
        .unwrap_or_default();
    let items: Vec<ReaderProblemItem> = problems
        .iter()
        .map(|problem| ReaderProblemItem {
            page: problem.page as i32,
            kind: SharedString::from(problem_kind_label(problem.kind)),
            reason: SharedString::from(problem.reason.clone()),
            skipped: problem.skipped,
        })
        .collect();
    ui.set_problem_count(items.len() as i32);
    ui.set_problems(ModelRc::new(VecModel::from(items)));
}

fn problem_kind_label(kind: ProblemKind) -> String {
    match kind {
        ProblemKind::Encrypted => crate::tr!("加密"),
        ProblemKind::Corrupt => crate::tr!("损坏"),
        ProblemKind::Truncated => crate::tr!("截断"),
        ProblemKind::Unsupported => crate::tr!("不支持"),
        ProblemKind::Unknown => crate::tr!("未知"),
    }
}

fn mark_thumb_failed(ui: &ReaderWindow, page: u32) {
    let model = ui.get_thumbs();
    let index = page.saturating_sub(1) as usize;
    let Some(mut item) = model.row_data(index) else {
        return;
    };
    item.status = 2;
    model.set_row_data(index, item);
}

/// 缩略图条激活态跟随当前页。
fn mark_active_thumb(ui: &ReaderWindow, page: u32) {
    if !ui.get_show_thumbs() {
        return;
    }
    let model = ui.get_thumbs();
    for index in 0..model.row_count() {
        let Some(mut item) = model.row_data(index) else {
            continue;
        };
        let active = item.index == page as i32;
        if item.active != active {
            item.active = active;
            model.set_row_data(index, item);
        }
    }
}

/// 连续模式页模型（`force=true` 时即使非连续模式也重建）。
/// 自动滚动（`docs/06` READ-21）：默认速度倍率、每帧节拍（≈60fps）与基准速度（逻辑像素/秒）。
const DEFAULT_AUTO_SCROLL_SPEED: f32 = 1.0;
const AUTO_SCROLL_TICK: std::time::Duration = std::time::Duration::from_millis(16);
const AUTO_SCROLL_BASE_PX_PER_SEC: f32 = 90.0;
const AUTO_SCROLL_MIN_SPEED: f32 = 0.5;
const AUTO_SCROLL_MAX_SPEED: f32 = 8.0;

/// 平铺模式（`docs/06` READ-29）：两条带之间的间距与设备像素比上限。
const TILE_GAP: f32 = 6.0;

/// 放大镜（`docs/06` READ-20）：镜片尺寸 / 倍数范围与步进（与 Tauri 版一致）。
const MAGNIFIER_MIN_SIZE: f32 = 120.0;
const MAGNIFIER_MAX_SIZE: f32 = 420.0;
const MAGNIFIER_SIZE_STEP: f32 = 40.0;
const MAGNIFIER_MIN_ZOOM: f32 = 1.5;
const MAGNIFIER_MAX_ZOOM: f32 = 8.0;
const MAGNIFIER_ZOOM_STEP: f32 = 0.5;
const MAGNIFIER_DEFAULT_WIDTH: f32 = 220.0;
const MAGNIFIER_DEFAULT_ZOOM: f32 = 2.0;
/// 低性能模式下放大镜的尺寸上限（超过就自动缩小，见 `docs/04` 内存策略）。
const MAGNIFIER_LOW_PERF_MAX_WIDTH: f32 = 160.0;
/// 镜片高 / 宽（默认 220×160）。
const MAGNIFIER_ASPECT: f32 = 160.0 / 220.0;
/// 放大镜专属渲染在 [`RenderKey::purpose`] 里的取值。
const MAGNIFIER_PURPOSE: u8 = 3;

/// 放大镜规格（READ-20）。会话内状态：与 Tauri 版一致不落 settings.json。
#[derive(Clone, Copy, Debug)]
struct MagnifierSpec {
    on: bool,
    /// 镜片宽度（逻辑像素）；高度按 [`MAGNIFIER_ASPECT`] 算。
    width: f32,
    zoom: f32,
    /// 0 = 矩形，1 = 圆形，2 = 圆环（圆形 + 外环）。
    shape: i32,
    /// 指针到页面外时是否把放大区域夹在页面边界内（`docs/06` 的边缘缓动）。
    edge_ease: bool,
}

impl Default for MagnifierSpec {
    fn default() -> Self {
        Self {
            on: false,
            width: MAGNIFIER_DEFAULT_WIDTH,
            zoom: MAGNIFIER_DEFAULT_ZOOM,
            shape: 0,
            edge_ease: true,
        }
    }
}

impl MagnifierSpec {
    fn height(&self) -> f32 {
        (self.width * MAGNIFIER_ASPECT).round()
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
/// 单页 / 双页 / 连续的页面区就是整个窗口（工具栏 / 底栏都是浮层），所以直接取窗口尺寸；
/// 打开漫画时页面区还没上报过视口（Flickable 的 `init` 要等布局阶段），先同步一次
/// 才能让第一张交付图就是最终尺寸，而不是默认值。
fn sync_viewport_from_window(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let (width, height) = logical_window_size(ui);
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

/// 平铺排版在窗口里的纵向起点（逻辑像素）。
///
/// - **全屏**（用户 2026-09-30）：工具栏是浮层、且会自动隐藏，不再让出那 46px——
///   内容铺满整窗；鼠标移到顶部时工具栏盖在内容上（临时浮层，符合"不要挤占"的要求）。
/// - **窗口模式**：工具栏一直显示，内容从它下面开始，避免被挡住。
/// - 手动收起工具栏（`⌘⇧T`）时也按全屏处理。
fn tile_inset(ui: &ReaderWindow) -> f32 {
    if ui.get_fullscreen() || !ui.get_show_toolbar() {
        0.0
    } else {
        ui.get_toolbar_height().max(0.0)
    }
}

/// 平铺模式的可用页面区（逻辑像素）：窗口尺寸扣掉 [`tile_inset`]。
///
/// 工具栏 / 底栏 / 缩略图 / 调整面板都是浮层（不参与布局），页面区始终等于窗口，
/// 所以直接取窗口尺寸最可靠（平铺板的上报只在布局阶段发，窗口刚变尺寸时可能还没到）。
/// 底栏与工具栏一起显隐，所以窗口模式下上下各让出一条。
fn tile_viewport(ui: &ReaderWindow, inner: &Arc<Inner>) -> (f32, f32) {
    let inset = tile_inset(ui);
    let bars = inset * 2.0;
    let logical = logical_window_size(ui);
    if logical.0 >= 64.0 && logical.1 >= bars + 64.0 {
        return (logical.0, logical.1 - bars);
    }
    let spec = inner.spec.lock().map(|spec| *spec).unwrap_or_default();
    (
        spec.viewport.0.max(32.0),
        (spec.viewport.1 - bars).max(32.0),
    )
}

/// 按起始页算一屏平铺（窗口尺寸决定一屏装几页）。
fn tile_screen(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    start: u32,
) -> crate::reader::tile::TileScreen {
    let sizes = current.page_sizes.clone();
    crate::reader::tile::layout_screen(
        start,
        current.page_count,
        tile_viewport(ui, inner),
        TILE_GAP,
        move |page| page_ratio(&sizes, page),
    )
}

fn set_tile_start(inner: &Arc<Inner>, start: u32) {
    if let Ok(mut slot) = inner.tile_start.lock() {
        *slot = start;
    }
}

/// 某页所在屏的起始页（从第 1 页往后推；平铺的一屏与页码不是固定倍数关系）。
fn tile_screen_start(ui: &ReaderWindow, inner: &Arc<Inner>, current: &Current, page: u32) -> u32 {
    let sizes = current.page_sizes.clone();
    crate::reader::tile::screen_start(
        page,
        current.page_count,
        tile_viewport(ui, inner),
        TILE_GAP,
        move |page| page_ratio(&sizes, page),
    )
}

/// 上一屏的起始页（已在第一屏时返回 1）。
fn tile_previous_screen_start(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    start: u32,
) -> u32 {
    let sizes = current.page_sizes.clone();
    crate::reader::tile::previous_screen_start(
        start,
        current.page_count,
        tile_viewport(ui, inner),
        TILE_GAP,
        move |page| page_ratio(&sizes, page),
    )
}

/// 按当前起始页铺一屏（UI 线程）：写模型 + 逐页请求 + 页码提示。
fn push_tile_screen(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    if current.page_count == 0 {
        ui.set_tile_items(ModelRc::new(VecModel::from(Vec::<ReaderTileItem>::new())));
        return;
    }
    let start = inner
        .tile_start
        .lock()
        .map(|start| *start)
        .unwrap_or(1)
        .clamp(1, current.page_count);
    let screen = tile_screen(ui, inner, &current, start);
    let Some((first, last)) = screen.range() else {
        return;
    };
    set_tile_start(inner, first);
    // 重排（窗口尺寸变化 / 换模式进平铺）不能把用户选中的格子打回屏首：目标页还在这一屏里
    // 就保留它，只有翻到别的屏时才回落到屏首。否则「点了第 6 格 → 窗口一动选择跳回第 1 格」。
    let selected = ui.get_page_index().clamp(1, current.page_count as i32) as u32;
    let selected = if (first..=last).contains(&selected) {
        selected
    } else {
        first
    };
    ui.set_page_index(selected as i32);
    ui.set_page_slider(selected as f32);
    ui.set_at_end(last >= current.page_count);
    ui.set_page_hint(SharedString::from(crate::tr!(
        "第 {}–{} 页 · 共 {} 页",
        first,
        last,
        current.page_count
    )));
    let inset = tile_inset(ui);
    let items: Vec<ReaderTileItem> = screen
        .placements
        .iter()
        .map(|item| ReaderTileItem {
            index: item.page as i32,
            x: item.x,
            y: item.y + inset,
            width: item.width,
            height: item.height,
            image: Image::default(),
            status: 0,
        })
        .collect();
    ui.set_tile_items(ModelRc::new(VecModel::from(items)));
    for item in &screen.placements {
        request_tile_page(ui, inner, &current, item.page, (item.width, item.height));
    }
    // 相邻屏预取（平铺模式的缓存专门优化）：格子小，多留几屏很便宜，
    // 翻屏时直接命中内存 / 磁盘缓存。放在当前屏之后提交，当前屏永远先渲染。
    request_tile_prefetch(ui, inner, &current, first, last);
    mark_active_thumb(ui, first);
}

/// 请求平铺里的一页：`purpose = 2`，按它在屏里的格子尺寸渲染（命中缓存就直接用）。
fn request_tile_page(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    page: u32,
    target: (f32, f32),
) {
    request_tile_page_with(ui, inner, current, page, target, false);
}

/// 平铺相邻屏预取（READ-29 缓存）：前后各 `prefetch-pages` 屏，最多 [`TILE_PREFETCH_MAX_PAGES`] 页。
///
/// 为什么平铺值得单独预取：一格只有屏宽/带高的尺寸（约 0.3–2 MB），一屏十来页，
/// 与单页/双页一张几十 MB 的整页不同；翻屏时全部命中缓存才不会有等待感。
fn request_tile_prefetch(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    first: u32,
    last: u32,
) {
    let screens = inner
        .spec
        .lock()
        .map(|spec| spec.prefetch_pages)
        .unwrap_or(0);
    if screens == 0 || current.page_count <= last {
        return;
    }
    let sizes = current.page_sizes.clone();
    let starts = crate::reader::tile::adjacent_screen_starts(
        first,
        current.page_count,
        tile_viewport(ui, inner),
        TILE_GAP,
        move |page| page_ratio(&sizes, page),
        u32::from(screens),
    );
    let mut budget = TILE_PREFETCH_MAX_PAGES;
    for start in starts {
        let screen = tile_screen(ui, inner, current, start);
        for item in &screen.placements {
            if budget == 0 {
                return;
            }
            budget -= 1;
            request_tile_page_with(
                ui,
                inner,
                current,
                item.page,
                (item.width, item.height),
                true,
            );
        }
    }
}

fn request_tile_page_with(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    page: u32,
    target: (f32, f32),
    prefetch: bool,
) {
    let spec_state = inner.spec.lock().map(|spec| *spec).unwrap_or_default();
    let spec = RenderSpec {
        viewport: (target.0.max(32.0), target.1.max(32.0)),
        // 平铺格子也要 1:1 交付（设备像素比，Retina 上 2×）；1.5 会把交付图放大 1.33× 发虚
        scale: spec_state.scale.clamp(1.0, MAX_SCALE),
        fit: FitMode::Contain,
        zoom: 1.0,
        original: false,
        filters: current.filters,
        rotations: [current.rotation_for(page), Rotation::None],
        direction: current.layout.direction,
        algorithm: spec_state.algorithm,
        low_performance: spec_state.low_performance,
    };
    let generation = inner.generation.load(Ordering::SeqCst);
    let key = RenderKey::new(
        generation,
        &current.id,
        &current.hash,
        &[page],
        &spec,
        false,
        2,
    );
    if let Some((image, _)) = cached_page(&key) {
        if !prefetch {
            update_tile_item(ui, page, image, 1);
        }
        return;
    }
    inner.pages.submit(Job {
        key,
        session: Arc::clone(&current.handle),
        pages: vec![page],
        spec,
        continuous: false,
        // 当前屏不做过期丢弃（快速换屏时不能整屏空白）；相邻屏预取按序号过期丢弃。
        prefetch,
        request_id: 0,
    });
}

/// 回填平铺里的一页（结果回到 UI 线程后调用）。
fn update_tile_item(ui: &ReaderWindow, page: u32, image: Image, status: i32) {
    let model = ui.get_tile_items();
    for index in 0..model.row_count() {
        let Some(mut item) = model.row_data(index) else {
            continue;
        };
        if item.index != page as i32 {
            continue;
        }
        item.image = image;
        item.status = status;
        model.set_row_data(index, item);
        break;
    }
    // 平铺模式没有「整页图」可等：一屏里的格子全部有结果（成功或失败）时才算渲染完成。
    // 否则 `page-loading` 会一直是打开时置的 true，「正在渲染…」浮层永远不消失。
    if model.row_count() > 0
        && (0..model.row_count())
            .all(|index| model.row_data(index).is_some_and(|item| item.status != 0))
    {
        ui.set_page_loading(false);
    }
}

fn push_pages_if_continuous(ui: &ReaderWindow, inner: &Arc<Inner>, force: bool) {
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    if !force && current.layout.mode != ViewMode::Continuous {
        return;
    }
    if current.page_count == 0 {
        ui.set_pages(ModelRc::new(VecModel::from(Vec::<ReaderPageItem>::new())));
        return;
    }
    let items: Vec<ReaderPageItem> = (1..=current.page_count)
        .map(|index| {
            let ratio = current
                .page_sizes
                .get(index as usize - 1)
                .and_then(|size| *size)
                .map(|(width, height)| {
                    if width == 0 {
                        1.4
                    } else {
                        height as f32 / width as f32
                    }
                })
                .unwrap_or(1.4);
            ReaderPageItem {
                index: index as i32,
                image: Image::default(),
                ratio,
                status: 0,
            }
        })
        .collect();
    ui.set_pages(ModelRc::new(VecModel::from(items)));
    // 元素重建后 Slint 会重新触发 init → request-page；这里补一次当前页
    let page = ui.get_page_index().max(1) as u32;
    request_continuous_page(ui, inner, &current, page, false);
}

fn push_thumbs_for(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    let page = ui.get_page_index().max(1) as u32;
    let generation = inner.generation.load(Ordering::SeqCst);
    let items: Vec<ReaderThumbItem> = (1..=current.page_count)
        .map(|index| ReaderThumbItem {
            index: index as i32,
            image: cached_thumb(generation, index).unwrap_or_default(),
            status: 0,
            active: index == page,
        })
        .collect();
    ui.set_thumbs(ModelRc::new(VecModel::from(items)));
}

/// 组织书签对话框的三格数据（READ-17）：页码、缩略图与状态（空位 / 加载中 / 无效 / 就绪）。
fn push_bookmarks_for(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    let generation = inner.generation.load(Ordering::SeqCst);
    let items: Vec<ReaderBookmarkItem> = current
        .bookmarks
        .iter()
        .enumerate()
        .map(|(index, page)| {
            let page = *page;
            let (state, image) = if page <= 0 {
                (0, Image::default())
            } else if page as u32 > current.page_count {
                (3, Image::default())
            } else {
                match cached_thumb(generation, page as u32) {
                    Some(image) => (1, image),
                    None => (2, Image::default()),
                }
            };
            ReaderBookmarkItem {
                slot: index as i32 + 1,
                page,
                image,
                state,
            }
        })
        .collect();
    ui.set_bookmarks(ModelRc::new(VecModel::from(items)));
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
        offset += width / ratio + gap;
    }
    offset
}

fn persist_progress_async(inner: Arc<Inner>, id: String, hash: String, page: u32) {
    let generation = inner.progress_generation.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(350));
        if inner.progress_generation.load(Ordering::SeqCst) != generation {
            return;
        }
        match inner.manager.set_progress(&id, page, false) {
            Ok(_) => {
                let socket =
                    comic_core::open_channel::library_progress_socket_path(&inner.data_root);
                if let Err(error) = comic_core::open_channel::send_progress_notice(&socket, &hash) {
                    tracing::debug!(%error, "书库没在监听进度通知（正常）");
                }
            }
            Err(error) => tracing::warn!(%error, "进度写入失败"),
        }
    });
}

/// 「已把旋转应用到全部页」的提示文案。
///
/// 单独抽出来是为了让文案能被单测盯住：浮层 3 秒自动消失，整机高负载时集成测试
/// 可能一次事件循环就跨过这 3 秒（投递与过期撞在同一帧），不该让界面时序决定文案对错。
fn rotation_applied_toast(degrees: u16) -> String {
    crate::tr!("已把旋转应用到全部页（{}°）", degrees)
}

/// 后台加载最近打开列表（20 条）并回投到空状态浮层。
///
/// 抽成自由函数（只吃 `Arc<Inner>` + `Weak`）是因为打开漫画的回投闭包里拿不到 `Rc<App>`：
/// 每次打开成功后都要刷新这份列表，「⌃⌘O 打开最近一部」才能直接读它、不再在 UI 线程查状态库。
fn load_recents_async(inner: Arc<Inner>, weak: slint::Weak<ReaderWindow>) {
    std::thread::spawn(move || {
        // 20 条（GAP-P2-7）；缺失文件置灰并提示
        let entries = inner.manager.recent(20).unwrap_or_default();
        let items: Vec<ReaderRecentItem> = entries
            .iter()
            .map(|entry| {
                let missing = !entry.path.is_file();
                ReaderRecentItem {
                    title: SharedString::from(entry.title.clone()),
                    detail: SharedString::from(if missing {
                        crate::tr!("文件已不在原位置：{}", entry.path.display())
                    } else {
                        crate::tr!(
                            "第 {} / {} 页 · {}",
                            entry.current_page,
                            entry.page_count,
                            util::format_added(entry.opened_at, util::now_unix()),
                        )
                    }),
                    path: SharedString::from(entry.path.to_string_lossy().to_string()),
                    missing,
                }
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_recents(ModelRc::new(VecModel::from(items)));
            }
        });
    });
}

/// 阅读账本落库（后台线程）：写进阅读状态库后顺带通知书库同步一次，
/// 这样书库开着时统计面板很快就能看到新的时长 / 次数。
fn flush_reading_seconds(inner: Arc<Inner>, hash: String, seconds: i64) {
    if seconds <= 0 {
        return;
    }
    std::thread::spawn(move || {
        if let Err(error) = inner.manager.add_reading_seconds(&hash, seconds) {
            tracing::warn!(%error, hash, seconds, "阅读时长写入失败");
            return;
        }
        tracing::debug!(hash, seconds, "阅读时长已记账");
        let socket = comic_core::open_channel::library_progress_socket_path(&inner.data_root);
        if let Err(error) = comic_core::open_channel::send_progress_notice(&socket, &hash) {
            tracing::debug!(%error, "书库没在监听进度通知（正常）");
        }
    });
}

/// 打开新漫画时切换账本对象：先把上一部没落库的时间交出去，再从新的这部开始计时。
fn switch_reading_session(inner: &Arc<Inner>, hash: String) {
    let pending = {
        let Ok(mut clock) = inner.reading_clock.lock() else {
            return;
        };
        clock.switch_to(Some(hash), now_millis())
    };
    if let Some((previous, seconds)) = pending {
        flush_reading_seconds(Arc::clone(inner), previous, seconds);
    }
}

/// 逐页旋转落库（READ-10）：`page = Some` 只写这一页的覆盖，`None` 应用到全部页并清空覆盖。
fn persist_rotation(inner: Arc<Inner>, id: String, page: Option<u32>, degrees: u16) {
    std::thread::spawn(move || {
        if let Err(error) = inner.manager.set_rotation(&id, page, degrees) {
            tracing::warn!(%error, "旋转写入失败");
        }
    });
}

fn save_image_options(inner: Arc<Inner>, id: String, filters: Filters, rotation: Rotation) {
    std::thread::spawn(move || {
        if let Err(error) = inner.manager.set_image_options(&id, filters, rotation) {
            tracing::warn!(%error, "图像调整写入失败");
        }
    });
}

fn set_status_toast(weak: &slint::Weak<ReaderWindow>, message: String) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_toast_text(SharedString::from(message));
        }
    });
}

/// 窗口的设备像素比（Retina = 2.0）；窗口已销毁时按 1.0。
fn device_scale(ui: &slint::Weak<ReaderWindow>) -> f32 {
    ui.upgrade()
        .map(|ui| ui.window().scale_factor())
        .unwrap_or(1.0)
}

/// 当前 Unix 毫秒（只用于"多久没动"的差值，不参与持久化）。
fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

fn toast_async(weak: &slint::Weak<ReaderWindow>, message: String) {
    tracing::warn!("{message}");
    set_status_toast(weak, message);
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

    use super::{READING_FLUSH_SECONDS, READING_IDLE_CUTOFF_MS, ReadingClock};

    /// 应用全部页的提示文案（界面时序不稳时，这条单测保证文案本身是对的）。
    #[test]
    fn rotation_toast_names_the_action_and_angle() {
        let toast = super::rotation_applied_toast(90);
        assert!(toast.contains("应用到全部页"), "{toast}");
        assert!(toast.contains("90"), "{toast}");
    }

    /// 有活动的间隔按秒累加，攒够一批才吐出来（中途不落库）。
    #[test]
    fn reading_clock_accumulates_only_active_time() {
        let mut clock = ReadingClock::new(0);
        assert_eq!(clock.tick(15_000, 0), None, "没有打开的漫画时不记账");

        clock.switch_to(Some("hash-a".to_string()), 0);
        // 15s 一跳：第一跳 15s 不够落库门槛，第二跳再 +60s 才吐出一批 75s
        assert_eq!(clock.tick(15_000, 0), None, "15s：还没到落库阈值");
        let flush_at = 15_000 + READING_FLUSH_SECONDS as u64 * 1_000;
        let (hash, seconds) = clock.tick(flush_at, 0).expect("攒够一批");
        assert_eq!(hash, "hash-a");
        assert_eq!(seconds, 15 + READING_FLUSH_SECONDS);
        assert_eq!(clock.tick(flush_at, 0), None, "同一时刻不会重复吐数");

        // 闲置超过上限：这段间隔不算阅读
        assert_eq!(
            clock.tick(120_000, READING_IDLE_CUTOFF_MS + 1),
            None,
            "闲置期间不累加"
        );
    }

    /// 换一部漫画 / 退出时把上一部没落库的时间交出来。
    #[test]
    fn reading_clock_flushes_on_switch_and_exit() {
        let mut clock = ReadingClock::new(0);
        clock.switch_to(Some("hash-a".to_string()), 0);
        assert_eq!(clock.tick(15_000, 0), None);
        let (hash, seconds) = clock
            .switch_to(Some("hash-b".to_string()), 15_000)
            .expect("换书结账");
        assert_eq!((hash.as_str(), seconds), ("hash-a", 15));
        assert!(clock.switch_to(None, 15_000).is_none(), "新书还没攒够时间");

        clock.switch_to(Some("hash-b".to_string()), 15_000);
        assert_eq!(clock.tick(30_000, 0), None);
        let (hash, seconds) = clock.switch_to(None, 30_000).expect("退出结账");
        assert_eq!((hash.as_str(), seconds), ("hash-b", 15));
        assert!(
            clock.switch_to(None, 30_000).is_none(),
            "结完账再退出不能重复吐数"
        );
    }
}
