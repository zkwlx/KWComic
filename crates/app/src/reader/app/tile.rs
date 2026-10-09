//! 平铺总览（`docs/06` READ-29）：一屏的排版、预取与格子回填。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。数据来源：当前会话的逐页尺寸 +
//! `crate::reader::tile` 的纯排版计算；消费方：Slint 侧的 `tile-items` 模型与页面交付回投。
//!
//! 尺寸约定：一屏 = 上下两条带；窗口尺寸决定每格大小，`tile-inset` 决定纵向起点
//! （全屏时铺满整窗，窗口模式让开工具栏）。预取按「相邻屏、总页数封顶」控制代价。

use super::*;

/// 平铺模式相邻屏预取的总页数上限（约 4 屏；格子小，代价可控）。
const TILE_PREFETCH_MAX_PAGES: usize = 48;

/// 平铺模式（`docs/06` READ-29）：两条带之间的间距与设备像素比上限。
const TILE_GAP: f32 = 6.0;

/// 平铺排版在页面区里的纵向起点（逻辑像素）：**恒为 0**。
///
/// 2026-10-03 起 inset 由页面区（`page_area` 的 `page-inset-top/bottom`）统一承担：
/// 窗口模式下页面区已经排在顶栏下面，平铺格子相对页面区从 0 起算；全屏时页面区铺满整窗、
/// 工具栏是 overlay（`docs/06` READ-14：显隐不重排内容），也不让位。这里保留函数是为了
/// 让「页面区坐标系」这件事在代码里看得见。
fn tile_inset(_ui: &ReaderWindow) -> f32 {
    0.0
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
pub(super) fn tile_screen(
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

pub(super) fn set_tile_start(inner: &Arc<Inner>, start: u32) {
    if let Ok(mut slot) = inner.tile_start.lock() {
        *slot = start;
    }
}

/// 某页所在屏的起始页（从第 1 页往后推；平铺的一屏与页码不是固定倍数关系）。
pub(super) fn tile_screen_start(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    page: u32,
) -> u32 {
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
pub(super) fn tile_previous_screen_start(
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
pub(super) fn push_tile_screen(ui: &ReaderWindow, inner: &Arc<Inner>) {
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
    ui.set_current_page_is_wide(current.wide_pages.contains(&selected));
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
pub(super) fn update_tile_item(ui: &ReaderWindow, page: u32, image: Image, status: i32) {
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
