//! 连续 / 条漫模式的纵向切片调度（`docs/17` #5 第二步）。
//!
//! 长页（整页交付会被连续预算裁掉）不再整页降采样，而是按固定高度的**横带**交付：
//! 只请求「可见区 ± 预取余量」里的那些带，Slint 侧按比例把它们摆进行里
//! （没到的部分留占位底色）。像素预算因此从「一整条长图」变成「一屏左右」。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。数据来源：pages 模型（每页比例）+ 滚动位置；
//! 状态（`Inner.continuous_window`）的唯一写入方是本模块；消费方：`apply_render`
//! （横带回投）与 Slint 的 `continuous-scrolled` 回调。

use super::*;

/// 横带的目标显示高度（逻辑像素）：单次交付 ≈ 一屏像素（`docs/17` #5 的验收口径）。
/// 连续模式 dpr 上限 1.5 → 交付高度 ≤ 1536 物理像素，稳在连续预算（2048 单边）之内。
const BAND_DISPLAY_HEIGHT: f32 = 1024.0;
/// 滚动超过这么多逻辑像素才重算一次（避免每帧重建行模型）。
const REFRESH_SCROLL_DELTA: f32 = 96.0;
/// 可见区外前后各留的预取余量（逻辑像素）。
const PREFETCH_MARGIN: f32 = 1024.0;

/// 切片调度的锚点：上次重算时的滚动位置与第一个可见行，避免每帧从头累加行高。
#[derive(Default, Clone, Copy)]
pub(super) struct ContinuousWindow {
    initialized: bool,
    /// 上次重算时的内容顶部坐标（= -content-y，向下为正）。
    top: f32,
    /// 上次重算的预取窗口（内容坐标）：横带回投时用它丢掉窗口外晚到的结果。
    content_window: (f32, f32),
    /// `(行下标, 行顶坐标)`。
    anchor: (usize, f32),
}

/// 换书 / 重建页模型时调用：下一次 `refresh` 重新找锚点。
pub(super) fn reset(inner: &Arc<Inner>) {
    if let Ok(mut window) = inner.continuous_window.lock() {
        *window = ContinuousWindow::default();
    }
}

/// 滚动 / 换书 / 视口变化后重算横带；`force` 跳过滚动节流。
pub(super) fn refresh(ui: &ReaderWindow, inner: &Arc<Inner>, force: bool) {
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    if current.layout.mode != ViewMode::Continuous {
        return;
    }
    let model = ui.get_pages();
    let row_count = model.row_count();
    if row_count == 0 {
        return;
    }
    let spec = inner.spec.lock().map(|state| *state).unwrap_or_default();
    let page_area_width = page_width(spec);
    let gap = ui.get_continuous_gap();
    let scale = spec.scale.clamp(1.0, CONTINUOUS_MAX_SCALE);
    let top = -ui.get_continuous_scroll_y();
    let (mut index, mut row_top) = {
        let Ok(mut window) = inner.continuous_window.lock() else {
            return;
        };
        if !force && window.initialized && (top - window.top).abs() < REFRESH_SCROLL_DELTA {
            return;
        }
        window.initialized = true;
        window.top = top;
        window.anchor
    };
    // 锚点校正：把 (index, row_top) 挪到包含内容顶部的那一行（滚动是连续的，通常只动一两行）
    while index + 1 < row_count && row_top + row_height(ui, index, page_area_width, gap) <= top {
        row_top += row_height(ui, index, page_area_width, gap);
        index += 1;
    }
    while index > 0 && row_top > top {
        index -= 1;
        row_top -= row_height(ui, index, page_area_width, gap);
    }

    let viewport_height = spec.continuous.1.max(64.0);
    let visible = (top, top + viewport_height);
    let window_range = (visible.0 - PREFETCH_MARGIN, visible.1 + PREFETCH_MARGIN);
    let mut cursor = row_top;
    for row in index..row_count {
        if cursor >= window_range.1 {
            break;
        }
        let Some(item) = model.row_data(row) else {
            break;
        };
        let ratio = if item.ratio > 0.01 { item.ratio } else { 1.4 };
        let row_h = if item.status == 2 {
            120.0
        } else {
            page_area_width * ratio + CONTINUOUS_ROW_INSET_Y + gap
        };
        if cursor + row_h > window_range.0 {
            let page = item.index.max(1) as u32;
            let page_area_height = (row_h - CONTINUOUS_ROW_INSET_Y).max(32.0);
            let display = (page_area_width, page_area_width * ratio);
            // 尺寸还没探测出来的页按默认比例（1.4）排版，先走整页交付拿真实比例
            let size_known = current
                .page_sizes
                .get(page.saturating_sub(1) as usize)
                .and_then(|size| *size)
                .is_some();
            if size_known
                && crate::reader::pages::continuous_page_is_long(
                    display,
                    scale,
                    spec.low_performance,
                )
            {
                schedule_row(
                    ui,
                    inner,
                    &current,
                    RowLayout {
                        page,
                        page_area_height,
                        row_top: cursor,
                        visible,
                        window: window_range,
                    },
                );
            } else if item.slices.row_count() > 0 {
                // 窗口宽度 / 比例变化后这一页可能不再是长页：清掉残留横带
                let mut cleared = item.clone();
                cleared.slices = empty_slices();
                model.set_row_data(row, cleared);
            }
        }
        cursor += row_h;
    }
    if let Ok(mut window) = inner.continuous_window.lock() {
        window.anchor = (index, row_top);
        window.content_window = window_range;
    }
}

