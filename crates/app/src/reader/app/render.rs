//! 页面交付与页模型编排（`docs/06` 的渲染路径）。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。唯一写入方是渲染工作线程的回投路径与
//! 这里的 UI 侧提交函数；消费方是 Slint 的 `page-image` / `pages` / `tile-items` /
//! `thumbs` / `bookmarks` 模型。
//!
//! 线程规则：本文件全部在 UI 线程执行（只改属性、写模型、submit 任务）；真正的解码 /
//! 缩放 / 滤镜在 `reader/pages.rs` 的工作池里，回投由 `App::wire` 接进来。
//! 内存缓存（`IMAGE_CACHE` / `THUMB_CACHE`）留在父模块，这里通过 `use super::*` 使用。

use super::magnifier::request_magnifier_render;
use super::tile::update_tile_item;
use super::*;
use crate::reader::pages::region_from_key;

// 这几个类型只在本模块用到（父模块因此不再导入它们）
use comic_reader_core::ProblemKind;
use slint::SharedPixelBuffer;

use crate::{
    ReaderBookmarkItem, ReaderNamedBookmarkItem, ReaderOutlineItem, ReaderProblemItem,
    ReaderThumbItem,
};

/// 提交当前展开页的渲染（UI 线程）。
pub(super) fn render_current(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    if current.page_count == 0 {
        return;
    }
    let spec_state = inner.spec.lock().map(|spec| *spec).unwrap_or_default();
    let page = ui.get_page_index().max(1) as u32;
    // 「标记本页为跨页」菜单的勾选态（READ-05；手动标记 / 启发式合并后的集合）
    ui.set_current_page_is_wide(current.wide_pages.contains(&page));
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
    // 跨页拆分（READ-32 附）：单页模式 + 开关 + 横向页 → 只交付半边；
    // 预取不拆（半页是临时视图，翻到再取）。
    let region = if !prefetch
        && ui.get_split_wide_pages()
        && current.layout.mode == ViewMode::Single
        && pages.len() == 1
        && current.wide_pages.contains(&pages[0])
        && ui.get_page_half() != 0
    {
        Some(split::half_region(
            current.layout.direction,
            ui.get_page_half(),
        ))
    } else {
        None
    };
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
        crop_borders: spec_state.crop_borders,
        region,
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
            apply_page_image(
                ui,
                inner,
                image,
                display,
                &pages,
                spec_state.low_performance,
            );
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
pub(super) fn request_continuous_page(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    page: u32,
    _force: bool,
) {
    let spec_state = inner.spec.lock().map(|spec| *spec).unwrap_or_default();
    // 长页（整页交付会被连续预算裁掉）走纵向切片：交给调度器按滚动窗口补横带
    // （`docs/17` #5 第二步），不再整页降采样。
    let ratio = current
        .page_sizes
        .get(page.saturating_sub(1) as usize)
        .and_then(|size| *size)
        .map(|(width, height)| {
            if width == 0 {
                1.4
            } else {
                height as f32 / width as f32
            }
        })
        .unwrap_or(1.4);
    let area_width = page_width(spec_state);
    let scale = spec_state.scale.clamp(1.0, CONTINUOUS_MAX_SCALE);
    // 逐页尺寸还没探测出来时不能按切片走：行高 / 横带都依赖真实比例，
    // 先按整页交付一次（回投会把比例修正到模型里，`apply_render` 再重算切片）。
    let size_known = current
        .page_sizes
        .get(page.saturating_sub(1) as usize)
        .and_then(|size| *size)
        .is_some();
    if size_known
        && crate::reader::pages::continuous_page_is_long(
            (area_width, area_width * ratio),
            scale,
            spec_state.low_performance,
        )
    {
        super::slices::refresh(ui, inner, true);
        return;
    }
    let spec = RenderSpec {
        viewport: (area_width, spec_state.continuous.1),
        scale,
        fit: FitMode::Width,
        zoom: 1.0,
        original: false,
        filters: current.filters,
        rotations: [current.rotation_for(page), Rotation::None],
        direction: current.layout.direction,
        algorithm: spec_state.algorithm,
        low_performance: spec_state.low_performance,
        crop_borders: spec_state.crop_borders,
        region: None,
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
pub(super) fn apply_render(
    inner: Arc<Inner>,
    weak: slint::Weak<ReaderWindow>,
    result: RenderedPixels,
) {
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
                        if let Some(region) = result.key.region {
                            // 长页横带（`docs/17` #5 第二步）：按 y 摆进行，不动整页占位比例
                            super::slices::store_slice(
                                &ui,
                                &inner,
                                *page,
                                region_from_key(region),
                                image,
                            );
                        } else {
                            let ratio = if result.display.0 > 1.0 {
                                result.display.1 / result.display.0
                            } else {
                                1.4
                            };
                            if update_continuous_item(&ui, *page, image, ratio) {
                                // 比例修正后这一页可能从「整页」变成「长页」：重算切片窗口
                                super::slices::refresh(&ui, &inner, true);
                            }
                        }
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
                        let low_performance = inner
                            .spec
                            .lock()
                            .map(|spec| spec.low_performance)
                            .unwrap_or(false);
                        apply_page_image(
                            &ui,
                            &inner,
                            image,
                            result.display,
                            &result.key.pages,
                            low_performance,
                        );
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

/// 应用一屏到显示区。`pages` 与上一次不同（真正的翻页）时给一次交叉淡入
/// （`docs/06` READ-01 附）：底图记住上一屏，新屏从 0 淡入；低性能模式直接换。
fn apply_page_image(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    image: Image,
    display: (f32, f32),
    pages: &[u32],
    low_performance: bool,
) {
    let animate = inner
        .last_applied_pages
        .lock()
        .map(|mut last| {
            let changed = !last.is_empty() && last.as_slice() != pages;
            *last = pages.to_vec();
            changed
        })
        .unwrap_or(false)
        && !low_performance;
    if animate {
        ui.set_page_image_previous(ui.get_page_image());
        ui.set_page_image(image);
        ui.set_page_fade_tick(ui.get_page_fade_tick() + 1);
    } else {
        ui.set_page_image(image);
    }
    ui.set_page_display_width(display.0);
    ui.set_page_display_height(display.1);
    ui.set_page_loading(false);
    ui.set_page_error(SharedString::default());
}

/// 写一行的整页交付；返回比例是否发生了可见变化（变了就要重算这一页的长页切片）。
fn update_continuous_item(ui: &ReaderWindow, page: u32, image: Image, ratio: f32) -> bool {
    let model = ui.get_pages();
    let index = page.saturating_sub(1) as usize;
    let Some(mut item) = model.row_data(index) else {
        return false;
    };
    if item.index != page as i32 {
        return false;
    }
    let ratio_changed = ratio > 0.01 && (item.ratio - ratio).abs() > 0.01;
    item.image = image;
    item.status = 1;
    if ratio > 0.01 {
        item.ratio = ratio;
    }
    model.set_row_data(index, item);
    ratio_changed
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
pub(super) fn push_problems(ui: &ReaderWindow, inner: &Arc<Inner>) {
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
pub(super) fn mark_active_thumb(ui: &ReaderWindow, page: u32) {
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

pub(super) fn push_pages_if_continuous(ui: &ReaderWindow, inner: &Arc<Inner>, force: bool) {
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
                slices: super::slices::empty_slices(),
            }
        })
        .collect();
    ui.set_pages(ModelRc::new(VecModel::from(items)));
    // 页模型重建 = 行高 / 顺序都变了：切片调度的锚点作废
    super::slices::reset(inner);
    // 元素重建后 Slint 会重新触发 init → request-page；这里补一次当前页
    let page = ui.get_page_index().max(1) as u32;
    request_continuous_page(ui, inner, &current, page, false);
}

pub(super) fn push_thumbs_for(ui: &ReaderWindow, inner: &Arc<Inner>) {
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

/// 目录（Outline）面板模型（`docs/16` P2 / `docs/06` READ-27）：打开漫画后推一次即可
/// （目录不随翻页变化；非 PDF 来源是空表）。
///
/// 取目录要**重新打开 PDF 文档**（`PdfPageSource::outline`），是文件 IO + pdfium 调用，
/// 不能压在 UI 线程（`docs/08` 线程与性能）：先清空并置「读取中」，后台线程算完回投；
/// 回投时校验面板仍开着且这本书没被换掉，换书后晚到的结果直接丢弃。
pub(super) fn push_outline_for(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let session_id = inner
        .state
        .lock()
        .ok()
        .and_then(|state| state.as_ref().map(|current| current.id.clone()));
    // 换书瞬间旧目录已经不适用：先清空，避免把上一本的条目当成这一本的
    ui.set_outline(ModelRc::new(
        VecModel::from(Vec::<ReaderOutlineItem>::new()),
    ));
    let Some(session_id) = session_id else {
        ui.set_outline_loading(false);
        return;
    };
    ui.set_outline_loading(true);
    let weak = ui.as_weak();
    let worker_inner = Arc::clone(inner);
    std::thread::spawn(move || {
        let items: Vec<ReaderOutlineItem> = worker_inner
            .manager
            .outline(&session_id)
            .unwrap_or_default()
            .into_iter()
            .map(|entry| ReaderOutlineItem {
                depth: i32::from(entry.depth),
                title: SharedString::from(entry.title),
                page: entry.page as i32,
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            if !ui.get_show_outline() {
                return;
            }
            let current_id = worker_inner
                .state
                .lock()
                .ok()
                .and_then(|state| state.as_ref().map(|current| current.id.clone()));
            if current_id.as_deref() != Some(session_id.as_str()) {
                return;
            }
            ui.set_outline(ModelRc::new(VecModel::from(items)));
            ui.set_outline_loading(false);
        });
    });
}

/// 组织书签对话框的三格数据（READ-17）：页码、缩略图与状态（空位 / 加载中 / 无效 / 就绪）。
pub(super) fn push_bookmarks_for(ui: &ReaderWindow, inner: &Arc<Inner>) {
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

/// 组织命名书签列表（READ-17 扩展）：下标与 Rust 侧列表同序（改名 / 删除按它寻址）。
pub(super) fn push_named_bookmarks_for(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    let items: Vec<ReaderNamedBookmarkItem> = current
        .named_bookmarks
        .iter()
        .enumerate()
        .map(|(index, bookmark)| ReaderNamedBookmarkItem {
            index: index as i32,
            page: bookmark.page as i32,
            name: SharedString::from(bookmark.name.clone()),
        })
        .collect();
    ui.set_named_bookmarks(ModelRc::new(VecModel::from(items)));
}
