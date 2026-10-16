//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：查询视图（搜索 / 排序 / 侧栏选择 / 列数）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::rows::*;
use super::sidebar::*;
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
            self.clear_search();
        }
    }

    /// 清空搜索（工具栏 ✕ / 菜单「清空搜索」/ Esc 共用）：输入框与查询一起回到空关键词。
    pub(super) fn clear_search(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_search_text(SharedString::default());
        }
        self.search_changed(String::new());
    }

    pub(super) fn search_changed(self: &Rc<Self>, text: String) {
        if let Ok(mut query) = self.inner.query.lock() {
            // 关键词从无到有（或清空）时，搜索范围回到「全库」；
            // 搜索中改关键词不重置，用户已经点过的目录 / 列表范围继续生效。
            let was_searching = !query.keyword.is_empty();
            let now_searching = !text.is_empty();
            if was_searching != now_searching {
                query.search_scope_set = false;
            }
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
        // 「显示根」下，面包屑首项（「← 返回全部目录」）是退出子树而不是切范围（docs/12 R12）
        if key == TREE_ROOT_CLEAR_KEY {
            self.clear_tree_root();
            return;
        }
        // 导航历史（LIB-38）：范围切换前先把当前视图压栈（搜索/排序属于就地替换，不压）
        self.push_nav_entry();
        self.select_item_without_nav(key);
    }

    /// 切范围的具体实现（不带导航压栈——恢复历史时用）。
    pub(super) fn select_item_without_nav(self: &Rc<Self>, key: String) {
        let sources = scope_sources(&self.inner);
        // 系列详情页头部（docs/17 #2）：只有「series:」范围才显示，先清掉上一次的
        if let Ok(mut slot) = self.inner.series_view.lock() {
            *slot = key
                .strip_prefix("series:")
                .filter(|name| sources.series.iter().any(|item| item.name == *name))
                .map(str::to_string);
        }
        {
            let Ok(mut query) = self.inner.query.lock() else {
                return;
            };
            let title = apply_view_key(&mut query, &key, &sources);
            query.view_key = key.clone();
            query.view_title = title;
            if !query.keyword.is_empty() {
                // 搜索中切换范围 = 把搜索收窄到这个范围（`to_search` 不再忽略它）；
                // 标题 / 面包屑由 `push_sidebar` 统一写。
                query.search_scope_set = true;
            }
        }
        // 智能列表：把存下来的查询回填搜索框（用户看得见自己点的是什么）
        if key.starts_with("smart:") || key.starts_with("series:") {
            let keyword = self
                .inner
                .query
                .lock()
                .map(|query| query.keyword.clone())
                .unwrap_or_default();
            if let Some(ui) = self.ui.upgrade() {
                ui.set_search_text(SharedString::from(keyword));
            }
        }
        self.move_tree_cursor_to(&key);
        self.push_current_view();
        refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
    }

    /// 目录 key → 键盘游标跟着走（点完目录后继续按 ↑↓←→ 就从这一行开始，LIB-09）。
    fn move_tree_cursor_to(&self, key: &str) {
        if key.starts_with("folder:")
            && let Ok(mut slot) = self.inner.tree_cursor.lock()
        {
            *slot = Some(key.to_string());
        }
    }

    /// 把侧栏模型与视图标题同步到当前查询状态，并把网格滚动位置归零。
    ///
    /// 换范围（目录 / 默认列表 / 标签 / 阅读列表）后网格必须回到顶部：`grid-scroll-y` 就是
    /// ListView 的 `content-y`，不重置会停在上一份列表的偏移上——短列表看起来像
    /// 「只加载出几部」或一片空白，而且「更新库」也不会恢复（用户 2026-10-01 反馈）。
    /// 导航历史的后退 / 前进不受影响：`apply_nav_entry` 会写 `pending_scroll`，
    /// 行模型重建完还会按它再落一次（LIB-38）。
    fn push_current_view(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            push_sidebar(&ui, &self.inner);
            ui.set_grid_scroll_y(0.0);
        }
    }

    pub(super) fn layout_changed(self: &Rc<Self>, width: f32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        // 工具栏用它决定「库名显不显示 / 搜索框多宽」；从 Rust 注入纯值，
        // 避免在 .slint 里读 root.width 造成「宽度 → 子控件 → preferred → 宽度」的绑定循环。
        ui.set_toolbar_width(width);
        // 侧栏宽度是用户可拖的（180–420px）：这里读**实际**宽度，拖一下就要重排列数；
        // 用固定默认值的话拖宽后右侧一列会被挤出视口，只能横向滚动才看得到（用户 2026-10-16）。
        let sidebar = if ui.get_show_sidebar() {
            ui.get_sidebar_width()
                .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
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
        let gap = 14.0f32;
        let padding = 32.0f32;
        // 内容区下限 = 一列最小卡片 + 两侧留白：再挤也不让行宽超出视口。
        let content = (width - sidebar - inspector - 14.0).max(CARD_WIDTH_MIN + padding);
        // 缩略图大小（用户 2026-10-04）：目标宽度来自滑块，列数按它铺满一行
        let target = ui
            .get_card_target_width()
            .clamp(CARD_TARGET_MIN, CARD_TARGET_MAX);
        let mut columns =
            (((content - padding + gap) / (target + gap)).floor() as i32).clamp(1, 10);
        // 卡片不低于 CARD_WIDTH_MIN：列数先压到实际放得下的上限（防止行宽溢出、横向滚动）。
        let max_fitting =
            (((content - padding + gap) / (CARD_WIDTH_MIN + gap)).floor() as i32).clamp(1, 10);
        columns = columns.min(max_fitting);
        // 设计上优先铺满 3 列（120px 仍放得下时）；放不下才降到 2 / 1 列。
        columns = columns.max(max_fitting.min(3));
        let card_width =
            ((content - padding - gap * (columns - 1) as f32) / columns as f32).max(CARD_WIDTH_MIN);
        ui.set_columns(columns);
        ui.set_card_width(card_width);
        // 封面交付档跟着**实际**卡片宽度走（不是滑块目标值）：Retina 下按需取图，
        // 换档只多几种缓存条目（`covers::card_cover_width` 量化到 5 档）。
        if let Ok(mut slot) = self.inner.card_cover_kind.lock() {
            *slot = CoverKind::Card(card_cover_width(card_width, ui.window().scale_factor()));
        }
        rebuild_rows(&ui);
    }

    /// 缩略图大小滑块（用户 2026-10-04）：改卡片目标宽度 → 重排网格 + 落设置。
    ///
    /// 拖动过程中只重排（列数 / 卡片宽度 / 封面档），不重新请求封面——松手时由
    /// `refresh_card_covers` 让可见卡片按新档重新解码（否则拖一次会发几十批解码请求）。
    pub(super) fn set_card_target_width(self: &Rc<Self>, width: f32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let width = width.clamp(CARD_TARGET_MIN, CARD_TARGET_MAX);
        ui.set_card_target_width(width);
        if let Err(error) = self.settings.borrow_mut().set(
            SettingKey::LibraryCardTargetWidth,
            SettingValue::Number(f64::from(width)),
        ) {
            tracing::warn!(%error, "保存缩略图大小失败");
        }
        self.layout_changed(ui.get_toolbar_width());
    }

    /// 松手后让可见卡片按新档重新解码封面。
    ///
    /// 走 `cover-generation`：每一张已实例化的卡片（= 屏幕上可见的那些）收到变化后重新
    /// `request-cover`，`apply_cover` 会**就地**替换模型里的图——不重建整个模型，所以滚动
    /// 位置与选中状态都不动，旧图一直显示到新图到货（不会闪一下占位符）。
    pub(super) fn refresh_card_covers(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_cover_generation(ui.get_cover_generation().wrapping_add(1));
    }

    /// 采集当前视图状态（LIB-38）。
    pub(super) fn nav_entry(&self) -> crate::library::nav_stack::NavEntry {
        let query = self
            .inner
            .query
            .lock()
            .map(|query| query.clone())
            .unwrap_or_default();
        let (sort_index, sort_ascending, scroll_y, selected_id) = self
            .ui
            .upgrade()
            .map(|ui| {
                (
                    ui.get_sort_index(),
                    ui.get_sort_ascending(),
                    ui.get_grid_scroll_y(),
                    ui.get_selected_id(),
                )
            })
            .unwrap_or_default();
        crate::library::nav_stack::NavEntry {
            folder_path: query
                .folder_id
                .and_then(|id| {
                    self.inner
                        .folders
                        .lock()
                        .ok()?
                        .iter()
                        .find(|folder| folder.id == id)
                        .map(|folder| folder.path.clone())
                })
                .unwrap_or_default(),
            view_key: query.view_key,
            // 关键词以查询状态为准（输入框可能还在防抖窗口里；恢复历史必须恢复「实际查的东西」）
            search_text: query.keyword,
            search_scope_set: query.search_scope_set,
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
        self.persist_nav_state();
    }

    /// 把当前导航状态写回库设置（`docs/05` LIB-38 跨重启恢复）。
    ///
    /// 这是持久化的**唯一写入口**（`nav_stack::save_nav_state`）：导航变化、滚动 / 选中 /
    /// 搜索变化（1s 看门狗）与关窗前都会调它。写失败只记日志——浏览不该被一次写盘失败打断。
    pub(super) fn persist_nav_state(self: &Rc<Self>) {
        let Some(store) = self
            .inner
            .store
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(Arc::clone))
        else {
            return;
        };
        let current = self.nav_entry();
        let Some(state) = self.inner.nav.lock().ok().map(|nav| nav.snapshot(current)) else {
            return;
        };
        if let Err(error) = crate::library::nav_stack::save_nav_state(&store, &state) {
            tracing::warn!(%error, "导航状态写回失败（不影响浏览）");
        }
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
        self.persist_nav_state();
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
        self.persist_nav_state();
    }

    /// 恢复一层导航记录：范围 + 搜索/范围标记/排序/选中/滚动，最后只刷新一次。
    fn apply_nav_entry(self: &Rc<Self>, mut entry: crate::library::nav_stack::NavEntry) {
        let sources = scope_sources(&self.inner);
        // 目录被删除 / 改名后的回退（`docs/05` LIB-38 边界）
        if let Some(fallback) = entry.remap_folder(&sources.folders) {
            set_toast(&self.ui, folder_fallback_notice(&fallback));
        }
        {
            // 先把关键词 / 排序 / 范围标记全部写好，再按 key 设置范围——
            // 这样刷新线程读到的就是还原后的完整状态（不会出现「模型重建早于状态恢复」的竞态）。
            let Ok(mut query) = self.inner.query.lock() else {
                return;
            };
            query.keyword = entry.search_text.clone();
            query.search_scope_set = entry.search_scope_set;
            query.sort = SORT_KEYS
                .get(entry.sort_index.max(0) as usize)
                .copied()
                .unwrap_or(SortKey::FileName);
            query.direction = if entry.sort_ascending {
                SortDirection::Asc
            } else {
                SortDirection::Desc
            };
            let title = apply_view_key(&mut query, &entry.view_key, &sources);
            query.view_key = entry.view_key.clone();
            query.view_title = title;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_search_text(SharedString::from(entry.search_text.clone()));
            ui.set_sort_index(entry.sort_index);
            ui.set_sort_ascending(entry.sort_ascending);
            ui.set_selected_id(entry.selected_id);
            // 滚动位置等行模型重建之后再落（刷新是异步的，见 refresh_rows_async）
            ui.set_grid_scroll_y(entry.scroll_y);
        }
        if let Ok(mut pending) = self.inner.pending_scroll.lock() {
            *pending = Some(entry.scroll_y);
        }
        self.move_tree_cursor_to(&entry.view_key);
        self.push_current_view();
        refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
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

    /// 导航状态的滚动 / 选中 / 搜索看门狗（`docs/05` LIB-38 跨重启恢复）。
    ///
    /// 每秒比对一次「当前导航记录」与上次写回的记录：变了才写库（滚动这类高频状态
    /// 因此最多 1s 落一次盘），没变一个锁都不拿写盘路径。
    pub(super) fn start_nav_state_watch(self: &Rc<Self>) {
        let this = Rc::clone(self);
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(1000),
            move || {
                let current = this.nav_entry();
                let changed = this
                    .inner
                    .last_nav_entry
                    .lock()
                    .map(|last| last.as_ref() != Some(&current))
                    .unwrap_or(false);
                if !changed {
                    return;
                }
                if let Ok(mut last) = this.inner.last_nav_entry.lock() {
                    *last = Some(current);
                }
                this.persist_nav_state();
            },
        );
        // Timer 由 App 持有：slint::Timer 一旦 drop 就停（`scan_timer` 同一模式）
        *self.nav_state_watch.borrow_mut() = Some(timer);
    }
}

