//! 阅读器状态机：会话管理、页面调度、进度与书签持久化。
//!
//! 线程规则与书库一致：SQLite 读写、解码与缩放都在后台线程；UI 线程只写模型、建图片。
//! `slint::Image` 不是 Send，因此渲染好的页面缓存在 UI 线程的 thread-local 里。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use comic_imaging::{Filters, FitMode, Rotation};
use comic_reader_core::{
    LayoutOptions, QueueDirection, ReaderSession, ReadingDirection, SessionManager, ViewMode,
    spread_index, spreads,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, SharedString, VecModel};

use crate::common::{self as util, LruCache};
use crate::reader::pages::{Job, MAX_SCALE, PageService, RenderKey, RenderSpec, RenderedPixels};
use crate::{ReaderPageItem, ReaderRecentItem, ReaderThumbItem, ReaderWindow};

/// 渲染好的页面缓存条数（一屏 1–2 页 + 预取）。
const PAGE_CACHE: usize = 6;
/// 缩略图目标宽度（逻辑像素）。
const THUMB_WIDTH: f32 = 92.0;
/// 连续模式一页左右的留白（与 .slint 里的 12px×2 对齐）。
const CONTINUOUS_PADDING: f32 = 24.0;
/// 页与页之间的间距（与 .slint 的 8px 对齐）。
const CONTINUOUS_GAP: f32 = 8.0;
/// 渲染工作线程数。
const PAGE_WORKERS: usize = 3;
/// 连续滚动的设备像素比上限（一屏多页，2× 的目标太大）。
const CONTINUOUS_MAX_SCALE: f32 = 1.5;

thread_local! {
    static IMAGE_CACHE: RefCell<LruCache<RenderKey, CachedPage>> =
        RefCell::new(LruCache::new(PAGE_CACHE));
    static THUMB_CACHE: RefCell<HashMap<(u64, u32), Image>> = RefCell::new(HashMap::new());
}

/// 缓存里的页面：图片 + 逻辑显示尺寸。
type CachedPage = (Image, (f32, f32));

fn cached_page(key: &RenderKey) -> Option<CachedPage> {
    IMAGE_CACHE.with(|cache| cache.borrow().get(key).cloned())
}

fn store_page(key: RenderKey, image: Image, display: (f32, f32)) {
    IMAGE_CACHE.with(|cache| cache.borrow_mut().insert(key, (image, display)));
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
        }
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
}

