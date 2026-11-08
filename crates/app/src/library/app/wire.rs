//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：Slint 回调接线（wire）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::author_archive::*;
use super::corrupt;
use super::delete::*;
use super::duplicates::*;
use super::folders::*;
use super::maintenance::*;
use super::organize::*;
use super::refresh::*;
use super::rows::*;
use super::scan::*;
use super::sidebar::*;
use super::sidebar_tree::*;
use super::*;

impl App {
    pub(super) fn wire(self: &Rc<Self>, ui: &AppWindow) {
        let this = Rc::clone(self);
        ui.on_open_library(move || this.pick_folder(false));

        let this = Rc::clone(self);
        ui.on_set_theme_mode(move |index| this.set_theme_mode(index));

        // 自定义主题编辑器（docs/07 §6.2）：草稿只在内存里，点「保存」才落盘
        let this = Rc::clone(self);
        ui.on_set_theme_custom_based(move |index| this.set_theme_editor_based(index));

        let this = Rc::clone(self);
        ui.on_edit_theme_token(move |index, text| this.edit_theme_token(index, text.to_string()));

        let this = Rc::clone(self);
        ui.on_save_theme_custom(move || this.save_custom_theme());

        let this = Rc::clone(self);
        ui.on_clear_theme_custom(move || this.clear_custom_theme());

        let this = Rc::clone(self);
        ui.on_set_language(move |index| this.set_language_mode(index));

        let this = Rc::clone(self);
        ui.on_set_third_party(move |template| {
            this.set_third_party_template(template.to_string());
        });

        let this = Rc::clone(self);
        ui.on_open_third_party(move |comic_id| this.open_third_party(comic_id));

        // 搜索语法帮助：把示例填进搜索框（走与输入框同一条 search_changed 链路）
        let this = Rc::clone(self);
        ui.on_use_search_example(move |example| {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_search_text(example.clone());
            }
            this.search_changed(example.to_string());
        });

        // 导航历史（LIB-38）
        let this = Rc::clone(self);
        ui.on_go_back(move || this.go_back());

        let this = Rc::clone(self);
        ui.on_go_forward(move || this.go_forward());

        let this = Rc::clone(self);
        ui.on_edit_metadata(move |comic_id| this.open_metadata_editor(comic_id as i64));

        let this = Rc::clone(self);
        ui.on_save_metadata(move |writeback| this.save_metadata(writeback));

        let this = Rc::clone(self);
        ui.on_close_meta_editor(move || this.close_metadata_editor());

