//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：查询视图（搜索 / 排序 / 侧栏选择 / 列数）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::lifecycle::*;
#[allow(unused_imports)]
use super::metadata::*;
#[allow(unused_imports)]
use super::refresh::*;
#[allow(unused_imports)]
use super::rows::*;
#[allow(unused_imports)]
use super::scan::*;
#[allow(unused_imports)]
use super::selection::*;
#[allow(unused_imports)]
use super::sidebar::*;
#[allow(unused_imports)]
use super::stats::*;
#[allow(unused_imports)]
use super::status::*;
#[allow(unused_imports)]
use super::taxonomy::*;
use super::*;

impl App {
    /// Esc 的关层顺序（`ui/app.slint` 的 FocusScope 只负责转发，见 docs/07 §5.2）：
    /// 应用级对话框 → 维护/删除/重复/整理/编号 → 目录菜单与对话框 → 卡片右键菜单 →
    /// 清空多选 → 清空搜索。
    pub(super) fn escape_pressed(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        // 焦点可能在被关闭的输入框上：先还给界面，后续关层才收得到裸键
        ui.invoke_refocus();
        // 「更多 ▾」是最上层的一次性浮层：先关它
        if ui.get_show_toolbar_menu() {
            ui.set_show_toolbar_menu(false);
            return;
        }
        if ui.get_show_sort_menu() {
            ui.set_show_sort_menu(false);
            return;
        }
        if ui.get_show_settings() {
            ui.set_show_settings(false);
            return;
        }
        if ui.get_show_about() {
            ui.set_show_about(false);
            return;
        }
        if ui.get_show_maintenance() {
            ui.set_show_maintenance(false);
            return;
        }
        if ui.get_show_delete_confirm() {
            self.cancel_delete_comics();
            return;
        }
        if ui.get_show_duplicates() {
            ui.set_show_duplicates(false);
            return;
        }
        if ui.get_show_organize() {
            ui.set_show_organize(false);
            return;
        }
        if ui.get_show_numbers() {
            ui.set_show_numbers(false);
            return;
        }
        if ui.get_show_folder_menu() {
            ui.set_show_folder_menu(false);
            return;
        }
        if ui.get_show_folder_edit() {
            self.cancel_folder_edit();
            return;
        }
        if ui.get_show_folder_delete() {
            ui.set_show_folder_delete(false);
            return;
        }
        if ui.get_show_context_menu() {
            ui.set_show_context_menu(false);
            return;
        }
        if ui.get_selected_count() > 0 {
            self.clear_selection();
            return;
        }
        if !ui.get_search_text().is_empty() {
            ui.set_search_text(SharedString::default());
            self.search_changed(String::new());
        }
    }

    pub(super) fn search_changed(self: &Rc<Self>, text: String) {
        if let Ok(mut query) = self.inner.query.lock() {
            query.keyword = text.clone();
        }
        // 交给常驻的防抖 worker（安静 220ms 后刷新一次）；装不上就退回「立刻刷新」
        match ensure_search_debounce(&self.inner, self.ui.clone()) {
            Some(sender) => {
                let _ = sender.send(text);
            }
            None => refresh_rows_async(Arc::clone(&self.inner), self.ui.clone()),
        }
    }

    pub(super) fn sort_changed(self: &Rc<Self>, index: i32) {
        let key = SORT_KEYS
            .get(index.max(0) as usize)
            .copied()
            .unwrap_or(SortKey::FileName);
        // 排序下拉是自绘控件（app.slint 的 MenuPopup）：`sort-index` 的唯一写入方在这里——
        // 以前由 std-widgets 的 ComboBox 的 `current-index` 双向绑定自己写回，换成自绘后要显式回写，
        // 否则按钮标签会停在旧值上（2026-10-01 实测）。
        if let Some(ui) = self.ui.upgrade() {
            ui.set_sort_index(index.max(0));
        }
        if let Ok(mut query) = self.inner.query.lock() {
            query.sort = key;
        }
        // 按库记忆（LIB-11；键见 docs/03 第 7 节）
        if let Some(store) = self.inner.store()
            && let Err(error) = store.set_setting("sortKey", preference::sort_key_name(key))
        {
            tracing::warn!(%error, "排序偏好写入失败");
        }
        refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
    }