/// 打开库时回投 UI 的恢复结果（行模型是异步重建的，滚动位置由 `pending_scroll` 兜底）。
pub(super) struct NavRestore {
    pub view_key: String,
    /// 范围标题（`apply_view_key` 算好的，UI 直接显示）
    pub view_title: String,
    pub search_text: String,
    pub sort_index: i32,
    pub sort_ascending: bool,
    pub selected_id: i32,
    pub scroll_y: f32,
    /// 恢复后的前进 / 后退可用性（工具栏按钮状态）
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// 目录被删除 / 改名时的回退结果（UI 线程据此提示，见 [`Self::folder_fallback_notice`]）。
    pub folder_fallback: Option<crate::library::nav_stack::FolderFallback>,
}

impl NavRestore {
    /// 目录回退提示（`None` = 没发生回退）。
    pub(super) fn folder_fallback_notice(&self) -> Option<String> {
        self.folder_fallback.as_ref().map(folder_fallback_notice)
    }
}

/// 目录回退（`FolderFallback`）→ 给用户的提示文案。
fn folder_fallback_notice(fallback: &crate::library::nav_stack::FolderFallback) -> String {
    match fallback {
        crate::library::nav_stack::FolderFallback::Parent(name) => {
            crate::tr!("上次看的目录已不存在，已回到最近的可用父目录「{}」", name)
        }
        crate::library::nav_stack::FolderFallback::Missing => {
            crate::tr!("上次看的目录已不存在，已回到「全部漫画」")
        }
    }
}

