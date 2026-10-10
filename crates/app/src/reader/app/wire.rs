//! Slint 回调接线表（`crates/app/src/reader/app.rs` 的子模块）。
//!
//! 唯一职责：把 `ReaderWindow` 的 callback / 属性变化接到 `App` 的方法上——
//! 这里不写业务逻辑（回调里只改属性或转调 `App` 的方法），
//! 所以单独成文件，读代码时一眼能看出「界面上有哪些入口」。

use super::*;

impl App {
    pub(super) fn wire(self: &Rc<Self>, ui: &ReaderWindow) {
        let this = Rc::clone(self);
        ui.on_open_file(move || this.pick_file());

        let this = Rc::clone(self);
        ui.on_open_in_new_window(move || this.pick_file_for_new_window());

        let this = Rc::clone(self);
        ui.on_open_path(move |path| this.open_path(PathBuf::from(path.to_string()), None, None));

        let this = Rc::clone(self);
        ui.on_open_recent_entry(move |path, missing| {
            this.open_recent_entry(path.to_string(), missing);
        });

        // 从最近列表移除一条（只删展示记录；进度/书签保留，docs/06 READ-02）
        let this = Rc::clone(self);
        ui.on_remove_recent_entry(move |hash| {
            this.remove_recent_entry(hash.to_string());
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
        ui.on_open_jump_dialog(move || this.open_jump_dialog());

        let this = Rc::clone(self);
        ui.on_confirm_jump(move || this.confirm_jump());

        let this = Rc::clone(self);
        ui.on_confirm_password(move || this.confirm_password());

        let this = Rc::clone(self);
        ui.on_cancel_password(move || this.cancel_password());

        let this = Rc::clone(self);
        ui.on_jump_to_first(move || this.jump_to_first());

        let this = Rc::clone(self);
        ui.on_cancel_jump(move || this.close_jump_dialog());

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
        ui.on_toggle_toolbar(move || this.toggle_toolbar_visibility());

        // 页面区点击区域（docs/06 READ-12）：单击按分区翻页 / 切工具栏，双击切换缩放
        let this = Rc::clone(self);
        ui.on_page_clicked(move |fraction| this.page_clicked(fraction));

        let this = Rc::clone(self);
        ui.on_page_double_clicked(move || this.page_double_clicked());

        let this = Rc::clone(self);
        ui.on_toggle_fullscreen(move || this.toggle_fullscreen());

        let this = Rc::clone(self);
        ui.on_ui_activity(move || this.mark_activity());

        // 快捷键（docs/17 #6）：裸键由 Rust 按设置路由；编辑器只上报按键文本
        let this = Rc::clone(self);
        ui.on_try_shortcut(move |text, input_focused| {
            this.try_shortcut(text.as_str(), input_focused)
        });
        let this = Rc::clone(self);
        ui.on_open_shortcuts(move || this.open_shortcuts_dialog());
        let this = Rc::clone(self);
        ui.on_close_shortcuts(move || this.close_shortcuts_dialog());
        let this = Rc::clone(self);
        ui.on_record_shortcut(move |id| this.record_shortcut(id.to_string()));
        let this = Rc::clone(self);
        ui.on_reset_shortcut(move |id| this.reset_shortcut(id.to_string()));
        let this = Rc::clone(self);
        ui.on_reset_all_shortcuts(move || this.reset_all_shortcuts());
        let this = Rc::clone(self);
        ui.on_recorded_shortcut(move |text| {
            this.record_shortcut_key(text.as_str());
        });

        // 全屏顶部热区（用户 2026-10-04）：指针顶到屏幕最上沿时临时唤出工具栏
        let this = Rc::clone(self);
        ui.on_hot_zone_reached(move || this.reveal_toolbar_from_hot_zone());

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
        ui.on_toggle_crop_borders(move || this.toggle_crop_borders());

        // 跨页拆分（READ-32 附）
        let this = Rc::clone(self);
        ui.on_toggle_split_wide_pages(move || this.toggle_split_wide_pages());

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
        ui.on_add_named_bookmark(move |name| this.add_named_bookmark(name));
        let this = Rc::clone(self);
        ui.on_save_named_bookmark(move |index, name| this.save_named_bookmark(index, name));
        let this = Rc::clone(self);
        ui.on_cancel_named_bookmark_rename(move || this.cancel_named_bookmark_rename());
        let this = Rc::clone(self);
        ui.on_jump_named_bookmark(move |index| this.jump_named_bookmark(index));
        let this = Rc::clone(self);
        ui.on_begin_named_bookmark_rename(move |index| this.begin_named_bookmark_rename(index));
        let this = Rc::clone(self);
        ui.on_delete_named_bookmark(move |index| this.delete_named_bookmark(index));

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

        // 连续模式滚动：长页按滚动位置补 / 裁纵向切片（docs/17 #5 第二步）
        let this = Rc::clone(self);
        ui.on_continuous_scrolled(move || {
            eprintln!("DBG continuous-scrolled");
            if let Some(ui) = this.ui.upgrade() {
                slices::refresh(&ui, &this.inner, false);
            }
        });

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

        // 无痕阅读（READ-31）：菜单 / 右键菜单 / 调整面板共用
        let this = Rc::clone(self);
        ui.on_toggle_incognito(move || this.toggle_incognito());

        let this = Rc::clone(self);
        ui.on_toggle_wide_page(move || this.toggle_wide_page());

        let this = Rc::clone(self);
        ui.on_set_book_pinned(move |pinned| this.set_book_pinned(pinned));

        let this = Rc::clone(self);
        ui.on_magnifier_size(move |delta| this.magnifier_size(delta as f32));

        let this = Rc::clone(self);
        ui.on_magnifier_zoom_step(move |delta| this.magnifier_zoom_step(delta as f32 / 10.0));

        let this = Rc::clone(self);
        ui.on_set_magnifier_shape(move |shape| this.set_magnifier_shape(shape));

        let this = Rc::clone(self);
        ui.on_toggle_magnifier_edge_ease(move || this.toggle_magnifier_edge_ease());

        // 放大镜默认值（docs/03 §7.1 `magnifier.*`）：写 settings.json + 同步本次会话
        let this = Rc::clone(self);
        ui.on_toggle_magnifier_default_enabled(move || this.toggle_magnifier_default_enabled());

        let this = Rc::clone(self);
        ui.on_set_magnifier_default_shape(move |shape| this.set_magnifier_default_shape(shape));

        let this = Rc::clone(self);
        ui.on_magnifier_default_size(move |delta| this.magnifier_default_size(delta as f32));

        let this = Rc::clone(self);
        ui.on_magnifier_default_zoom_step(move |delta| {
            this.magnifier_default_zoom_step(delta as f32)
        });

        let this = Rc::clone(self);
        ui.on_toggle_magnifier_default_edge_ease(move || this.toggle_magnifier_default_edge_ease());

        // 单实例开关（reader.singleInstance）：只写设置，下次启动生效
        let this = Rc::clone(self);
        ui.on_toggle_single_instance(move || this.toggle_single_instance());

        // 启动检查更新（updates.checkOnStart）：只写设置
        let this = Rc::clone(self);
        ui.on_toggle_check_on_start(move || this.toggle_check_on_start());

        // 界面语言（docs/07 §7）：只写设置，重启后生效
        let this = Rc::clone(self);
        ui.on_set_language(move |index| this.set_language_mode(index));

        let this = Rc::clone(self);
        ui.on_set_mouse_mode(move |index| this.set_mouse_mode(index));

        let this = Rc::clone(self);
        ui.on_request_thumb(move |page| this.request_thumb(page.max(1) as u32));

        let this = Rc::clone(self);
        ui.on_toggle_thumbs(move || this.toggle_thumbs());

        let this = Rc::clone(self);
        ui.on_toggle_outline(move || {
            if let Some(ui) = this.ui.upgrade() {
                let show = !ui.get_show_outline();
                ui.set_show_outline(show);
                if show {
                    ui.set_show_thumbs(false);
                    ui.set_show_settings(false);
                    ui.set_show_problems(false);
                    push_outline_for(&ui, &this.inner);
                }
            }
        });

        let this = Rc::clone(self);
        ui.on_toggle_settings(move || {
            if let Some(ui) = this.ui.upgrade() {
                let show = !ui.get_show_settings();
                ui.set_show_settings(show);
                if show {
                    ui.set_show_thumbs(false);
                    ui.set_show_outline(false);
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
                    ui.set_show_thumbs(false);
                    ui.set_show_outline(false);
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
}
