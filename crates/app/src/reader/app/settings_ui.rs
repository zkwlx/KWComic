//! 阅读设置面板（`docs/06` READ-19 / READ-21 的界面侧）。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。每个 set_* / toggle_* 都是「改设置 → 落盘
//! （`App::update_setting`）→ 必要时把运行态同步过去」；真正的渲染参数应用在 `apply_settings`。

use super::*;

impl App {
    pub(super) fn apply_filters(self: &Rc<Self>) {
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

    pub(super) fn reset_filters(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_brightness(0.0);
        ui.set_contrast(0.0);
        ui.set_gamma(0.0);
        self.apply_filters();
    }

    /// 阅读背景（设置 `background.color`）：三档预设，写入设置后即时生效。
    pub(super) fn set_background(self: &Rc<Self>, index: i32) {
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
    pub(super) fn set_scaling(self: &Rc<Self>, index: i32) {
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
    pub(super) fn set_prefetch(self: &Rc<Self>, pages: i32) {
        let pages = pages.clamp(0, 8);
        if self.update_setting(
            SettingKey::PrefetchPages,
            SettingValue::Number(f64::from(pages)),
        ) {
            self.rerender();
        }
    }

    /// 图像内存预算（设置 `memoryBudgetMb`）：立即按新预算裁剪页面缓存。
    pub(super) fn set_memory_budget(self: &Rc<Self>, megabytes: i32) {
        let megabytes = megabytes.clamp(128, 8192);
        self.update_setting(
            SettingKey::MemoryBudgetMb,
            SettingValue::Number(f64::from(megabytes)),
        );
    }

    /// 低性能模式（设置 `lowPerformanceMode`）：交付分辨率 -30%、不做 Retina 超采样。
    pub(super) fn toggle_low_performance(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().low_performance_mode;
        if self.update_setting(SettingKey::LowPerformanceMode, SettingValue::Flag(next)) {
            self.rerender();
        }
    }

    /// 自动裁白边（`docs/06` READ-32）：开 / 关都要重渲染（交付尺寸会变）。
    pub(super) fn toggle_crop_borders(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().image_crop_borders;
        if self.update_setting(SettingKey::ImageCropBorders, SettingValue::Flag(next)) {
            self.rerender();
        }
    }

    /// 连续滚动呈现方式：0 = 普通（页间距 8px），1 = 条漫（无间距，READ-28）。
    pub(super) fn set_continuous_mode(self: &Rc<Self>, index: i32) {
        let name = if index == 1 { "webtoon" } else { "normal" };
        if self.update_setting(SettingKey::ContinuousMode, SettingValue::Text(name.into())) {
            self.rerender();
        }
    }

    /// 缩略图流预设：0 = stripe（默认），1 = overlapped（更大、带重叠）。
    pub(super) fn set_thumb_preset(self: &Rc<Self>, index: i32) {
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
    pub(super) fn toggle_thumb_software(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().thumbnail_flow_software;
        if self.update_setting(SettingKey::ThumbnailFlowSoftware, SettingValue::Flag(next)) {
            clear_thumb_cache();
            if let Some(ui) = self.ui.upgrade() {
                push_thumbs_for(&ui, &self.inner);
            }
        }
    }

    /// 外部 7z / unrar 后备（设置 `externalArchiveFallback`）：内置解压失败时调用系统工具。
    pub(super) fn toggle_external_archive_fallback(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().external_archive_fallback;
        self.update_setting(
            SettingKey::ExternalArchiveFallback,
            SettingValue::Flag(next),
        );
    }

    /// 磁盘交付缓存预算（设置 `pageCacheMb`；0 = 关闭并清空，docs/04 第 7.4 节）。
    pub(super) fn set_page_cache(self: &Rc<Self>, megabytes: i32) {
        let megabytes = megabytes.clamp(0, 8192);
        if self.update_setting(
            SettingKey::PageCacheMb,
            SettingValue::Number(f64::from(megabytes)),
        ) {
            self.refresh_cache_stats();
        }
    }

    pub(super) fn clear_page_cache(self: &Rc<Self>) {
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
    pub(super) fn refresh_cache_stats(self: &Rc<Self>) {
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
}
