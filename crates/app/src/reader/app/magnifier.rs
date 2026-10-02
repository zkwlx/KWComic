//! 放大镜（`docs/06` READ-20）：镜片规格 + 「当前屏 × 倍数」的专属渲染请求。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。数据来源：`Inner.magnifier`（规格，会话内状态，
//! 与 Tauri 版一致不落 settings.json）与当前会话的页面 / 滤镜 / 旋转；消费方：Slint 侧的镜片。
//!
//! 指针移动不重渲染（Slint 侧只挪镜片）；翻页 / 缩放 / 滤镜 / 倍数变化才重新请求，
//! 且按 `prefetch = true` 投递——用户翻走之后渲染池会直接丢掉它，不占内存。

use super::*;

/// 镜片尺寸 / 倍数范围与步进（与 Tauri 版一致）。
pub(super) const MAGNIFIER_MIN_SIZE: f32 = 120.0;
pub(super) const MAGNIFIER_MAX_SIZE: f32 = 420.0;
pub(super) const MAGNIFIER_SIZE_STEP: f32 = 40.0;
pub(super) const MAGNIFIER_MIN_ZOOM: f32 = 1.5;
pub(super) const MAGNIFIER_MAX_ZOOM: f32 = 8.0;
pub(super) const MAGNIFIER_ZOOM_STEP: f32 = 0.5;
const MAGNIFIER_DEFAULT_WIDTH: f32 = 220.0;
const MAGNIFIER_DEFAULT_ZOOM: f32 = 2.0;
/// 低性能模式下放大镜的尺寸上限（超过就自动缩小，见 `docs/04` 内存策略）。
pub(super) const MAGNIFIER_LOW_PERF_MAX_WIDTH: f32 = 160.0;
/// 镜片高 / 宽（默认 220×160）。
const MAGNIFIER_ASPECT: f32 = 160.0 / 220.0;
/// 放大镜专属渲染在 [`RenderKey::purpose`] 里的取值。
const MAGNIFIER_PURPOSE: u8 = 3;

/// 放大镜规格（READ-20）。会话内状态：与 Tauri 版一致不落 settings.json。
#[derive(Clone, Copy, Debug)]
pub(super) struct MagnifierSpec {
    pub(super) on: bool,
    /// 镜片宽度（逻辑像素）；高度按 [`MAGNIFIER_ASPECT`] 算。
    pub(super) width: f32,
    pub(super) zoom: f32,
    /// 0 = 矩形，1 = 圆形，2 = 圆环（圆形 + 外环）。
    pub(super) shape: i32,
    /// 指针到页面外时是否把放大区域夹在页面边界内（`docs/06` 的边缘缓动）。
    pub(super) edge_ease: bool,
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
    pub(super) fn height(&self) -> f32 {
        (self.width * MAGNIFIER_ASPECT).round()
    }
}

/// 把规格写进 Slint 属性（显隐 / 尺寸 / 倍数 / 形状 / 边缘缓动）。
pub(super) fn push_magnifier_ui(ui: &ReaderWindow, spec: &MagnifierSpec) {
    ui.set_show_magnifier(spec.on);
    ui.set_magnifier_width(spec.width);
    ui.set_magnifier_height(spec.height());
    ui.set_magnifier_zoom(spec.zoom);
    ui.set_magnifier_shape(spec.shape);
    ui.set_magnifier_edge_ease(spec.edge_ease);
}

/// 放大镜的专属交付：把「当前这一屏」按倍数渲染成一张更清晰的图。
///
/// 渲染参数以**当前显示尺寸**为视口（`fit = 页面`），交付尺寸因此正好是显示尺寸 × 倍数。
pub(super) fn request_magnifier_render(ui: &ReaderWindow, inner: &Arc<Inner>) {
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

/// 放大镜的开关、尺寸、倍数、形状与边缘缓动（`App` 的方法：只改规格 / 属性并请求专属渲染）。
impl App {
    pub(super) fn toggle_magnifier(self: &Rc<Self>) {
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
    pub(super) fn update_magnifier(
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
    pub(super) fn magnifier_size(self: &Rc<Self>, delta: f32) {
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
    pub(super) fn magnifier_zoom_step(self: &Rc<Self>, delta: f32) {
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
    pub(super) fn set_magnifier_shape(self: &Rc<Self>, shape: i32) {
        self.update_magnifier(|spec| spec.shape = shape.clamp(0, 2));
    }

    /// 放大镜边缘缓动开关（设置面板用）。
    pub(super) fn toggle_magnifier_edge_ease(self: &Rc<Self>) {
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
}