impl Current {
    fn refresh_spreads(&mut self) {
        self.spreads = spreads(self.page_count, &self.layout);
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

    /// 下一个展开页的第一个页码（用于预取）。
    fn next_spread_page(&self, page: u32) -> Option<u32> {
        let page = page.clamp(1, self.page_count.max(1));
        if self.layout.mode == ViewMode::Continuous || self.spreads.is_empty() {
            return (page < self.page_count).then_some(page + 1);
        }
        let index = spread_index(page, &self.spreads) + 1;
        self.spreads
            .get(index)
            .and_then(|pages| pages.first().copied())
    }
}

struct Inner {
    manager: Arc<SessionManager>,
    data_root: PathBuf,
    state: Mutex<Option<Current>>,
    spec: Mutex<SpecState>,
    generation: AtomicU64,
    progress_generation: AtomicU64,
    pending: Mutex<HashSet<RenderKey>>,
    pages: PageService,
}

/// 应用句柄（UI 线程持有）。
pub struct App {
    ui: slint::Weak<ReaderWindow>,
    inner: Arc<Inner>,
}

impl App {
    pub fn new(ui: &ReaderWindow, manager: Arc<SessionManager>, data_root: PathBuf) -> Rc<Self> {
        // 页面回调需要 Arc<Inner>，用 OnceLock 打破环
        let inner_slot: Arc<std::sync::OnceLock<Arc<Inner>>> = Arc::new(std::sync::OnceLock::new());
        let pages = PageService::new(PAGE_WORKERS, {
            let weak = ui.as_weak();
            let slot = Arc::clone(&inner_slot);
            Arc::new(move |result: RenderedPixels| {
                if let Some(inner) = slot.get() {
                    apply_render(Arc::clone(inner), weak.clone(), result);
                }
            })
        });

        let inner = Arc::new(Inner {
            manager,
            data_root,
            state: Mutex::new(None),
            spec: Mutex::new(SpecState::default()),
            generation: AtomicU64::new(0),
            progress_generation: AtomicU64::new(0),
            pending: Mutex::new(HashSet::new()),
            pages,
        });
        let _ = inner_slot.set(Arc::clone(&inner));

        let app = Rc::new(Self {
            ui: ui.as_weak(),
            inner,
        });
        app.wire(ui);
        app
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

    fn wire(self: &Rc<Self>, ui: &ReaderWindow) {
        let this = Rc::clone(self);
        ui.on_open_file(move || this.pick_file());

        let this = Rc::clone(self);
        ui.on_open_path(move |path| this.open_path(PathBuf::from(path.to_string()), None, None));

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
        ui.on_set_mode(move |index| this.set_mode(index));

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
        ui.on_rotate(move || this.rotate());

        let this = Rc::clone(self);
        ui.on_filters_changed(move || this.apply_filters());

        let this = Rc::clone(self);
        ui.on_reset_filters(move || this.reset_filters());

        let this = Rc::clone(self);
        ui.on_set_background(move |index| {
            if let Some(ui) = this.ui.upgrade() {
                let color = match index {
                    1 => slint::Color::from_rgb_u8(0x00, 0x00, 0x00),
                    2 => slint::Color::from_rgb_u8(0xf2, 0xf0, 0xeb),
                    _ => slint::Color::from_rgb_u8(0x20, 0x20, 0x20),
                };
                ui.set_reader_background(color);
            }
            this.rerender();
        });

        let this = Rc::clone(self);
        ui.on_set_bookmark(move |slot| this.set_bookmark(slot));

        let this = Rc::clone(self);
        ui.on_goto_bookmark(move |slot| this.goto_bookmark(slot));

        let this = Rc::clone(self);
        ui.on_open_adjacent(move |direction| this.open_adjacent(direction));

        let this = Rc::clone(self);
        ui.on_viewport_changed(move |width, height| {
            this.update_viewport(false, width, height);
        });

        let this = Rc::clone(self);
        ui.on_continuous_viewport_changed(move |width, height| {
            this.update_viewport(true, width, height);
        });

        let this = Rc::clone(self);
        ui.on_request_page(move |page| this.request_continuous_page(page.max(1) as u32));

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
                ui.set_show_settings(!ui.get_show_settings());
            }
        });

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

