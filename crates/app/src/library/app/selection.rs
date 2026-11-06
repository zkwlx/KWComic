//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：多选与批量操作（已读 / 收藏 / 批量编辑）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::status::*;
use super::*;

impl App {
    /// 带修饰键的卡片点击（GAP-P1-2）：⌘ 切换、⇧ 范围、多选模式切换、普通点击单选。
    pub(super) fn select_comic_with(self: &Rc<Self>, comic_id: i64, meta: bool, shift: bool) {
        // Slint 的指针事件在 macOS 上不一定带修饰键（`docs/12` R8）：以 AppKit 当前事件的
        // 修饰键为准兜底，⌘ 点击 / ⇧ 点击才会真的生效（2026-10-04 用户反馈）。
        let (os_meta, os_shift) = util::pointer_modifiers();
        let meta = meta || os_meta;
        let shift = shift || os_shift;
        let ids: Vec<i64> = self
            .inner
            .results
            .lock()
            .map(|rows| rows.iter().map(|row| row.id).collect())
            .unwrap_or_default();
        let current = self
            .inner
            .selected_ids
            .lock()
            .map(|set| set.clone())
            .unwrap_or_default();
        let anchor = self
            .inner
            .selection_anchor
            .lock()
            .ok()
            .and_then(|slot| *slot);
        let multi_select = self
            .ui
            .upgrade()
            .map(|ui| ui.get_multi_select())
            .unwrap_or(false);
        let update = apply_click(&current, &ids, anchor, comic_id, multi_select, meta, shift);
        self.apply_selection(update.selected, update.primary);
        if let Ok(mut slot) = self.inner.selection_anchor.lock() {
            *slot = update.anchor;
        }
    }

    /// 把选择集合写回模型与 UI（`primary` 用于信息面板）。
    pub(super) fn apply_selection(self: &Rc<Self>, selected: HashSet<i64>, primary: Option<i64>) {
        let previous = self
            .inner
            .selected_ids
            .lock()
            .map(|set| set.clone())
            .unwrap_or_default();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        // 只改动变化过的卡片（避免整表刷新）
        let mut touched: HashSet<i64> = previous.symmetric_difference(&selected).copied().collect();
        touched.extend(selected.iter().copied());
        for id in touched {
            let flag = selected.contains(&id);
            let index = self
                .inner
                .card_index
                .lock()
                .ok()
                .and_then(|index| index.get(&id).copied());
            let Some(index) = index else { continue };
            let model = ui.get_comics();
            let Some(mut item) = model.row_data(index) else {
                continue;
            };
            if item.selected != flag {
                item.selected = flag;
                model.set_row_data(index, item);
            }
        }
        if let Ok(mut slot) = self.inner.selected_ids.lock() {
            *slot = selected.clone();
        }
        ui.set_selected_count(selected.len() as i32);
        match primary {
            Some(id) => {
                ui.set_selected_id(id as i32);
                // 列表模式要把选中行滚进视口：把主选中项在当前结果里的下标一起写进 UI
                let index = self
                    .inner
                    .card_index
                    .lock()
                    .ok()
                    .and_then(|index| index.get(&id).copied())
                    .map_or(-1, |position| position as i32);
                ui.set_selected_index(index);
                ui.set_has_selection(true);
                refresh_detail_async(Arc::clone(&self.inner), self.ui.clone(), id);
            }
            None => {
                ui.set_selected_id(-1);
                ui.set_selected_index(-1);
                ui.set_has_selection(false);
            }
        }
    }

    /// 多选模式开关：关掉时清空多选集合（保留当前主选中）。
    pub(super) fn toggle_multi_select(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let next = !ui.get_multi_select();
        ui.set_multi_select(next);
        if !next {
            let primary = ui.get_selected_id();
            let keep: HashSet<i64> = (primary >= 0)
                .then_some(primary as i64)
                .into_iter()
                .collect();
            self.apply_selection(keep, (primary >= 0).then_some(primary as i64));
        }
    }

    pub(super) fn select_all_view(self: &Rc<Self>) {
        let ids: Vec<i64> = self
            .inner
            .results
            .lock()
            .map(|rows| rows.iter().map(|row| row.id).collect())
            .unwrap_or_default();
        if ids.is_empty() {
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_multi_select(true);
        }
        let update = select_all(&ids);
        if let Ok(mut slot) = self.inner.selection_anchor.lock() {
            *slot = update.anchor;
        }
        self.apply_selection(update.selected, update.primary);
    }

    pub(super) fn clear_selection(self: &Rc<Self>) {
        self.apply_selection(HashSet::new(), None);
    }