/// 跨重启恢复（`docs/05` LIB-38）：把 `lastNavigationState` 恢复进查询状态与导航栈。
///
/// 调用方：`lifecycle::open_library`（后台线程，`inner.store` 已指向本库、
/// `refresh_all_async` 之前）。没有快照 / 快照坏了返回 `None`，调用方走新库的默认状态。
pub(super) fn restore_nav_state(
    inner: &Arc<Inner>,
    store: &comic_library_core::LibraryStore,
) -> Option<NavRestore> {
    let mut state = crate::library::nav_stack::load_nav_state(store)?;
    // 目录直接读库：`inner.folders` 是侧栏刷新的缓存，这一步还在它之前（见 refresh_all_async）
    let mut sources = scope_sources(inner);
    sources.folders = store.list_folders().unwrap_or_default();
    // 目录被删除 / 改名：回退到最近可用的父目录（提示由 UI 线程按 `view_key` 差异补）
    let folder_fallback = state.current.remap_folder(&sources.folders);
    for entry in state.back.iter_mut().chain(state.forward.iter_mut()) {
        entry.remap_folder(&sources.folders);
    }
    let current = state.current.clone();
    let view_title;
    {
        let Ok(mut query) = inner.query.lock() else {
            return None;
        };
        query.keyword = current.search_text.clone();
        query.search_scope_set = current.search_scope_set;
        query.sort = SORT_KEYS
            .get(current.sort_index.max(0) as usize)
            .copied()
            .unwrap_or(SortKey::FileName);
        query.direction = if current.sort_ascending {
            SortDirection::Asc
        } else {
            SortDirection::Desc
        };
        let title = apply_view_key(&mut query, &current.view_key, &sources);
        query.view_key = current.view_key.clone();
        query.view_title = title.clone();
        view_title = title;
    }
    let (can_go_back, can_go_forward) = match inner.nav.lock() {
        Ok(mut nav) => {
            let _ = nav.restore(state);
            (nav.can_go_back(), nav.can_go_forward())
        }
        Err(_) => (false, false),
    };
    if let Ok(mut pending) = inner.pending_scroll.lock() {
        *pending = Some(current.scroll_y);
    }
    Some(NavRestore {
        view_key: current.view_key,
        view_title,
        search_text: current.search_text,
        sort_index: current.sort_index,
        sort_ascending: current.sort_ascending,
        selected_id: current.selected_id,
        scroll_y: current.scroll_y,
        can_go_back,
        can_go_forward,
        folder_fallback,
    })
}

