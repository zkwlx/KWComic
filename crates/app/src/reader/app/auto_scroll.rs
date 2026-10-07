//! 自动滚动（`docs/06` READ-21）：四方向、0.5–8× 速度、滚轮 / 按键暂停。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。滚动由每帧节拍驱动（`AUTO_SCROLL_TICK`），
//! UI 线程只改 `content-y`；到末尾自动停止，低性能模式下禁用。

use super::*;

pub(super) const DEFAULT_AUTO_SCROLL_SPEED: f32 = 1.0;
pub(super) const AUTO_SCROLL_TICK: std::time::Duration = std::time::Duration::from_millis(16);
pub(super) const AUTO_SCROLL_BASE_PX_PER_SEC: f32 = 90.0;
pub(super) const AUTO_SCROLL_MIN_SPEED: f32 = 0.5;
pub(super) const AUTO_SCROLL_MAX_SPEED: f32 = 8.0;

impl App {
    pub(super) fn toggle_auto_scroll(self: &Rc<Self>) {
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
    pub(super) fn set_auto_scroll_speed(self: &Rc<Self>, speed: f32) {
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

    /// 连续模式的内容总高（逻辑像素）：`Σ(页宽 × 高宽比 + 行内边距 + 间距)`——用于判断「到末尾」。
    pub(super) fn auto_scroll_content_height(self: &Rc<Self>, ui: &ReaderWindow) -> f32 {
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
                width * ratio + CONTINUOUS_ROW_INSET_Y + gap
            };
            total += row;
        }
        total
    }

    /// 自动滚动的定时器：每 ≈16ms 推进 `content-y`；到末尾自动停止并提示。
    pub(super) fn start_auto_scroll_timer(self: &Rc<Self>) {
        let weak = self.ui.clone();
        let app = Rc::clone(self);
        self._auto_scroll_timer
            .start(slint::TimerMode::Repeated, AUTO_SCROLL_TICK, move || {
                if !app.auto_scroll.get() {
                    return;
                }
                let Some(ui) = weak.upgrade() else { return };
                // 切走模式 / 换书：自动停止
                if ui.get_mode_index()
                    != super::mode_index(comic_reader_core::layout::ViewMode::Continuous)
                    || !ui.get_has_comic()
                {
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
                    super::slices::refresh(&ui, &app.inner, false);
                    set_status_toast(&app.ui, crate::tr!("自动滚动：已到末尾"));
                    return;
                }
                app.auto_scroll_step.set(true);
                ui.set_continuous_scroll_y(next);
                app.auto_scroll_step.set(false);
                // 程序化滚动不会触发 UI 的 `continuous-scrolled`：这里手动补一次切片窗口重算
                super::slices::refresh(&ui, &app.inner, false);
            });
    }
}