        let this = Rc::clone(self);
        ui.on_request_delete_metadata(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_meta_confirm_delete(true);
            }
        });

        let this = Rc::clone(self);
        ui.on_confirm_delete_metadata(move || this.delete_metadata());

        let this = Rc::clone(self);
        ui.on_cancel_delete_metadata(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_meta_confirm_delete(false);
            }
        });

        let this = Rc::clone(self);
        ui.on_export_metadata(move || this.export_metadata());

        let this = Rc::clone(self);
        ui.on_export_progress(move || this.export_progress());

        let this = Rc::clone(self);
        ui.on_import_progress(move || this.import_progress());

        // ── Comic Vine 三步向导（LIB-24） ──
        let this = Rc::clone(self);
        ui.on_open_comicvine(move |comic_id| this.open_comicvine(comic_id as i64));

        // ── 「继续阅读」横幅（LIB-17） ──
        let this = Rc::clone(self);
        ui.on_continue_reading(move |comic_id| this.continue_reading(comic_id as i64));

        let this = Rc::clone(self);
        ui.on_hide_on_deck(move || this.hide_on_deck());

        let this = Rc::clone(self);
        ui.on_toggle_on_deck(move || this.toggle_on_deck());

        // 网络功能开关（设置面板）：关掉后不显示 Comic Vine 入口、不发请求
        let this = Rc::clone(self);
        ui.on_set_network_enabled(move |enabled| this.set_network_enabled(enabled));

        let this = Rc::clone(self);
        ui.on_set_update_on_startup(move |enabled| this.set_update_on_startup(enabled));

        let this = Rc::clone(self);
        ui.on_set_check_on_start(move |enabled| this.set_check_on_start(enabled));

        let this = Rc::clone(self);
        ui.on_set_scan_schedule(move |schedule| this.set_scan_schedule(schedule.to_string()));

        let this = Rc::clone(self);
        ui.on_set_scan_interval(move |text| this.set_scan_interval(text.to_string()));

        let this = Rc::clone(self);
        ui.on_set_scan_daily_time(move |text| this.set_scan_daily_time(text.to_string()));

        // ── 智能列表 / 保存的搜索（docs/17 #4） ──
        let this = Rc::clone(self);
        ui.on_open_smart_lists(move || this.open_smart_lists());

        let this = Rc::clone(self);
        ui.on_close_smart_lists(move || this.close_smart_lists());

        let this = Rc::clone(self);
        ui.on_save_smart_list(move |name| this.save_smart_list(name.to_string()));

        let this = Rc::clone(self);
        ui.on_delete_smart_list(move |name| this.delete_smart_list(name.to_string()));

        let this = Rc::clone(self);
        ui.on_close_comicvine(move || this.close_comicvine());

        let this = Rc::clone(self);
        ui.on_comicvine_save_key(move |key| this.comicvine_save_key(key.to_string()));

        let this = Rc::clone(self);
        ui.on_comicvine_search(move |keyword| this.comicvine_search(keyword.to_string()));

        let this = Rc::clone(self);
        ui.on_comicvine_pick_volume(move |index| this.comicvine_pick_volume(index));

        let this = Rc::clone(self);
        ui.on_comicvine_back(move || this.comicvine_back_to_volumes());

        let this = Rc::clone(self);
        ui.on_comicvine_auto_match(move || this.comicvine_auto_match());

        let this = Rc::clone(self);
        ui.on_comicvine_open_picker(move |row| this.comicvine_open_picker(row));

        let this = Rc::clone(self);
        ui.on_comicvine_close_picker(move || this.comicvine_close_picker());

        let this = Rc::clone(self);
        ui.on_comicvine_choose_issue(move |row, index| {
            this.comicvine_choose_issue(row, index);
        });

        let this = Rc::clone(self);
        ui.on_comicvine_set_overwrite(move |flag| this.comicvine_set_overwrite(flag));

        let this = Rc::clone(self);
        ui.on_comicvine_set_download_cover(move |flag| this.comicvine_set_download_cover(flag));

        let this = Rc::clone(self);
        ui.on_comicvine_apply(move || this.comicvine_apply());

        let this = Rc::clone(self);
        ui.on_select_comic_with(move |comic_id, meta, shift| {
            this.select_comic_with(comic_id as i64, meta, shift);
        });

        let this = Rc::clone(self);
        ui.on_toggle_multi_select(move || this.toggle_multi_select());

        let this = Rc::clone(self);
        ui.on_select_all_view(move || this.select_all_view());

        let this = Rc::clone(self);
        ui.on_clear_selection(move || this.clear_selection());

        let this = Rc::clone(self);
        ui.on_batch_set_read(move |read| this.batch_set_read(read));

        let this = Rc::clone(self);
        ui.on_batch_set_favorite(move |favorite| this.batch_set_favorite(favorite));

        let this = Rc::clone(self);
        ui.on_batch_edit_metadata(move || this.batch_edit_metadata());

        let this = Rc::clone(self);
        ui.on_open_stats(move || this.open_stats());

        let this = Rc::clone(self);
        ui.on_pick_custom_cover(move |comic_id| this.pick_custom_cover(comic_id as i64));

        let this = Rc::clone(self);
        ui.on_reset_cover(move |comic_id| this.reset_cover(comic_id as i64));

        let this = Rc::clone(self);
        ui.on_export_covers(move |comic_id| this.export_covers(comic_id as i64));

        let this = Rc::clone(self);
        ui.on_clear_cover_cache(move || this.clear_cover_cache());

        // 封面背景层（LIB-37）：开关 / 不透明度 / 模糊
        let this = Rc::clone(self);
        ui.on_set_background_from_cover(move |enabled| this.set_background_from_cover(enabled));

        let this = Rc::clone(self);
        ui.on_set_background_opacity(move |value| this.set_background_opacity(value));

        let this = Rc::clone(self);
        ui.on_set_background_blur(move |value| this.set_background_blur(value));

        let this = Rc::clone(self);
        ui.on_confirm_cover_page(move || this.confirm_cover_page());

        let this = Rc::clone(self);
        ui.on_close_cover_dialog(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_show_cover_dialog(false);
            }
        });

        let this = Rc::clone(self);
        ui.on_open_taxonomy_dialog(move || this.open_taxonomy_dialog());

        let this = Rc::clone(self);
        ui.on_close_taxonomy_dialog(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_show_taxonomy_dialog(false);
                ui.set_taxo_rename_id(-1);
                ui.set_taxo_color_id(-1);
                ui.set_taxo_status(SharedString::default());
            }
        });

        let this = Rc::clone(self);
        ui.on_create_taxonomy(move |kind| this.create_taxonomy(kind));

        let this = Rc::clone(self);
        ui.on_begin_rename_taxonomy(move |kind, id, name| {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_taxo_rename_kind(kind);
                ui.set_taxo_rename_id(id);
                ui.set_taxo_rename_text(name);
            }
        });

        let this = Rc::clone(self);
        ui.on_confirm_rename_taxonomy(move || this.rename_taxonomy());

        let this = Rc::clone(self);
        ui.on_cancel_rename_taxonomy(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_taxo_rename_id(-1);
            }
        });

        let this = Rc::clone(self);
        ui.on_begin_label_color(move |label_id| {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_taxo_color_id(label_id);
            }
        });

        let this = Rc::clone(self);
        ui.on_set_label_color(move |label_id, color| {
            this.set_label_color(label_id, color);
        });

        let this = Rc::clone(self);
        ui.on_delete_taxonomy(move |kind, id| this.delete_taxonomy(kind, id));

        let this = Rc::clone(self);
        ui.on_toggle_taxonomy(move |kind, id| this.toggle_taxonomy(kind, id));

        let this = Rc::clone(self);
        ui.on_export_reading_list(move |id, name| this.export_reading_list(id, name));

        let this = Rc::clone(self);
        ui.on_import_reading_list(move || this.import_reading_list());

        let this = Rc::clone(self);
        ui.on_context_menu_opened(move |comic_id| {
            tracing::debug!(comic_id, "右键菜单打开，刷新归属勾选项");
            this.refresh_taxonomy_models();
        });

        let this = Rc::clone(self);
        ui.on_open_library_menu(move || this.open_library_menu());

        let this = Rc::clone(self);
        ui.on_switch_library(move |path| {
            this.open_library_at(PathBuf::from(path.to_string()), false);
        });

        let this = Rc::clone(self);
        ui.on_open_library_manage(move || {
            if let Some(ui) = this.ui.upgrade() {
                let name = this
                    .inner
                    .library
                    .lock()
                    .ok()
                    .and_then(|slot| slot.as_ref().map(|info| info.name.clone()))
                    .unwrap_or_default();
                ui.set_library_manage_name(SharedString::from(name));
                ui.set_library_manage_status(SharedString::default());
                ui.set_library_confirm_remove(false);
                ui.set_show_library_manage(true);
            }
        });

        let this = Rc::clone(self);
        ui.on_close_library_manage(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_show_library_manage(false);
                ui.set_library_confirm_remove(false);
            }
        });

        let this = Rc::clone(self);
        ui.on_rename_library(move |name| this.rename_library(name.to_string()));

        let this = Rc::clone(self);
        ui.on_relocate_library(move || this.relocate_library());

        let this = Rc::clone(self);
        ui.on_request_remove_library(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_library_confirm_remove(true);
            }
        });

        let this = Rc::clone(self);
        ui.on_confirm_remove_library(move || this.remove_library());

        let this = Rc::clone(self);
        ui.on_cancel_remove_library(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_library_confirm_remove(false);
            }
        });

        let this = Rc::clone(self);
        ui.on_reveal_library_root(move || {
            if let Some(root) = this
                .inner
                .library
                .lock()
                .ok()
                .and_then(|slot| slot.as_ref().map(|info| info.root_path.clone()))
            {
                util::reveal_in_finder(std::path::Path::new(&root));
            }
        });

        let this = Rc::clone(self);
        ui.on_create_library(move || this.pick_folder(true));

        let this = Rc::clone(self);
        ui.on_scan_library(move || {
            let inner = Arc::clone(&this.inner);
            let weak = this.ui.clone();
            scan_async(inner, weak);
        });

        let this = Rc::clone(self);
        ui.on_cancel_scan(move || {
            if let Ok(slot) = this.inner.scan_cancel.lock()
                && let Some(flag) = slot.as_ref()
            {
                flag.store(true, Ordering::SeqCst);
            }
        });

        let this = Rc::clone(self);
        ui.on_search_changed(move |text| this.search_changed(text.to_string()));

        let this = Rc::clone(self);
        ui.on_clear_search(move || this.clear_search());

        let this = Rc::clone(self);
        ui.on_sort_changed(move |index| this.sort_changed(index));

        let this = Rc::clone(self);
        ui.on_toggle_sort_direction(move || {
            let direction = {
                let Ok(mut query) = this.inner.query.lock() else {
                    return;
                };
                query.direction = match query.direction {
                    SortDirection::Asc => SortDirection::Desc,
                    SortDirection::Desc => SortDirection::Asc,
                };
                query.direction
            };
            if let Some(ui) = this.ui.upgrade() {
                ui.set_sort_ascending(matches!(direction, SortDirection::Asc));
            }
            if let Some(store) = this.inner.store()
                && let Err(error) =
                    store.set_setting("sortDirection", preference::sort_direction_name(direction))
            {
                tracing::warn!(%error, "排序方向写入失败");
            }
            refresh_rows_async(Arc::clone(&this.inner), this.ui.clone());
        });

        let this = Rc::clone(self);
        ui.on_select_item(move |key| this.select_item(key.to_string()));

        let this = Rc::clone(self);
        ui.on_toggle_folder(move |folder_id| {
            {
                let Ok(mut expanded) = this.inner.expanded.lock() else {
                    return;
                };
                if !expanded.insert(folder_id as i64) {
                    expanded.remove(&(folder_id as i64));
                }
            }
            // 展开状态落库（LIB-09），并把键盘游标移到被点的那一行
            persist_expanded(&this);
            let key = folder_key(folder_id as i64);
            if let Ok(mut slot) = this.inner.tree_cursor.lock() {
                *slot = Some(key.clone());
            }
            if let Some(ui) = this.ui.upgrade() {
                push_sidebar(&ui, &this.inner);
                set_tree_cursor(&ui, Some(key.as_str()));
            }
        });

        // 目录树键盘导航（LIB-09）：↑↓←→ 移动游标，回车进入目录
        let this = Rc::clone(self);
        ui.on_sidebar_key_nav(move |action| {
            folder_key_nav(&this, action.as_str());
        });

        // 列表模式键盘导航（用户 2026-10-04）：↑↓ / Home / End 移动选中，回车打开
        let this = Rc::clone(self);
        ui.on_list_key_nav(move |action| {
            list_key_nav(&this, action.as_str());
        });

        // 面包屑点击跳转（LIB-09）
        let this = Rc::clone(self);
        ui.on_select_crumb(move |key| this.select_item(key.to_string()));

        let this = Rc::clone(self);
        ui.on_select_comic(move |comic_id| this.select_comic(comic_id));

        let this = Rc::clone(self);
        ui.on_request_cover(move |comic_id| this.request_cover(comic_id));

        let this = Rc::clone(self);
        ui.on_cover_step(move |comic_id, delta| this.step_cover(comic_id, delta));

        let this = Rc::clone(self);
        ui.on_toggle_favorite(move |comic_id| this.toggle_favorite(comic_id));

        let this = Rc::clone(self);
        ui.on_set_rating(move |comic_id, rating| this.set_rating(comic_id, rating));

        let this = Rc::clone(self);
        ui.on_toggle_read(move |comic_id| this.toggle_read(comic_id));

        let this = Rc::clone(self);
        ui.on_open_comic(move |comic_id| this.open_comic(comic_id));

        let this = Rc::clone(self);
        ui.on_reveal_comic(move |comic_id| this.reveal_comic(comic_id));

        let this = Rc::clone(self);
        ui.on_layout_changed(move |width| this.layout_changed(width));

        // 缩略图大小（用户 2026-10-04）：拖动中重排网格；松手后按新档重新解码可见封面
        let this = Rc::clone(self);
        ui.on_set_card_target_width(move |width| this.set_card_target_width(width));

        let this = Rc::clone(self);
        ui.on_refresh_card_covers(move || this.refresh_card_covers());

        let this = Rc::clone(self);
        ui.on_dismiss_toast(move || {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_toast_text(SharedString::default());
            }
        });

        // 整理 / 编号对话框（GAP-P1-3）：接线在 app/organize.rs
        wire_tidy(ui, self);
        wire_author_archive(ui, self);

        // 重复项 / 删除（GAP-P1-4）：接线在 app/duplicates.rs、app/delete.rs
        wire_duplicates(ui, self);
        wire_delete(ui, self);

        // 维护（GAP-P1-5）：接线在 app/maintenance.rs
        wire_maintenance(ui, self);
        // 「库受损」启动向导（LIB-30）：接线在 app/corrupt.rs
        corrupt::wire_corrupt(ui, self);

        // 目录操作 / 拖入导入 / 单本重扫 / 自动更新开关：接线在 app/folders.rs
        wire_folders(ui, self);
    }
}