    pub(super) fn select_item(self: &Rc<Self>, key: String) {
        // 导航历史（LIB-38）：范围切换前先把当前视图压栈（搜索/排序属于就地替换，不压）
        self.push_nav_entry();
        self.select_item_without_nav(key);
    }

    /// 切范围的具体实现（不带导航压栈——恢复历史时用）。
    pub(super) fn select_item_without_nav(self: &Rc<Self>, key: String) {
        let folders = self
            .inner
            .folders
            .lock()
            .map(|folders| folders.clone())
            .unwrap_or_default();
        let labels = self
            .inner
            .labels
            .lock()
            .map(|labels| labels.clone())
            .unwrap_or_default();
        let lists = self
            .inner
            .lists
            .lock()
            .map(|lists| lists.clone())
            .unwrap_or_default();
        {
            let Ok(mut query) = self.inner.query.lock() else {
                return;
            };
            // 每次切换都先清掉范围，再按 key 设置
            query.label_id = None;
            query.list_id = None;
            query.favorites_only = false;
            let mut title = crate::tr!("全部漫画").to_string();
            match key.as_str() {
                "view:all" => {
                    query.filter = LibraryFilter::All;
                    query.folder_id = None;
                }
                "view:favorites" => {
                    query.filter = LibraryFilter::All;
                    query.favorites_only = true;
                    query.folder_id = None;
                    title = crate::tr!("收藏").to_string();
                }
                "view:unread" => {
                    query.filter = LibraryFilter::Unread;
                    query.folder_id = None;
                    title = crate::tr!("未读").to_string();
                }
                "view:in-progress" => {
                    query.filter = LibraryFilter::InProgress;
                    query.folder_id = None;
                    title = crate::tr!("在读").to_string();
                }
                "view:highly-rated" => {
                    query.filter = LibraryFilter::HighlyRated;
                    query.folder_id = None;
                    title = crate::tr!("高评分").to_string();
                }
                "view:recent" => {
                    query.filter = LibraryFilter::Recent;
                    query.folder_id = None;
                    title = crate::tr!("最近添加").to_string();
                }
                "folder:all" => {
                    query.filter = LibraryFilter::All;
                    query.folder_id = None;
                }
                other => {
                    if let Some(id) = other.strip_prefix("folder:").and_then(|id| id.parse().ok()) {
                        query.filter = LibraryFilter::All;
                        query.folder_id = Some(id);
                        title = folders
                            .iter()
                            .find(|folder| folder.id == id)
                            .map(|folder| folder.name.clone())
                            .unwrap_or_else(|| crate::tr!("目录").to_string());
                    } else if let Some(id) =
                        other.strip_prefix("list:").and_then(|id| id.parse().ok())
                    {
                        query.filter = LibraryFilter::All;
                        query.folder_id = None;
                        query.list_id = Some(id);
                        title = lists
                            .iter()
                            .find(|list| list.id == id)
                            .map(|list| list.name.clone())
                            .unwrap_or_else(|| crate::tr!("阅读列表").to_string());
                    } else if let Some(id) =
                        other.strip_prefix("label:").and_then(|id| id.parse().ok())
                    {
                        query.filter = LibraryFilter::All;
                        query.folder_id = None;
                        query.label_id = Some(id);
                        title = labels
                            .iter()
                            .find(|label| label.id == id)
                            .map(|label| label.name.clone())
                            .unwrap_or_else(|| crate::tr!("标签").to_string());
                    }
                }
            }
            query.view_key = key.clone();
            query.view_title = title.clone();
            if let Some(ui) = self.ui.upgrade() {
                ui.set_view_title(SharedString::from(title));
            }
        }
        // 目录 key → 键盘游标跟着走（点完目录后继续按 ↑↓←→ 就从这一行开始，LIB-09）
        if key.starts_with("folder:")
            && let Ok(mut slot) = self.inner.tree_cursor.lock()
        {
            *slot = Some(key);
        }
        if let Some(ui) = self.ui.upgrade() {
            push_sidebar(&ui, &self.inner);
            // 换范围（目录 / 默认列表 / 标签 / 阅读列表）后网格回到顶部：`grid-scroll-y` 就是
            // ListView 的 `content-y`，不重置会停在上一份列表的偏移上——短列表看起来像
            // 「只加载出几部」或一片空白，而且「更新库」也不会恢复（用户 2026-10-01 反馈）。
            // 导航历史的后退 / 前进不吃这条规则：`apply_nav_entry` 在本函数之后写入 `entry.scroll_y`，
            // 行模型重建完还会按 `pending_scroll` 再落一次（LIB-38）。
            ui.set_grid_scroll_y(0.0);
        }
        refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
    }

