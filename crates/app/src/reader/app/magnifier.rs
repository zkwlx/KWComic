//! 放大镜（`docs/06` READ-20）：镜片规格 + 「当前屏 × 倍数」的专属渲染请求。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。数据来源：`Inner.magnifier`（规格，会话内状态，
//! 与 Tauri 版一致不落 settings.json）与当前会话的页面 / 滤镜 / 旋转；消费方：Slint 侧的镜片。
//!
//! 交付走**切片**（`docs/17` #5 第一步）：只渲染「镜片中心 → 页面矩形」这一块
//! （区域 = 镜片 ÷ 倍数，见 [`magnifier_region`]），交付像素从「整页 × 倍数」降到
//! 「镜片 × 设备像素比」。指针移动不重渲染：切片罩得住就只挪镜片；挪出切片先退回
//! 「主图 × 倍数」的软图（位置永远跟手），停手后再取新切片（[`App::magnifier_follow_pointer`]）。
//!
//! 请求按 `prefetch = true` 投递——用户翻走之后渲染池会直接丢掉它，不占内存。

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
/// 指针离切片中心超过这么多逻辑像素就认为切片过期（镜片显示的必须是指针下的内容）。
const MAGNIFIER_REGION_TOLERANCE: f32 = 2.0;
/// 指针停手这么久之后才重取切片：移动中退回软图，不给渲染池灌请求。
const MAGNIFIER_REGION_SETTLE: Duration = Duration::from_millis(120);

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

/// 设置（`magnifier.shape` + `magnifier.ring`，`docs/03` §7.1）→ 镜片形状索引。
///
/// 形状索引与 Slint 侧同一口径：0 = 矩形，1 = 圆形，2 = 圆环（圆形 + 外环）。
pub(super) fn magnifier_shape_index(shape: &str, ring: bool) -> i32 {
    match shape {
        "circle" if ring => 2,
        "circle" => 1,
        _ => 0,
    }
}

/// 形状索引 →（`magnifier.shape`, `magnifier.ring`）；未知索引按矩形。
pub(super) fn magnifier_shape_setting(index: i32) -> (&'static str, bool) {
    match index {
        1 => ("circle", false),
        2 => ("circle", true),
        _ => ("rectangle", false),
    }
}

/// 设置里的默认值 → 会话初始规格（启动时用；面板改默认值也走同一换算）。
///
/// 尺寸 / 倍数按会话的有效范围收口（`[` / `]` 与 `⌥[` / `⌥]` 的边界一致），
/// 文件里手写的越界值不会让镜片跑出可用范围。
pub(super) fn magnifier_spec_from_settings(
    enabled: bool,
    shape: &str,
    ring: bool,
    width: f32,
    zoom: f32,
    edge_ease: bool,
) -> MagnifierSpec {
    MagnifierSpec {
        on: enabled,
        width: width.clamp(MAGNIFIER_MIN_SIZE, MAGNIFIER_MAX_SIZE),
        zoom: zoom.clamp(MAGNIFIER_MIN_ZOOM, MAGNIFIER_MAX_ZOOM),
        shape: magnifier_shape_index(shape, ring),
        edge_ease,
    }
}

/// 镜片内容区域（页面显示坐标，逻辑像素）：镜片中心 → 页面矩形。
///
/// 尺寸 = 镜片 ÷ 倍数（镜片里显示的正是页面上这么一块），位置以指针为中心；
/// 允许越出页面（`x` / `y` 为负、右下角超出显示尺寸）——越界部分交付透明像素，
/// 由镜片自己的背景透出来，与「指针到页面外」的既有观感一致。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MagnifierRegion {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
}

/// 计算镜片内容区域（纯函数）：`edge_ease` 时先把指针夹进页面。
pub(super) fn magnifier_region(
    cursor: (f32, f32),
    display: (f32, f32),
    lens: (f32, f32),
    zoom: f32,
    edge_ease: bool,
) -> MagnifierRegion {
    let zoom = zoom.clamp(0.25, 8.0);
    let width = lens.0 / zoom;
    let height = lens.1 / zoom;
    let center = if edge_ease {
        (
            cursor.0.clamp(0.0, display.0),
            cursor.1.clamp(0.0, display.1),
        )
    } else {
        cursor
    };
    MagnifierRegion {
        x: center.0 - width / 2.0,
        y: center.1 - height / 2.0,
        width,
        height,
    }
}