/// 范围切换用到的侧栏数据快照（目录 / 标签 / 阅读列表）。
struct ScopeSources {
    folders: Vec<FolderNode>,
    labels: Vec<Label>,
    lists: Vec<ReadingList>,
    smart_lists: Vec<comic_library_core::SmartList>,
    series: Vec<comic_library_core::SeriesSummary>,
}

/// 取一份侧栏数据快照（先克隆、再锁 query，保持既有锁顺序）。
fn scope_sources(inner: &Arc<Inner>) -> ScopeSources {
    ScopeSources {
        folders: inner
            .folders
            .lock()
            .map(|folders| folders.clone())
            .unwrap_or_default(),
        labels: inner
            .labels
            .lock()
            .map(|labels| labels.clone())
            .unwrap_or_default(),
        lists: inner
            .lists
            .lock()
            .map(|lists| lists.clone())
            .unwrap_or_default(),
        smart_lists: inner
            .smart_lists
            .lock()
            .map(|lists| lists.clone())
            .unwrap_or_default(),
        series: inner
            .series
            .lock()
            .map(|series| series.clone())
            .unwrap_or_default(),
    }
}

/// 把范围 key（`view:*` / `folder:*` / `label:*` / `list:*`）写进查询状态；返回视图标题。
///
/// 只改 `query`，不刷新模型、不碰界面；调用方负责推送侧栏与网格（见 `push_current_view`）。
fn apply_view_key(query: &mut QueryState, key: &str, sources: &ScopeSources) -> String {
    // 每次切换都先清掉范围，再按 key 设置
    query.label_id = None;
    query.list_id = None;
    query.favorites_only = false;
    let mut title = crate::tr!("全部漫画").to_string();
    match key {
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
                title = sources
                    .folders
                    .iter()
                    .find(|folder| folder.id == id)
                    .map(|folder| folder.name.clone())
                    .unwrap_or_else(|| crate::tr!("目录").to_string());
            } else if let Some(id) = other.strip_prefix("list:").and_then(|id| id.parse().ok()) {
                query.filter = LibraryFilter::All;
                query.folder_id = None;
                query.list_id = Some(id);
                title = sources
                    .lists
                    .iter()
                    .find(|list| list.id == id)
                    .map(|list| list.name.clone())
                    .unwrap_or_else(|| crate::tr!("阅读列表").to_string());
            } else if let Some(id) = other.strip_prefix("label:").and_then(|id| id.parse().ok()) {
                query.filter = LibraryFilter::All;
                query.folder_id = None;
                query.label_id = Some(id);
                title = sources
                    .labels
                    .iter()
                    .find(|label| label.id == id)
                    .map(|label| label.name.clone())
                    .unwrap_or_else(|| crate::tr!("标签").to_string());
            } else if let Some(name) = other.strip_prefix("series:") {
                // 系列（docs/17 #2）：等价于在搜索框输入 `series:"名字"`，复用现有网格
                if sources.series.iter().any(|item| item.name == name) {
                    // 系列是「全库」范围：别继承上一个目录的面包屑（系列头部接替它做上下文）
                    query.filter = LibraryFilter::All;
                    query.folder_id = None;
                    query.keyword = format!("series:\"{}\"", escape_query_value(name));
                    query.search_scope_set = false;
                    title = name.to_string();
                } else {
                    title = crate::tr!("系列").to_string();
                }
            } else if let Some(name) = other.strip_prefix("smart:") {
                // 智能列表（保存的搜索）：把存下来的查询填进关键词，按全库查
                // （`search_scope_set = false`，与「输入关键词」同一口径）
                query.filter = LibraryFilter::All;
                query.folder_id = None;
                if let Some(smart) = sources.smart_lists.iter().find(|list| list.name == name) {
                    query.keyword = smart.query.clone();
                    query.search_scope_set = false;
                    title = smart.name.clone();
                } else {
                    title = crate::tr!("智能列表").to_string();
                }
            }
        }
    }
    title
}

/// 搜索语法里的引号字符串转义（系列名可能带引号 / 反斜杠）。
fn escape_query_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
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