    pub(super) fn layout_changed(self: &Rc<Self>, width: f32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        // 工具栏用它决定「库名显不显示 / 搜索框多宽」；从 Rust 注入纯值，
        // 避免在 .slint 里读 root.width 造成「宽度 → 子控件 → preferred → 宽度」的绑定循环。
        ui.set_toolbar_width(width);
        let sidebar = if ui.get_show_sidebar() {
            SIDEBAR_WIDTH
        } else {
            0.0
        };
        let inspector = if ui.get_show_inspector() {
            INSPECTOR_WIDTH
        } else {
            0.0
        };
        // 减去 14px：ListViews 的垂直滚动条会占掉一部分视口宽度，
        // 不预留的话行宽会超出视口 → 出现横向滚动、首列被推偏。
        let content = (width - sidebar - inspector - 14.0).max(420.0);
        let gap = 14.0f32;
        let padding = 32.0f32;
        let columns = (((content - padding + gap) / (150.0 + gap)).floor() as i32).clamp(3, 10);
        let card_width =
            ((content - padding - gap * (columns - 1) as f32) / columns as f32).max(120.0);
        ui.set_columns(columns);
        ui.set_card_width(card_width);
        rebuild_rows(&ui);
    }

    /// 采集当前视图状态（LIB-38）。
    pub(super) fn nav_entry(&self) -> crate::library::nav_stack::NavEntry {
        let query = self
            .inner
            .query
            .lock()
            .map(|query| query.clone())
            .unwrap_or_default();
        let (search_text, sort_index, sort_ascending, scroll_y, selected_id) = self
            .ui
            .upgrade()
            .map(|ui| {
                (
                    ui.get_search_text().to_string(),
                    ui.get_sort_index(),
                    ui.get_sort_ascending(),
                    ui.get_grid_scroll_y(),
                    ui.get_selected_id(),
                )
            })
            .unwrap_or_default();
        crate::library::nav_stack::NavEntry {
            view_key: query.view_key,
            search_text,
            sort_index,
            sort_ascending,
            selected_id,
            scroll_y,
        }
    }

    /// 把当前视图压进后退栈（进入新范围前调用）。
    pub(super) fn push_nav_entry(self: &Rc<Self>) {
        if let Ok(mut nav) = self.inner.nav.lock() {
            nav.push(self.nav_entry());
        }
        self.refresh_nav_buttons();
    }

    /// 后退（LIB-38）。
    pub(super) fn go_back(self: &Rc<Self>) {
        let current = self.nav_entry();
        let entry = self
            .inner
            .nav
            .lock()
            .ok()
            .and_then(|mut nav| nav.go_back(current));
        if let Some(entry) = entry {
            self.apply_nav_entry(entry);
        }
    }

