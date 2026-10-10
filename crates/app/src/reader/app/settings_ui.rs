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
        // 「只对本书生效」（READ-29 附）：固定过的书写这本书，不碰全局设置。
        if let Some(current) = self.current()
            && current.book_overrides.pinned
        {
            let mut overrides = current.book_overrides;
            overrides.crop_borders = !overrides.crop_borders;
            self.persist_book_overrides(&current, overrides);
            self.apply_book_display_flags();
            return;
        }
        let next = !self.settings.borrow().value().image_crop_borders;
        if self.update_setting(SettingKey::ImageCropBorders, SettingValue::Flag(next)) {
            self.rerender();
        }
    }

    /// 跨页拆分（`docs/06` READ-32 附）：单页模式下横向页按左右两半显示。
    ///
    /// 开关变化回到整页（避免停在上一次的半页），并重渲染。
    pub(super) fn toggle_split_wide_pages(self: &Rc<Self>) {
        // 「只对本书生效」同上：固定过的书写这本书。
        if let Some(current) = self.current()
            && current.book_overrides.pinned
        {
            let mut overrides = current.book_overrides;
            overrides.split_wide_pages = !overrides.split_wide_pages;
            self.persist_book_overrides(&current, overrides);
            self.set_page_half(0);
            self.apply_book_display_flags();
            return;
        }
        let next = !self.settings.borrow().value().image_split_wide_pages;
        if self.update_setting(SettingKey::ImageSplitWidePages, SettingValue::Flag(next)) {
            self.set_page_half(0);
            self.rerender();
        }
    }

    /// 「只对本书生效」开关（`docs/06` READ-29 附）。
    ///
    /// 开：把当前有效的显示设置（模式 / 方向 / 封面单页 / 裁白边 / 拆分宽页）固定到这本书——
    /// 之后这些设置的修改只写本书，重开本书时优先于全局偏好。
    /// 关：恢复跟随全局（版式与裁边 / 拆分立即按全局重排），固定标记清除。
    pub(super) fn set_book_pinned(self: &Rc<Self>, pinned: bool) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(mut current) = self.current() else {
            ui.set_book_pinned(false);
            return;
        };
        if current.book_overrides.pinned == pinned {
            return;
        }
        if pinned {
            // 固定当前有效值（此刻还跟随全局，裁边 / 拆分取全局设置）
            let settings_value = self.settings.borrow().value().clone();
            let overrides = BookOverrides {
                pinned: true,
                crop_borders: settings_value.image_crop_borders,
                split_wide_pages: settings_value.image_split_wide_pages,
            };
            self.persist_book_overrides(&current, overrides);
            ui.set_book_pinned(true);
            toast_async(
                &self.ui,
                crate::tr!("已固定到本书：显示设置的修改只写这一本"),
            );
            return;
        }
        // 关闭：先清标记，再按全局偏好把版式 / 裁边 / 拆分恢复过来
        let overrides = BookOverrides {
            pinned: false,
            ..current.book_overrides
        };
        current.book_overrides = overrides;
        self.persist_book_overrides(&current, overrides);
        let (global_mode, global_direction, global_cover_single) = {
            let settings_value = self.settings.borrow().value().clone();
            (
                parse_view_mode(&settings_value.view_mode).unwrap_or(current.layout.mode),
                parse_reading_direction(&settings_value.reading_direction)
                    .unwrap_or(current.layout.direction),
                settings_value.show_cover_single,
            )
        };
        self.set_mode(mode_index(global_mode));
        self.set_direction(direction_index(global_direction));
        self.set_cover_single(global_cover_single);
        // 裁边 / 拆分：apply_settings 会按「未固定」用全局值写 spec 与 UI
        self.apply_settings();
        self.set_page_half(0);
        ui.set_book_pinned(false);
        self.rerender();
        toast_async(&self.ui, crate::tr!("已恢复跟随全局设置"));
    }

    /// 把逐书固定设置写进应用状态与会话状态库（`docs/06` READ-29 附）。
    fn persist_book_overrides(self: &Rc<Self>, current: &Current, overrides: BookOverrides) {
        if let Ok(mut slot) = self.inner.state.lock()
            && let Some(stored) = slot.as_mut()
            && stored.id == current.id
        {
            stored.book_overrides = overrides;
        }
        let manager = Arc::clone(&self.inner.manager);
        let id = current.id.clone();
        std::thread::spawn(move || {
            if let Err(error) = manager.set_book_overrides(&id, overrides) {
                tracing::warn!(%error, "逐书显示设置没写进状态库（不影响阅读）");
            }
        });
    }

    /// 固定状态变化后把裁边 / 拆分的有效值写进渲染参数与界面，并按需重渲染。
    fn apply_book_display_flags(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let crop_borders = self.effective_crop_borders();
        let split_wide_pages = self.effective_split_wide_pages();
        if let Ok(mut spec) = self.inner.spec.lock() {
            spec.crop_borders = crop_borders;
        }
        ui.set_crop_borders(crop_borders);
        ui.set_split_wide_pages(split_wide_pages);
        self.rerender();
    }

    /// 当前书的有效「自动裁白边」：固定过的书用书里的值，否则跟随全局设置。
    fn effective_crop_borders(self: &Rc<Self>) -> bool {
        match self.current() {
            Some(current) if current.book_overrides.pinned => current.book_overrides.crop_borders,
            _ => self.settings.borrow().value().image_crop_borders,
        }
    }

    /// 当前书的有效「拆分宽页」：固定过的书用书里的值，否则跟随全局设置。
    fn effective_split_wide_pages(self: &Rc<Self>) -> bool {
        match self.current() {
            Some(current) if current.book_overrides.pinned => {
                current.book_overrides.split_wide_pages
            }
            _ => self.settings.borrow().value().image_split_wide_pages,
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

    /// 放大镜默认值（`docs/03` §7.1 `magnifier.*`）：写 settings.json，同时同步本次会话的镜片
    ///（改完立刻能看到效果），下次启动也按它初始化。
    pub(super) fn toggle_magnifier_default_enabled(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().magnifier_enabled;
        if !self.update_setting(SettingKey::MagnifierEnabled, SettingValue::Flag(next)) {
            return;
        }
        // 立即同步本次会话：复用会话开关的模式 / 低性能守卫（无漫画时它会自己关回去）
        let session_on = self
            .inner
            .magnifier
            .lock()
            .map(|spec| spec.on)
            .unwrap_or(false);
        if session_on != next {
            self.toggle_magnifier();
        }
    }

    /// 默认形状：0 = 矩形，1 = 圆形，2 = 圆环（= `circle` + 外环，写 `shape` 与 `ring` 两个键）。
    pub(super) fn set_magnifier_default_shape(self: &Rc<Self>, index: i32) {
        let (shape, ring) = magnifier::magnifier_shape_setting(index);
        if !self.update_setting(
            SettingKey::MagnifierShape,
            SettingValue::Text(shape.to_string()),
        ) {
            return;
        }
        if !self.update_setting(SettingKey::MagnifierRing, SettingValue::Flag(ring)) {
            return;
        }
        self.update_magnifier(|spec| spec.shape = index.clamp(0, 2));
    }

    /// 默认尺寸（±40 px，120–420）：写入设置并同步当前镜片。
    pub(super) fn magnifier_default_size(self: &Rc<Self>, delta: f32) {
        let current = self.settings.borrow().value().magnifier_width;
        let step = if delta < 0.0 {
            -magnifier::MAGNIFIER_SIZE_STEP
        } else {
            magnifier::MAGNIFIER_SIZE_STEP
        };
        let next =
            (current + step).clamp(magnifier::MAGNIFIER_MIN_SIZE, magnifier::MAGNIFIER_MAX_SIZE);
        if !self.update_setting(
            SettingKey::MagnifierWidth,
            SettingValue::Number(f64::from(next)),
        ) {
            return;
        }
        let Some(spec) = self.update_magnifier(|spec| spec.width = next) else {
            return;
        };
        // 切片大小 = 镜片 ÷ 倍数：尺寸变了要重取（与会话的 `magnifier_size` 同一规则）
        if spec.on
            && let Some(ui) = self.ui.upgrade()
        {
            magnifier::request_magnifier_render(&ui, &self.inner);
        }
    }

    /// 默认倍数（`delta` 以 0.1× 为单位，1.5–8）：写入设置并同步当前镜片。
    pub(super) fn magnifier_default_zoom_step(self: &Rc<Self>, delta: f32) {
        let current = self.settings.borrow().value().magnifier_zoom as f32;
        let stepped = ((current * 10.0 + delta).round() / 10.0)
            .clamp(magnifier::MAGNIFIER_MIN_ZOOM, magnifier::MAGNIFIER_MAX_ZOOM);
        if !self.update_setting(
            SettingKey::MagnifierZoom,
            SettingValue::Number(f64::from(stepped)),
        ) {
            return;
        }
        let Some(spec) = self.update_magnifier(|spec| spec.zoom = stepped) else {
            return;
        };
        if spec.on
            && let Some(ui) = self.ui.upgrade()
        {
            magnifier::request_magnifier_render(&ui, &self.inner);
        }
    }

    /// 默认边缘缓动：写入设置并同步当前镜片（切片按新规则重取）。
    pub(super) fn toggle_magnifier_default_edge_ease(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().magnifier_edge_ease;
        if !self.update_setting(SettingKey::MagnifierEdgeEase, SettingValue::Flag(next)) {
            return;
        }
        let Some(spec) = self.update_magnifier(|spec| spec.edge_ease = next) else {
            return;
        };
        if spec.on
            && let Some(ui) = self.ui.upgrade()
        {
            magnifier::request_magnifier_render(&ui, &self.inner);
        }
    }

    /// 单实例开关（`reader.singleInstance`，`docs/17` #23）：只写设置——打开通道在进程启动时
    /// 绑定，所以下次启动才生效；给用户一条说明性的 toast。
    pub(super) fn toggle_single_instance(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().single_instance;
        if !self.update_setting(SettingKey::SingleInstance, SettingValue::Flag(next)) {
            return;
        }
        set_status_toast(
            &self.ui,
            if next {
                crate::tr!("单实例：开（下次启动生效：重复打开会复用同一窗口）")
            } else {
                crate::tr!("单实例：关（下次启动生效：每次打开都新开一个阅读器）")
            },
        );
    }

    /// 启动检查更新（`updates.checkOnStart`）：只查 GitHub Releases 的最新 tag 并提示，
    /// 下次启动生效（`reader::run` 在窗口显示后读这个开关）。
    pub(super) fn toggle_check_on_start(self: &Rc<Self>) {
        let next = !self.settings.borrow().value().check_on_start;
        if !self.update_setting(SettingKey::CheckOnStart, SettingValue::Flag(next)) {
            return;
        }
        set_status_toast(
            &self.ui,
            if next {
                crate::tr!("启动时检查更新：开（只提示新版本，不下载）")
            } else {
                crate::tr!("启动时检查更新：关")
            },
        );
    }

    /// 界面语言（`docs/07` §7 / `docs/17` #23）：只落盘 + 提示重启——Slint 的翻译是全局的
    /// （`select_bundled_translation`），运行时切换要重建窗口，下次启动由 `i18n::apply` 生效。
    pub(super) fn set_language_mode(self: &Rc<Self>, index: i32) {
        let language = crate::i18n::Language::from_index(index);
        match crate::i18n::set_language(&mut self.settings.borrow_mut(), language) {
            Ok(()) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_language_mode(language.index());
                }
                set_status_toast(
                    &self.ui,
                    crate::tr!("界面语言已保存，重启后生效").to_string(),
                );
            }
            Err(error) => set_status_toast(&self.ui, crate::tr!("设置未保存：{}", error)),
        }
    }

    /// 鼠标模式（`docs/06` READ-12）：0 = clickZones（点左右半边 / 中间条），1 = buttons（左键只拖拽）。
    pub(super) fn set_mouse_mode(self: &Rc<Self>, index: i32) {
        let name = if index == 1 { "buttons" } else { "clickZones" };
        self.update_setting(SettingKey::MouseMode, SettingValue::Text(name.to_string()));
    }
}