    fn load_recents(self: &Rc<Self>) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let entries = inner.manager.recent(8).unwrap_or_default();
            let items: Vec<ReaderRecentItem> = entries
                .iter()
                .map(|entry| ReaderRecentItem {
                    title: SharedString::from(entry.title.clone()),
                    detail: SharedString::from(format!(
                        "第 {} / {} 页 · {}",
                        entry.current_page,
                        entry.page_count,
                        util::format_added(entry.opened_at, util::now_unix())
                    )),
                    path: SharedString::from(entry.path.to_string_lossy().to_string()),
                })
                .collect();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_recents(ModelRc::new(VecModel::from(items)));
                }
            });
        });
    }

    fn pick_file(self: &Rc<Self>) {
        let dialog = rfd::FileDialog::new()
            .set_title("打开漫画")
            .add_filter(
                "漫画",
                &[
                    "cbz", "cbr", "cb7", "cbt", "zip", "rar", "7z", "tar", "epub", "pdf",
                ],
            )
            .add_filter("所有文件", &["*"]);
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
        let path = path.canonicalize().unwrap_or(path);
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        set_status_toast(&weak, format!("正在打开 {}…", path.display()));
        std::thread::spawn(move || {
            let opened = match inner.manager.open_with_queue(&path, start_page, None) {
                Ok(opened) => opened,
                Err(error) => {
                    toast_async(&weak, format!("打开失败：{error}"));
                    return;
                }
            };
            let handle = match inner.manager.session(&opened.session_id) {
                Ok(handle) => handle,
                Err(error) => {
                    toast_async(&weak, format!("会话不可用：{error}"));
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
            }
            let page_sizes = if layout.mode == ViewMode::Continuous {
                inner
                    .manager
                    .page_sizes(&opened.session_id)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let has_prev = inner
                .manager
                .adjacent_path(&opened.session_id, QueueDirection::Previous)
                .ok()
                .flatten()
                .is_some();
            let has_next = inner
                .manager
                .adjacent_path(&opened.session_id, QueueDirection::Next)
                .ok()
                .flatten()
                .is_some();
            let subtitle = path
                .parent()
                .and_then(|parent| parent.file_name())
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let title = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| opened.title.clone());
            let filters = parse_filters(&opened.image_filters);
            let rotation = rotation_from_degrees(opened.rotation);
            let hash =
                comic_reader_core::hash_from_key(&opened.key).unwrap_or_else(|| opened.key.clone());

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
                };
                current.refresh_spreads();
                let spreads = current.spreads.clone();

                if let Ok(mut slot) = inner.state.lock() {
                    *slot = Some(current);
                }
                inner.generation.fetch_add(1, Ordering::SeqCst);
                clear_image_cache();
                inner.pages.clear_decode_cache();
                if let Ok(mut pending) = inner.pending.lock() {
                    pending.clear();
                }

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
                ui.set_mode_index(mode_index(layout.mode));
                ui.set_direction_index(direction_index(layout.direction));
                ui.set_cover_single(layout.cover_single);
                ui.set_rotation(opened.rotation as i32);
                ui.set_brightness(f32::from(filters.brightness));
                ui.set_contrast(f32::from(filters.contrast));
                ui.set_gamma(f32::from(filters.gamma));
                ui.set_bookmark1(opened.bookmarks[0]);
                ui.set_bookmark2(opened.bookmarks[1]);
                ui.set_bookmark3(opened.bookmarks[2]);
                ui.set_at_end(opened.current_page >= opened.page_count);
                ui.set_toast_text(SharedString::from(format!(
                    "{} · 共 {} 页{}",
                    title,
                    opened.page_count,
                    if spreads.is_empty() {
                        String::new()
                    } else {
                        format!(" · {} 屏", spreads.len())
                    }
                )));
                push_pages_if_continuous(&ui, &inner, true);
                if ui.get_show_thumbs() {
                    push_thumbs_for(&ui, &inner);
                }
                render_current(&ui, &inner);
            });
        });
    }

    fn update_viewport(self: &Rc<Self>, continuous: bool, width: f32, height: f32) {
        let changed = {
            let Ok(mut spec) = self.inner.spec.lock() else {
                return;
            };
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
        if current.layout.mode == ViewMode::Continuous {
            let width = page_width(self.spec_state());
            ui.set_continuous_scroll_y(-scroll_offset(&ui, page, width));
            request_continuous_page(&ui, &self.inner, &current, page, true);
            mark_active_thumb(&ui, page);
        } else {
            mark_active_thumb(&ui, page);
            render_current(&ui, &self.inner);
        }
        persist_progress_async(
            Arc::clone(&self.inner),
            current.id.clone(),
            current.hash.clone(),
            page,
        );
    }

    fn step_page(self: &Rc<Self>, delta: i32) {
        let Some(current) = self.current() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let page = ui.get_page_index().max(1) as u32;
        if current.layout.mode == ViewMode::Continuous {
            let next = (page as i32 + delta).clamp(1, current.page_count.max(1) as i32);
            self.goto_page(next as u32);
            return;
        }
        let index = spread_index(page, &current.spreads) as i32 + delta;
        let index = index.clamp(0, current.spreads.len().max(1) as i32 - 1) as usize;
        let next = current
            .spreads
            .get(index)
            .and_then(|pages| pages.first().copied())
            .unwrap_or(page);
        self.goto_page(next);
    }

    fn set_mode(self: &Rc<Self>, index: i32) {
        let Some(mut current) = self.current() else {
            return;
        };
        let mode = match index {
            0 => ViewMode::Single,
            2 => ViewMode::Continuous,
            _ => ViewMode::Double,
        };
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
        clear_image_cache();
        match mode {
            ViewMode::Continuous => {
                push_pages_if_continuous(&ui, &self.inner, false);
                let inner = Arc::clone(&self.inner);
                let weak = self.ui.clone();
                let session_id = current.id.clone();
                // 逐页尺寸要在后台探测（读每个文件头），完成后再刷新占位比例
                std::thread::spawn(move || {
                    let sizes = inner.manager.page_sizes(&session_id).unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade()
                            && let Ok(mut slot) = inner.state.lock()
                            && let Some(stored) = slot.as_mut()
                        {
                            stored.page_sizes = sizes.clone();
                            push_pages_if_continuous(&ui, &inner, true);
                        }
                    });
                });
            }
            _ => {
                ui.set_pages(ModelRc::new(VecModel::from(Vec::<ReaderPageItem>::new())));
                render_current(&ui, &self.inner);
            }
        }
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

    fn rotate(self: &Rc<Self>) {
        let Some(mut current) = self.current() else {
            return;
        };
        current.rotation = match current.rotation {
            Rotation::None => Rotation::Cw90,
            Rotation::Cw90 => Rotation::Cw180,
            Rotation::Cw180 => Rotation::Cw270,
            Rotation::Cw270 => Rotation::None,
        };
        if let Ok(mut slot) = self.inner.state.lock()
            && let Some(stored) = slot.as_mut()
        {
            stored.rotation = current.rotation;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_rotation(rotation_degrees(current.rotation) as i32);
        }
        clear_image_cache();
        save_image_options(
            Arc::clone(&self.inner),
            current.id.clone(),
            current.filters,
            current.rotation,
        );
        self.rerender();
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
            format!("已设置书签 {} → 第 {value} 页", index + 1)
        } else {
            format!("已清除书签 {}", index + 1)
        }));
        let manager = Arc::clone(&self.inner.manager);
        let id = current.id.clone();
        std::thread::spawn(move || {
            let page = (value > 0).then_some(value as u32);
            if let Err(error) = manager.set_bookmark(&id, index, page) {
                tracing::warn!(%error, "书签写入失败");
            }
        });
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
            Ok(None) => set_status_toast(&self.ui, "这个方向没有相邻的漫画".to_string()),
            Err(error) => set_status_toast(&self.ui, format!("切换失败：{error}")),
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
        let spec = RenderSpec {
            viewport: (THUMB_WIDTH, THUMB_WIDTH * 1.5),
            scale: MAX_SCALE,
            fit: FitMode::Width,
            zoom: 1.0,
            original: false,
            filters: current.filters,
            rotation: current.rotation,
            direction: current.layout.direction,
        };
        let key = RenderKey::new(generation, &current.id, &[page], &spec, true, 1);
        {
            let Ok(mut pending) = self.inner.pending.lock() else {
                return;
            };
            if !pending.insert(key.clone()) {
                return;
            }
        }
        self.inner.pages.submit(Job {
            key,
            session: Arc::clone(&current.handle),
            pages: vec![page],
            spec,
            continuous: true,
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
                    _ => None,
                }
            }
            other if !other.starts_with('-') => path = Some(PathBuf::from(other)),
            _ => {}
        }
    }
    (path, page, mode)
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
    // 预取下一屏
    if let Some(next) =
        current.next_spread_page(current.spread_of(page).last().copied().unwrap_or(page))
    {
        let pages = current.spread_of(next);
        submit_unit(ui, inner, &current, pages, true);
    }
    let _ = spec_state;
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
        rotation: current.rotation,
        direction: current.layout.direction,
    };
    let generation = inner.generation.load(Ordering::SeqCst);
    let key = RenderKey::new(generation, &current.id, &pages, &spec, false, 0);
    if let Some((image, display)) = cached_page(&key) {
        tracing::debug!(?pages, "命中页面缓存");
        if !prefetch {
            apply_page_image(ui, image, display);
        }
        return;
    }
    {
        let Ok(mut pending) = inner.pending.lock() else {
            return;
        };
        if !pending.insert(key.clone()) {
            tracing::debug!(?pages, "已有相同的渲染在途");
            return;
        }
    }
    tracing::debug!(
        ?pages,
        prefetch,
        viewport = ?spec.viewport,
        zoom = spec.zoom,
        "提交渲染任务"
    );
    if !prefetch {
        ui.set_page_loading(true);
        ui.set_page_error(SharedString::default());
    }
    inner.pages.submit(Job {
        key,
        session: Arc::clone(&current.handle),
        pages,
        spec,
        continuous: false,
    });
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
        rotation: current.rotation,
        direction: current.layout.direction,
    };
    let generation = inner.generation.load(Ordering::SeqCst);
    let key = RenderKey::new(generation, &current.id, &[page], &spec, true, 0);
    if cached_page(&key).is_some() {
        return;
    }
    {
        let Ok(mut pending) = inner.pending.lock() else {
            return;
        };
        if !pending.insert(key.clone()) {
            return;
        }
    }
    inner.pages.submit(Job {
        key,
        session: Arc::clone(&current.handle),
        pages: vec![page],
        spec,
        continuous: true,
    });
}