    /// Esc 退出多选模式：关闭多选并清空选择（与工具栏开关不同——开关关掉时保留主选中）。
    pub(super) fn exit_multi_select(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_multi_select(false);
        }
        self.clear_selection();
    }

    /// 批量标记已读 / 未读（core 只有单条 API，这里按选中集合循环）。
    pub(super) fn batch_set_read(self: &Rc<Self>, read: bool) {
        let ids = self.selected_ids();
        let Some(store) = self.inner.store() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let mut failed = 0usize;
            for id in &ids {
                if store.set_read(*id, read).is_err() {
                    failed += 1;
                }
            }
            let message = if failed == 0 {
                crate::tr!(
                    "已把 {} 部标记为{}",
                    ids.len(),
                    if read { "已读" } else { "未读" },
                )
            } else {
                crate::tr!("{} 部完成，{} 部失败", ids.len() - failed, failed,)
            };
            tracing::info!("{message}");
            refresh_all_async(Arc::clone(&inner), weak.clone());
            set_toast(&weak, message);
        });
    }

    /// 批量加/取消收藏。
    pub(super) fn batch_set_favorite(self: &Rc<Self>, favorite: bool) {
        let ids = self.selected_ids();
        let Some(store) = self.inner.store() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let mut failed = 0usize;
            for id in &ids {
                if store.set_comic_favorite(*id, favorite).is_err() {
                    failed += 1;
                }
            }
            let message = if failed == 0 {
                crate::tr!(
                    "已把 {} 部{}收藏",
                    ids.len(),
                    if favorite { "加入" } else { "移出" },
                )
            } else {
                crate::tr!("{} 部完成，{} 部失败", ids.len() - failed, failed,)
            };
            tracing::info!("{message}");
            refresh_all_async(Arc::clone(&inner), weak.clone());
            set_toast(&weak, message);
        });
    }

    /// 批量编辑元数据：打开编辑器（空表单），保存时把**填写过的字段**应用到整个选中集合。
    pub(super) fn batch_edit_metadata(self: &Rc<Self>) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        if let Ok(mut slot) = self.inner.meta_batch.lock() {
            *slot = ids.clone();
        }
        // 基准用「空详情」：表单里没填的字段不会被当成修改
        let empty = MetadataDetail::default();
        if let Ok(mut slot) = self.inner.meta_base.lock() {
            *slot = Some((ids[0], empty.clone()));
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_meta_form(form_from_detail(&empty));
            ui.set_meta_info(SharedString::from(crate::tr!(
                "批量编辑 {} 部：只填写要修改的字段，其它字段保持原样",
                ids.len(),
            )));
            ui.set_meta_error(SharedString::default());
            ui.set_meta_confirm_delete(false);
            ui.set_meta_busy(false);
            ui.set_show_meta_editor(true);
        }
    }

    pub(super) fn selected_ids(&self) -> Vec<i64> {
        // 防御性收口：只允许操作「当前网格结果里」的选中项。
        // 即使未来某个新的查询入口漏掉清空选择，也不允许对不可见漫画做批量删除/编辑。
        let visible: HashSet<i64> = self
            .inner
            .results
            .lock()
            .map(|rows| rows.iter().map(|row| row.id).collect())
            .unwrap_or_default();
        let mut ids: Vec<i64> = self
            .inner
            .selected_ids
            .lock()
            .map(|set| {
                set.iter()
                    .copied()
                    .filter(|id| visible.contains(id))
                    .collect()
            })
            .unwrap_or_default();
        ids.sort_unstable();
        ids
    }

    /// 把一组 id 按**当前网格顺序**排好（整理预览、按当前顺序分配期号都要按视图顺序）。
    ///
    /// 选中集合本身是无序的 `HashSet`，直接遍历会得到任意顺序——编号会因此写错。
    /// 当前视图的顺序 → **绝对路径**列表（阅读器队列用；用户 2026-10-05）。
    ///
    /// 顺序就是网格查询结果（用户选的排序与筛选都在里面）；路径由库根 + `comic.path`（相对）
    /// 拼出，不再逐条查库——5000 部也不慢。
    pub(super) fn view_order_paths(&self) -> Vec<PathBuf> {
        let root = self.inner.library.lock().ok().and_then(|library| {
            library
                .as_ref()
                .map(|library| PathBuf::from(&library.root_path))
        });
        let Some(root) = root else {
            return Vec::new();
        };
        self.inner
            .results
            .lock()
            .map(|rows| rows.iter().map(|row| root.join(&row.path)).collect())
            .unwrap_or_default()
    }

    pub(super) fn ids_in_view_order(&self, ids: &[i64]) -> Vec<i64> {
        let order: HashMap<i64, usize> = self
            .inner
            .results
            .lock()
            .map(|rows| {
                rows.iter()
                    .enumerate()
                    .map(|(index, row)| (row.id, index))
                    .collect()
            })
            .unwrap_or_default();
        let mut ordered = ids.to_vec();
        ordered.sort_by_key(|id| order.get(id).copied().unwrap_or(usize::MAX));
        ordered
    }
}