impl MagnifierRegion {
    fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// 归一化成渲染区域（见 `RenderSpec.region`）：相对主图显示尺寸；越界允许。
    fn to_source_region(self, display: (f32, f32)) -> NormalizedRegion {
        NormalizedRegion {
            x: self.x / display.0,
            y: self.y / display.1,
            width: self.width / display.0,
            height: self.height / display.1,
        }
    }

    /// 区域中心还贴着指针吗（不贴 = 切片已经不对，要退回软图重取）。
    fn covers(&self, cursor: (f32, f32)) -> bool {
        let center = self.center();
        (center.0 - cursor.0).abs() <= MAGNIFIER_REGION_TOLERANCE
            && (center.1 - cursor.1).abs() <= MAGNIFIER_REGION_TOLERANCE
    }
}

/// 指针在页面显示坐标里的位置（越界 = 页面外，交给 `edge_ease` 决定要不要夹住）。
fn pointer_in_page(ui: &ReaderWindow) -> (f32, f32) {
    (
        ui.get_magnifier_pointer_x() - ui.get_page_screen_x(),
        ui.get_magnifier_pointer_y() - ui.get_page_screen_y(),
    )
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

/// 放大镜的专属交付：渲染「指针周围那一块」（镜片中心 → 页面矩形）的清晰切片。
///
/// 渲染参数以**当前显示尺寸**为视口（`fit = 页面`）；交付只取镜片中心那一块
/// （`docs/17` #5 第一步），尺寸因此正好是镜片 × 设备像素比。
pub(super) fn request_magnifier_render(ui: &ReaderWindow, inner: &Arc<Inner>) {
    let spec = inner.magnifier.lock().map(|spec| *spec).unwrap_or_default();
    if !spec.on {
        if let Ok(mut slot) = inner.magnifier_key.lock() {
            *slot = None;
        }
        if let Ok(mut slot) = inner.magnifier_region.lock() {
            *slot = None;
        }
        ui.set_magnifier_ready(false);
        return;
    }
    let Some(current) = inner.state.lock().ok().and_then(|state| state.clone()) else {
        return;
    };
    if !matches!(current.layout.mode, ViewMode::Single | ViewMode::Double) {
        if let Ok(mut slot) = inner.magnifier_region.lock() {
            *slot = None;
        }
        ui.set_magnifier_ready(false);
        return;
    }
    let display = (ui.get_page_display_width(), ui.get_page_display_height());
    if display.0 < 16.0 || display.1 < 16.0 {
        // 主图还没交付：等 `apply_page_image` 之后再请求一次
        ui.set_magnifier_ready(false);
        return;
    }
    let region = magnifier_region(
        pointer_in_page(ui),
        display,
        (spec.width, spec.height()),
        spec.zoom,
        spec.edge_ease,
    );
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
        crop_borders: spec_state.crop_borders,
        region: Some(region.to_source_region(display)),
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
    if let Ok(mut slot) = inner.magnifier_region.lock() {
        *slot = Some(region);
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

impl App {
    /// 指针 / 页面一动就检查切片窗口是否还罩得住指针（由 `mark_activity` 调用）。
    ///
    /// 罩不住 → 退回「主图 × 倍数」的软图（位置永远跟手），停手后再取新切片：
    /// 移动中镜片跟随指针，停下（[`MAGNIFIER_REGION_SETTLE`]）就变清晰。
    pub(super) fn magnifier_follow_pointer(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if !ui.get_show_magnifier() {
            return;
        }
        let Some(region) = self
            .inner
            .magnifier_region
            .lock()
            .ok()
            .and_then(|slot| *slot)
        else {
            return;
        };
        if region.covers(pointer_in_page(&ui)) {
            return;
        }
        ui.set_magnifier_ready(false);
        // 在途结果不能再盖上来：它对应的是旧指针位置
        if let Ok(mut slot) = self.inner.magnifier_key.lock() {
            *slot = None;
        }
        let weak = self.ui.clone();
        let inner = Arc::clone(&self.inner);
        self._magnifier_region_timer.start(
            slint::TimerMode::SingleShot,
            MAGNIFIER_REGION_SETTLE,
            move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                request_magnifier_render(&ui, &inner);
            },
        );
    }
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

    /// 放大镜尺寸进一档（`[` / `]`，±40px，保持高宽比）。
    ///
    /// 切片的大小 = 镜片 ÷ 倍数（`docs/17` #5 第一步），所以尺寸一变要重取切片；
    /// 重取到之前先退回软图，镜片里不会出现「小镜片塞着大切片」的错位。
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
        if let Some(ui) = self.ui.upgrade() {
            request_magnifier_render(&ui, &self.inner);
        }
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
        // 边缘缓动决定区域中心（指针出页面时夹不夹），切片要按新规则重取
        if spec.on
            && let Some(ui) = self.ui.upgrade()
        {
            request_magnifier_render(&ui, &self.inner);
        }
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// 设置里的默认值（`docs/03` §7.1 `magnifier.*`）↔ 会话规格的换算。
    #[test]
    fn settings_defaults_convert_to_session_spec() {
        assert_eq!(magnifier_shape_index("rectangle", true), 0, "矩形忽略外环");
        assert_eq!(magnifier_shape_index("circle", false), 1);
        assert_eq!(
            magnifier_shape_index("circle", true),
            2,
            "圆环 = 圆形 + 外环"
        );
        assert_eq!(magnifier_shape_setting(0), ("rectangle", false));
        assert_eq!(magnifier_shape_setting(1), ("circle", false));
        assert_eq!(magnifier_shape_setting(2), ("circle", true));

        let spec = magnifier_spec_from_settings(true, "circle", true, 300.0, 3.5, false);
        assert!(spec.on);
        assert_eq!(spec.shape, 2);
        assert_eq!(spec.width, 300.0);
        assert_eq!(spec.zoom, 3.5);
        assert!(!spec.edge_ease);

        // 手写进 settings.json 的越界值收口到会话范围（[ / ] 与 ⌥[ / ⌥] 的边界）
        let clamped = magnifier_spec_from_settings(false, "rectangle", false, 999.0, 99.0, true);
        assert_eq!(clamped.width, MAGNIFIER_MAX_SIZE);
        assert_eq!(clamped.zoom, MAGNIFIER_MAX_ZOOM);
    }

    /// 镜片 220×160、倍数 2 → 区域 110×80，居中于指针。
    #[test]
    fn region_is_centered_on_the_pointer_and_sized_lens_over_zoom() {
        let region = magnifier_region((400.0, 300.0), (800.0, 1200.0), (220.0, 160.0), 2.0, true);
        assert_eq!(region.width, 110.0);
        assert_eq!(region.height, 80.0);
        assert_eq!(region.center(), (400.0, 300.0));
    }

    /// 边缘缓动：指针出页面时先把指针夹进页面，区域一半在页面外（交付补透明）。
    #[test]
    fn edge_ease_clamps_the_pointer_into_the_page() {
        let region = magnifier_region((-100.0, -50.0), (800.0, 1200.0), (220.0, 160.0), 2.0, true);
        assert_eq!(region.center(), (0.0, 0.0), "指针夹到页面左上角");
        assert_eq!((region.x, region.y), (-55.0, -40.0));
        // 关掉边缘缓动：区域跟着指针出页面
        let loose = magnifier_region((-100.0, -50.0), (800.0, 1200.0), (220.0, 160.0), 2.0, false);
        assert_eq!(loose.center(), (-100.0, -50.0));
    }

    /// 归一化：相对主图显示尺寸，越界允许（可以为负）。
    #[test]
    fn source_region_normalizes_against_the_page_display() {
        let region = magnifier_region((400.0, 300.0), (800.0, 1200.0), (220.0, 160.0), 2.0, true);
        assert_eq!(
            region.to_source_region((800.0, 1200.0)),
            NormalizedRegion {
                x: 345.0 / 800.0,
                y: 260.0 / 1200.0,
                width: 110.0 / 800.0,
                height: 80.0 / 1200.0,
            }
        );
        let corner = magnifier_region((0.0, 0.0), (800.0, 1200.0), (220.0, 160.0), 2.0, true);
        let normalized = corner.to_source_region((800.0, 1200.0));
        assert!(normalized.x < 0.0 && normalized.y < 0.0, "页面边角会越界");
    }

    /// 指针挪出容差就认为切片过期（要退回软图重取）。
    #[test]
    fn covers_only_near_the_pointer() {
        let region = magnifier_region((400.0, 300.0), (800.0, 1200.0), (220.0, 160.0), 2.0, true);
        assert!(region.covers((400.0, 300.0)));
        assert!(region.covers((401.0, 299.0)));
        assert!(!region.covers((405.0, 300.0)));
        assert!(!region.covers((400.0, 303.0)));
    }
}