/// 渲染结果 → UI（在 UI 线程执行）。
fn apply_render(inner: Arc<Inner>, weak: slint::Weak<ReaderWindow>, result: RenderedPixels) {
    if let Ok(mut pending) = inner.pending.lock() {
        pending.remove(&result.key);
    }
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
                }
            }
            _ => {
                store_page(result.key.clone(), image.clone(), result.display);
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

/// 连续模式下一页的宽度（页面区宽度去掉左右留白）。
fn page_width(spec: SpecState) -> f32 {
    (spec.continuous.0 - CONTINUOUS_PADDING).max(64.0)
}

/// 连续模式下滚到第 `page` 页需要的偏移（正值，写进 content-y 时取负）。
fn scroll_offset(ui: &ReaderWindow, page: u32, width: f32) -> f32 {
    let model = ui.get_pages();
    let mut offset = 0.0f32;
    for index in 0..(page.saturating_sub(1) as usize) {
        let Some(item) = model.row_data(index) else {
            break;
        };
        let ratio = if item.ratio > 0.01 { item.ratio } else { 1.4 };
        offset += width / ratio + CONTINUOUS_GAP;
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

fn toast_async(weak: &slint::Weak<ReaderWindow>, message: String) {
    tracing::warn!("{message}");
    set_status_toast(weak, message);
}

fn mode_index(mode: ViewMode) -> i32 {
    match mode {
        ViewMode::Single => 0,
        ViewMode::Double => 1,
        ViewMode::Continuous => 2,
    }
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

/// `b-10c0g20` → `Filters`（与 core 的持久化格式一致）。
fn parse_filters(value: &str) -> Filters {
    let mut filters = Filters::NONE;
    let mut key = ' ';
    let mut current = String::new();
    for character in value.chars() {
        if character.is_ascii_alphabetic() {
            apply_filter(&mut filters, key, &current);
            current.clear();
            key = character;
        } else {
            current.push(character);
        }
    }
    apply_filter(&mut filters, key, &current);
    filters
}

fn apply_filter(filters: &mut Filters, key: char, value: &str) {
    let Ok(parsed) = value.parse::<i16>() else {
        return;
    };
    match key {
        'b' => filters.brightness = parsed,
        'c' => filters.contrast = parsed,
        'g' => filters.gamma = parsed,
        _ => {}
    }
}