    /// 前进（LIB-38）。
    pub(super) fn go_forward(self: &Rc<Self>) {
        let current = self.nav_entry();
        let entry = self
            .inner
            .nav
            .lock()
            .ok()
            .and_then(|mut nav| nav.go_forward(current));
        if let Some(entry) = entry {
            self.apply_nav_entry(entry);
        }
    }

    /// 恢复一层导航记录：范围（会触发一次 `select_item`，但那次不再压栈）+ 搜索/排序/选中/滚动。
    fn apply_nav_entry(self: &Rc<Self>, entry: crate::library::nav_stack::NavEntry) {
        // 恢复范围：select_item 会刷新网格与侧栏
        self.select_item_without_nav(entry.view_key.clone());
        if let Some(ui) = self.ui.upgrade() {
            ui.set_search_text(SharedString::from(entry.search_text.clone()));
            ui.set_sort_index(entry.sort_index);
            ui.set_sort_ascending(entry.sort_ascending);
            ui.set_selected_id(entry.selected_id);
            // 滚动位置等行模型重建之后再落（刷新是异步的，见 refresh_rows_async）
            ui.set_grid_scroll_y(entry.scroll_y);
        }
        if let Ok(mut query) = self.inner.query.lock() {
            query.sort = SORT_KEYS
                .get(entry.sort_index.max(0) as usize)
                .copied()
                .unwrap_or(SortKey::FileName);
            query.direction = if entry.sort_ascending {
                SortDirection::Asc
            } else {
                SortDirection::Desc
            };
        }
        if let Ok(mut pending) = self.inner.pending_scroll.lock() {
            *pending = Some(entry.scroll_y);
        }
        self.refresh_nav_buttons();
    }

    /// 按窗口上的前进/后退可用性刷新按钮状态（LIB-38）。
    pub(super) fn refresh_nav_buttons(&self) {
        let (back, forward) = self
            .inner
            .nav
            .lock()
            .map(|nav| (nav.can_go_back(), nav.can_go_forward()))
            .unwrap_or((false, false));
        if let Some(ui) = self.ui.upgrade() {
            ui.set_can_go_back(back);
            ui.set_can_go_forward(forward);
        }
    }
}

/// 搜索输入防抖 worker（懒启动；装不上返回 `None`，调用方退回「立刻刷新」）。
///
/// 关键词本身写在 `Inner.query` 里，worker 只负责「等用户停下来」再刷新一次列表：
/// 每次击键不再 spawn 一个各睡 220ms 的线程（2026-10-02 源码复查 P3）。
pub(super) fn ensure_search_debounce(
    inner: &Arc<Inner>,
    weak: slint::Weak<AppWindow>,
) -> Option<std::sync::mpsc::Sender<String>> {
    /// 输入安静多久后触发一次查询。
    const SEARCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(220);

    let mut slot = inner.search_debounce.lock().ok()?;
    if let Some(sender) = slot.as_ref() {
        return Some(sender.clone());
    }
    let (sender, receiver) = std::sync::mpsc::channel::<String>();
    *slot = Some(sender.clone());
    drop(slot);
    let inner_for_worker = Arc::clone(inner);
    let spawn = std::thread::Builder::new()
        .name("library-search-debounce".to_string())
        .spawn(move || {
            while let Ok(text) = receiver.recv() {
                if !text.is_empty() {
                    // 等待安静期：期间又敲了键就继续等（只保留最新关键词）
                    while receiver.recv_timeout(SEARCH_DEBOUNCE).is_ok() {}
                }
                // 关键词已在 `Inner.query` 里，刷新按最新状态查询
                refresh_rows_async(Arc::clone(&inner_for_worker), weak.clone());
            }
        });
    if let Err(error) = spawn {
        tracing::warn!(%error, "搜索防抖线程启动失败");
        if let Ok(mut slot) = inner.search_debounce.lock() {
            *slot = None;
        }
        return None;
    }
    Some(sender)
}