/// 横带回投 → 摆进行（同一片只留一份，按 y 排序）。`region` 是页面区里的比例窗口。
pub(super) fn store_slice(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    page: u32,
    region: NormalizedRegion,
    image: Image,
) {
    // 滚动中晚到的旧横带直接丢：只收「上次重算的预取窗口」里的，行里的横带才有界。
    let Some(content_window) = inner
        .continuous_window
        .lock()
        .ok()
        .map(|window| window.content_window)
    else {
        return;
    };
    let Some(row_top) = row_top_near_anchor(ui, inner, page) else {
        return;
    };
    let spec = inner.spec.lock().map(|state| *state).unwrap_or_default();
    let ratio = ui
        .get_pages()
        .row_data(page.saturating_sub(1) as usize)
        .map(|item| if item.ratio > 0.01 { item.ratio } else { 1.4 })
        .unwrap_or(1.4);
    let area_height = page_width(spec) * ratio;
    let band_top = row_top + region.y * area_height;
    if band_top + region.height * area_height <= content_window.0 || band_top >= content_window.1 {
        return;
    }
    let model = ui.get_pages();
    let index = page.saturating_sub(1) as usize;
    let Some(mut item) = model.row_data(index) else {
        return;
    };
    if item.index != page as i32 {
        return;
    }
    let mut slices: Vec<ReaderSliceItem> = item
        .slices
        .iter()
        .filter(|slice| (slice.y - region.y).abs() > 1e-4)
        .collect();
    slices.push(ReaderSliceItem {
        y: region.y,
        height: region.height,
        image,
    });
    slices.sort_by(|left, right| {
        left.y
            .partial_cmp(&right.y)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    item.slices = ModelRc::new(VecModel::from(slices));
    model.set_row_data(index, item);
}

/// 空切片模型（新建行 / 清空残留时用）。
pub(super) fn empty_slices() -> ModelRc<ReaderSliceItem> {
    ModelRc::new(VecModel::from(Vec::<ReaderSliceItem>::new()))
}

/// 一行的行高（与 `reader.slint` 的行高公式一致：页面区宽 × 高宽比 + 内边距 + 页间距）。
fn row_height(ui: &ReaderWindow, index: usize, page_area_width: f32, gap: f32) -> f32 {
    let Some(item) = ui.get_pages().row_data(index) else {
        return page_area_width * 1.4 + CONTINUOUS_ROW_INSET_Y + gap;
    };
    if item.status == 2 {
        return 120.0;
    }
    let ratio = if item.ratio > 0.01 { item.ratio } else { 1.4 };
    page_area_width * ratio + CONTINUOUS_ROW_INSET_Y + gap
}

/// 页面行在内容坐标里的顶部：从上次的锚点出发最多走 [`MAX_ANCHOR_WALK`] 行，
/// 更远说明这次结果已经过期（返回 `None`，调用方直接丢掉）。
fn row_top_near_anchor(ui: &ReaderWindow, inner: &Arc<Inner>, page: u32) -> Option<f32> {
    const MAX_ANCHOR_WALK: usize = 8;
    let (anchor_index, anchor_top) = inner
        .continuous_window
        .lock()
        .ok()
        .map(|window| window.anchor)?;
    let spec = inner.spec.lock().map(|state| *state).unwrap_or_default();
    let page_area_width = page_width(spec);
    let gap = ui.get_continuous_gap();
    let target = page.saturating_sub(1) as usize;
    let (mut index, mut top) = (anchor_index, anchor_top);
    while index < target && index - anchor_index < MAX_ANCHOR_WALK {
        top += row_height(ui, index, page_area_width, gap);
        index += 1;
    }
    while index > target && anchor_index - index < MAX_ANCHOR_WALK {
        index -= 1;
        top -= row_height(ui, index, page_area_width, gap);
    }
    (index == target).then_some(top)
}

/// 一条长页行的排版上下文（内容坐标；`visible` / `window` 是 `(top, bottom)`）。
struct RowLayout {
    page: u32,
    page_area_height: f32,
    row_top: f32,
    visible: (f32, f32),
    window: (f32, f32),
}

/// 一页：按窗口算出需要的横带，裁掉窗口外的旧横带，再补请求缺的。
fn schedule_row(ui: &ReaderWindow, inner: &Arc<Inner>, current: &Current, layout: RowLayout) {
    let RowLayout {
        page,
        page_area_height,
        row_top,
        visible,
        window,
    } = layout;
    let band_count = (page_area_height / BAND_DISPLAY_HEIGHT).ceil().max(1.0) as usize;
    let first = ((window.0 - row_top).max(0.0) / BAND_DISPLAY_HEIGHT).floor() as usize;
    let last =
        (((window.1 - row_top).max(0.0) / BAND_DISPLAY_HEIGHT).ceil() as usize).min(band_count);
    let mut wanted: Vec<(NormalizedRegion, bool)> = Vec::new();
    for band in first..last {
        let y0 = band as f32 * BAND_DISPLAY_HEIGHT;
        let y1 = (y0 + BAND_DISPLAY_HEIGHT).min(page_area_height);
        if y1 <= y0 {
            continue;
        }
        let region = NormalizedRegion {
            x: 0.0,
            y: y0 / page_area_height,
            width: 1.0,
            height: (y1 - y0) / page_area_height,
        };
        // 整条带都在可见区里 = 当前屏（不参与预取过期丢弃），否则只是预取
        let on_screen = row_top + y0 >= visible.0 && row_top + y1 <= visible.1;
        wanted.push((region, !on_screen));
    }
    prune_slices(ui, page, row_top, page_area_height, window);
    for (region, prefetch) in wanted {
        request_band(ui, inner, current, page, region, prefetch);
    }
}

/// 行里只保留仍在窗口内的横带（内存有界：滚走的长页不会越攒越多）。
fn prune_slices(
    ui: &ReaderWindow,
    page: u32,
    row_top: f32,
    page_area_height: f32,
    window: (f32, f32),
) {
    let model = ui.get_pages();
    let index = page.saturating_sub(1) as usize;
    let Some(mut item) = model.row_data(index) else {
        return;
    };
    if item.index != page as i32 || item.slices.row_count() == 0 {
        return;
    }
    let total = item.slices.row_count();
    let keep: Vec<ReaderSliceItem> = item
        .slices
        .iter()
        .filter(|slice| {
            let y0 = row_top + slice.y * page_area_height;
            let y1 = y0 + slice.height * page_area_height;
            y1 > window.0 && y0 < window.1
        })
        .collect();
    if keep.len() == total {
        return;
    }
    item.slices = ModelRc::new(VecModel::from(keep));
    model.set_row_data(index, item);
}

/// 请求一条横带：内存缓存命中就直接摆上，否则按当前屏 / 预取提交渲染。
fn request_band(
    ui: &ReaderWindow,
    inner: &Arc<Inner>,
    current: &Current,
    page: u32,
    region: NormalizedRegion,
    prefetch: bool,
) {
    let spec_state = inner.spec.lock().map(|state| *state).unwrap_or_default();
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
        crop_borders: spec_state.crop_borders,
        region: Some(region),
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
    if let Some((image, _)) = cached_page(&key) {
        store_slice(ui, inner, page, region, image);
        return;
    }
    inner.pages.submit(Job {
        key,
        session: Arc::clone(&current.handle),
        pages: vec![page],
        spec,
        continuous: true,
        prefetch,
        request_id: 0,
    });
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// 会被连续预算（单边 2048 / 6M 像素）裁掉的页走切片；普通页不会。
    #[test]
    fn long_pages_take_the_slice_path() {
        let width = 1200.0;
        // 25000 高的长条页：整页交付必然被裁 → 切片
        let long_display = (width, width * (25000.0 / 800.0));
        assert!(crate::reader::pages::continuous_page_is_long(
            long_display,
            1.5,
            false
        ));
        // 普通页（1500×1500 物理像素）：预算内，不切片
        let normal_display = (1000.0, 1000.0);
        assert!(!crate::reader::pages::continuous_page_is_long(
            normal_display,
            1.5,
            false
        ));
        // 低性能模式预算 -30%：同一页（1500×1890）在低性能下超单边 1433 → 切片
        let medium_display = (1000.0, 1260.0);
        assert!(!crate::reader::pages::continuous_page_is_long(
            medium_display,
            1.5,
            false
        ));
        assert!(crate::reader::pages::continuous_page_is_long(
            medium_display,
            1.5,
            true
        ));
    }

    /// 切片调度的横带网格：首片从 0 开始、相邻片首尾相接、最后一片贴住页尾。
    #[test]
    fn band_grid_covers_the_page_without_gaps() {
        let area_height = 2500.0f32;
        let count = (area_height / BAND_DISPLAY_HEIGHT).ceil() as usize;
        assert_eq!(count, 3);
        let bands: Vec<(f32, f32)> = (0..count)
            .map(|band| {
                let y0 = band as f32 * BAND_DISPLAY_HEIGHT;
                let y1 = (y0 + BAND_DISPLAY_HEIGHT).min(area_height);
                (y0 / area_height, (y1 - y0) / area_height)
            })
            .collect();
        assert_eq!(bands[0].0, 0.0);
        for pair in bands.windows(2) {
            let (y, height) = pair[0];
            assert!(
                (y + height - pair[1].0).abs() < 1e-6,
                "相邻横带必须首尾相接"
            );
        }
        let (last_y, last_height) = *bands.last().unwrap();
        assert!(
            (last_y + last_height - 1.0).abs() < 1e-6,
            "最后一片应贴住页尾"
        );
    }
}
