//! 重复文件管理（GAP-P1-4 / LIB-29）：按内容哈希检测重复 → **独立窗口**里勾选待删副本 →
//! 二次确认后移入废纸篓；支持忽略整组 / 导出 CSV。
//!
//! 2026-10-16 按用户反馈重做：
//! - 独立窗口（打开时铺满工作区，不再是主窗口里的小弹窗）；
//! - 只有「删除」一种勾选（没勾的自动保留，每组至少留一份，保护位勾选框禁用）；
//! - 批量策略：按推荐 / 保留最新 / 保留最旧 / 全不选；
//! - 底部「删除选中的 N 部…」带数量 + 二次确认；行内显示封面缩略图。
//!
//! 数据来源：core 的 `duplicate_groups` / `set_duplicate_ignored` / `delete_duplicate_copies` /
//! `export_duplicates_csv`；消费方：`ui/duplicates-window.slint`。
//! 封面：缓存命中直接用，缺的发起解码，回投走 `refresh::apply_cover` →
//! [`apply_cover_to_duplicates_window`]（按 comic-id 补行）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::RefCell;

use super::refresh::*;
use super::status::*;
use super::*;
use crate::DuplicatesWindow;
use crate::library::duplicates_view as view;

thread_local! {
    /// 重复文件管理窗口（UI 线程唯一）：打开后复用，关闭只隐藏。
    static DUPLICATES_WINDOW: RefCell<Option<slint::Weak<DuplicatesWindow>>> =
        const { RefCell::new(None) };
}

/// 当前窗口（打开过才存在）；集成测试与截图取样用。
pub fn duplicates_window() -> Option<DuplicatesWindow> {
    DUPLICATES_WINDOW.with(|slot| slot.borrow().as_ref().and_then(|weak| weak.upgrade()))
}

/// 封面解码完成后补到窗口的行模型（由 `refresh::apply_cover` 调用；按 comic-id 匹配）。
pub(super) fn apply_cover_to_duplicates_window(comic_id: i64, image: &slint::Image) {
    DUPLICATES_WINDOW.with(|slot| {
        let Some(window) = slot.borrow().as_ref().and_then(|weak| weak.upgrade()) else {
            return;
        };
        let model = window.get_duplicates_rows();
        for index in 0..model.row_count() {
            let Some(mut row) = model.row_data(index) else {
                break;
            };
            if row.comic_id == comic_id as i32 {
                row.cover = image.clone();
                model.set_row_data(index, row);
            }
        }
    });
}

impl App {
    /// 重复文件管理窗口（打开过才存在）；集成测试与截图取样用。
    pub fn duplicates_window(&self) -> Option<DuplicatesWindow> {
        duplicates_window()
    }

    /// 打开「重复文件管理」窗口（独立窗口，铺满工作区；已开着就前置并重新检测）。
    pub(super) fn open_duplicates_window(self: &Rc<Self>) {
        let window = match duplicates_window() {
            Some(window) => window,
            None => {
                let window = match DuplicatesWindow::new() {
                    Ok(window) => window,
                    Err(error) => {
                        set_toast(&self.ui, crate::tr!("打开重复文件管理失败：{}", error));
                        return;
                    }
                };
                self.wire_duplicates_window(&window);
                crate::common::apply_work_area(window.window());
                if let Err(error) = window.show() {
                    set_toast(&self.ui, crate::tr!("打开重复文件管理失败：{}", error));
                    return;
                }
                DUPLICATES_WINDOW.with(|slot| *slot.borrow_mut() = Some(window.as_weak()));
                window
            }
        };
        let _ = window.show();
        window.set_duplicates_status(SharedString::default());
        window.set_duplicates_confirm_visible(false);
        refresh_duplicates_async(Arc::clone(&self.inner), window.as_weak(), None);
    }

    /// 窗口自身的回调接线（每个窗口只接一次）。关闭只隐藏，不退出书库。
    fn wire_duplicates_window(self: &Rc<Self>, window: &DuplicatesWindow) {
        let this = Rc::clone(self);
        window.on_refresh_duplicates(move || this.refresh_duplicates());

        let this = Rc::clone(self);
        window.on_include_ignored_toggled(move || this.refresh_duplicates());

        let this = Rc::clone(self);
        window.on_apply_strategy(move |strategy| this.apply_duplicate_strategy(strategy));

        let this = Rc::clone(self);
        window.on_toggle_remove(move |comic_id| this.toggle_duplicate_remove(comic_id as i64));

        let this = Rc::clone(self);
        window.on_keep_copy(move |comic_id| this.select_duplicate_keeper(comic_id as i64));

        let this = Rc::clone(self);
        window.on_toggle_ignore(move |hash| this.toggle_duplicate_ignore(hash.to_string()));

        let this = Rc::clone(self);
        window.on_request_delete_selected(move || this.request_delete_selected());

        let this = Rc::clone(self);
        window.on_confirm_delete_selected(move || this.confirm_delete_selected());

        let this = Rc::clone(self);
        window.on_cancel_delete_selected(move || this.cancel_delete_selected());

        let this = Rc::clone(self);
        window.on_export_duplicates(move || this.export_duplicates());

        let weak = window.as_weak();
        window.on_close_window(move || {
            if let Some(window) = weak.upgrade() {
                let _ = window.hide();
            }
        });

        // 红点关闭按钮：只藏这扇窗（不退出书库；主窗口仍然开着）
        let weak = window.as_weak();
        window.window().on_close_requested(move || {
            if let Some(window) = weak.upgrade() {
                let _ = window.hide();
            }
            slint::CloseRequestResponse::HideWindow
        });
    }

    /// 重新检测（窗口里的「重新检测 / 包含已忽略」用）。
    pub(super) fn refresh_duplicates(self: &Rc<Self>) {
        let Some(window) = duplicates_window() else {
            return;
        };
        refresh_duplicates_async(Arc::clone(&self.inner), window.as_weak(), None);
    }

    /// 勾选 / 取消某份副本的「删除」；每组至少要留一份（最后一份没勾的勾选框在 UI 里禁用，
    /// 这里再兜一层——直接调用也不能把整组勾满）。
    pub(super) fn toggle_duplicate_remove(self: &Rc<Self>, comic_id: i64) {
        let Some(window) = duplicates_window() else {
            return;
        };
        let Some(report) = self
            .inner
            .duplicates
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
        else {
            return;
        };
        let Some(group) = report
            .groups
            .iter()
            .find(|group| group.copies.iter().any(|copy| copy.comic_id == comic_id))
        else {
            return;
        };
        let mut selections = self
            .inner
            .duplicate_selection
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        let selection = selections
            .entry(group.hash.clone())
            .or_insert_with(|| view::default_selection(group));
        if let Some(index) = selection
            .remove_comic_ids
            .iter()
            .position(|id| *id == comic_id)
        {
            selection.remove_comic_ids.remove(index);
        } else {
            let unchecked = group
                .copies
                .iter()
                .filter(|copy| !selection.remove_comic_ids.contains(&copy.comic_id))
                .count();
            if unchecked <= 1 {
                window.set_duplicates_status(SharedString::from(crate::tr!(
                    "每组至少保留一份副本：已跳过这一份"
                )));
                return;
            }
            selection.remove_comic_ids.push(comic_id);
        }
        if let Ok(mut slot) = self.inner.duplicate_selection.lock() {
            *slot = selections;
        }
        sync_duplicate_selection_rows(&self.inner, &window);
    }

    /// 点一份副本 = 把它设为唯一保留项；组内其它副本自动勾选删除。
    pub(super) fn select_duplicate_keeper(self: &Rc<Self>, comic_id: i64) {
        let Some(window) = duplicates_window() else {
            return;
        };
        let Some(report) = self
            .inner
            .duplicates
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
        else {
            return;
        };
        let Some(group) = report
            .groups
            .iter()
            .find(|group| group.copies.iter().any(|copy| copy.comic_id == comic_id))
        else {
            return;
        };
        if group.ignored {
            window.set_duplicates_status(SharedString::from(crate::tr!(
                "已忽略的组不参与删除；先取消忽略"
            )));
            return;
        }
        let Some(copy) = group.copies.iter().find(|copy| copy.comic_id == comic_id) else {
            return;
        };
        let selection = view::GroupSelection {
            remove_comic_ids: group
                .copies
                .iter()
                .filter(|other| other.comic_id != comic_id)
                .map(|other| other.comic_id)
                .collect(),
        };
        let mut selections = self
            .inner
            .duplicate_selection
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        selections.insert(group.hash.clone(), selection);
        if let Ok(mut slot) = self.inner.duplicate_selection.lock() {
            *slot = selections;
        }
        window.set_duplicates_status(SharedString::from(crate::tr!(
            "已设为保留：{}",
            copy.file_name
        )));
        sync_duplicate_selection_rows(&self.inner, &window);
    }

    /// 批量策略（0 = 按推荐，1 = 保留最新，2 = 保留最旧，3 = 全不选）。
    ///
    /// 只作用于**未忽略**的组；已忽略的组保持原样（要处理先取消忽略）。
    pub(super) fn apply_duplicate_strategy(self: &Rc<Self>, strategy: i32) {
        let Some(window) = duplicates_window() else {
            return;
        };
        let Some(report) = self
            .inner
            .duplicates
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
        else {
            return;
        };
        let mut selections = self
            .inner
            .duplicate_selection
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        for group in &report.groups {
            if group.ignored {
                continue;
            }
            let selection = match strategy {
                0 => view::default_selection(group),
                1 => view::selection_keeping(group, view::keeper_newest(group)),
                2 => view::selection_keeping(group, view::keeper_oldest(group)),
                _ => view::GroupSelection::default(),
            };
            selections.insert(group.hash.clone(), selection);
        }
        if let Ok(mut slot) = self.inner.duplicate_selection.lock() {
            *slot = selections.clone();
        }
        let (count, _bytes) = view::pending_totals(&report, &selections);
        let status = match strategy {
            0 => crate::tr!("已按「推荐」勾选：{} 份待删", count),
            1 => crate::tr!("已按「保留最新」勾选：{} 份待删", count),
            2 => crate::tr!("已按「保留最旧」勾选：{} 份待删", count),
            _ => crate::tr!("已全不选（不再勾选任何副本）"),
        };
        window.set_duplicates_status(SharedString::from(status));
        sync_duplicate_selection_rows(&self.inner, &window);
    }

    /// 「删除选中的 N 部…」：先给二次确认文案（份数 / 组数 / 预计释放空间）。
    pub(super) fn request_delete_selected(self: &Rc<Self>) {
        let Some(window) = duplicates_window() else {
            return;
        };
        let Some(report) = self
            .inner
            .duplicates
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
        else {
            return;
        };
        let selections = self
            .inner
            .duplicate_selection
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        let (count, bytes) = view::pending_totals(&report, &selections);
        if count == 0 {
            window
                .set_duplicates_status(SharedString::from(crate::tr!("没有勾选任何要删除的副本")));
            return;
        }
        let groups = delete_plans(&report, &selections).len();
        window.set_duplicates_confirm_text(SharedString::from(crate::tr!(
            "将把 {} 份重复文件移到废纸篓（可恢复），涉及 {} 组，预计释放 {}。",
            count,
            groups,
            util::format_bytes(bytes),
        )));
        window.set_duplicates_confirm_visible(true);
    }

    /// 取消删除确认。
    pub(super) fn cancel_delete_selected(self: &Rc<Self>) {
        if let Some(window) = duplicates_window() {
            window.set_duplicates_confirm_visible(false);
        }
    }

    /// 确认删除：逐组把勾选的副本移入废纸篓（core 校验「同哈希 + 保留项不在删除列表」）。
    pub(super) fn confirm_delete_selected(self: &Rc<Self>) {
        let Some(window) = duplicates_window() else {
            return;
        };
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(report) = self
            .inner
            .duplicates
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
        else {
            return;
        };
        let selections = self
            .inner
            .duplicate_selection
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        let plans = delete_plans(&report, &selections);
        if plans.is_empty() {
            window
                .set_duplicates_status(SharedString::from(crate::tr!("没有勾选任何要删除的副本")));
            window.set_duplicates_confirm_visible(false);
            return;
        }
        window.set_duplicates_confirm_visible(false);
        window.set_duplicates_status(SharedString::from(crate::tr!("正在删除副本…")));
        let inner = Arc::clone(&self.inner);
        let weak = window.as_weak();
        std::thread::spawn(move || {
            let mut deleted = 0usize;
            let mut failures: Vec<String> = Vec::new();
            for (keep, removes) in plans {
                match store.delete_duplicate_copies(keep, &removes) {
                    Ok(summary) => {
                        deleted += summary.deleted as usize;
                        failures.extend(summary.failures);
                    }
                    Err(error) => failures.push(error.to_string()),
                }
            }
            let _ = slint::invoke_from_event_loop(move || {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let mut text = crate::tr!("已删除 {} 个副本", deleted);
                if !failures.is_empty() {
                    text.push_str(&format!("（{}）", failures.join("；")));
                }
                let final_status = SharedString::from(text);
                window.set_duplicates_status(final_status.clone());
                // 删除后重新检测：报告会短一截，勾选按现存组自动过滤；状态保留「已删除 N 份」
                refresh_duplicates_async(inner, window.as_weak(), Some(final_status));
            });
        });
    }

    /// 忽略 / 取消忽略一组（写 `library_settings.duplicateIgnores`）。
    pub(super) fn toggle_duplicate_ignore(self: &Rc<Self>, hash: String) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(window) = duplicates_window() else {
            return;
        };
        let ignored = self
            .inner
            .duplicates
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .and_then(|report| {
                report
                    .groups
                    .iter()
                    .find(|group| group.hash == hash)
                    .map(|group| group.ignored)
            })
            .unwrap_or(false);
        match store.set_duplicate_ignored(&hash, !ignored) {
            Ok(()) => {
                window.set_duplicates_status(SharedString::from(if ignored {
                    crate::tr!("已取消忽略这一组")
                } else {
                    crate::tr!("已忽略这一组（可在「包含已忽略」里找回）")
                }));
                self.refresh_duplicates();
            }
            Err(error) => {
                window.set_duplicates_status(SharedString::from(crate::tr!("忽略失败：{}", error)));
            }
        }
    }

    /// 导出重复项 CSV（选一个目录，core 写 `duplicates.csv`）。
    pub(super) fn export_duplicates(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let include_ignored = duplicates_window()
            .map(|window| window.get_duplicates_include_ignored())
            .unwrap_or(false);
        let dialog = rfd::FileDialog::new().set_title(crate::tr!("选择导出重复项报告的目录"));
        let Some(dir) = dialog.pick_folder() else {
            return;
        };
        match store.export_duplicates_csv(&dir, include_ignored) {
            Ok(path) => set_toast(&self.ui, crate::tr!("已导出重复项报告：{}", path.display())),
            Err(error) => set_toast(&self.ui, crate::tr!("导出失败：{}", error)),
        }
    }
}

/// 后台重新检测，回投到窗口（App 方法、删除完成后的刷新共用）。
///
/// `final_status`：检测成功后写回的状态文案（`None` = 清空）；删除后用它保留「已删除 N 份」。
pub(super) fn refresh_duplicates_async(
    inner: Arc<Inner>,
    weak: slint::Weak<DuplicatesWindow>,
    final_status: Option<SharedString>,
) {
    let Some(store) = inner.store() else {
        return;
    };
    let Some(window) = weak.upgrade() else {
        return;
    };
    let include_ignored = window.get_duplicates_include_ignored();
    window.set_duplicates_status(SharedString::from(crate::tr!("正在检测重复项…")));
    std::thread::spawn(move || {
        let report = store.duplicate_groups(2, include_ignored);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            match report {
                Ok(report) => {
                    let mut selections = inner
                        .duplicate_selection
                        .lock()
                        .map(|slot| slot.clone())
                        .unwrap_or_default();
                    // 只保留仍在报告里的分组勾选，新组给默认值
                    selections
                        .retain(|hash, _| report.groups.iter().any(|group| &group.hash == hash));
                    for group in &report.groups {
                        selections
                            .entry(group.hash.clone())
                            .or_insert_with(|| view::default_selection(group));
                    }
                    if let Ok(mut slot) = inner.duplicate_selection.lock() {
                        *slot = selections;
                    }
                    if let Ok(mut slot) = inner.duplicates.lock() {
                        *slot = Some(report);
                    }
                    push_duplicate_rows_for(&inner, &window);
                    window.set_duplicates_status(final_status.unwrap_or_default());
                }
                Err(error) => {
                    window.set_duplicates_status(SharedString::from(crate::tr!(
                        "检测失败：{}",
                        error
                    )));
                }
            }
        });
    });
}

/// 用当前报告与勾选重建窗口的行模型（不重新查库）；封面缓存命中直接带上、缺的发起解码。
fn push_duplicate_rows_for(inner: &Arc<Inner>, window: &DuplicatesWindow) {
    let report = inner.duplicates.lock().ok().and_then(|slot| slot.clone());
    let selections = inner
        .duplicate_selection
        .lock()
        .map(|slot| slot.clone())
        .unwrap_or_default();
    let Some(report) = report else {
        return;
    };
    let mut rows = view::rows(&report, &selections, util::now_unix());
    let kind = inner.card_cover_kind();
    for row in &mut rows {
        let comic_id = i64::from(row.comic_id);
        if comic_id <= 0 {
            continue;
        }
        match cached_cover(inner, comic_id, kind) {
            Some(image) => row.cover = image,
            None => request_cover_now(inner, comic_id, kind),
        }
    }
    window.set_duplicates_rows(ModelRc::new(VecModel::from(rows)));
    window.set_duplicates_summary(SharedString::from(view::report_summary(
        &report,
        &selections,
    )));
    let (count, _bytes) = view::pending_totals(&report, &selections);
    window.set_duplicates_pending_count(count as i32);
}

/// 只更新勾选状态，保留现有 VecModel 与 ListView 滚动位置。
fn sync_duplicate_selection_rows(inner: &Arc<Inner>, window: &DuplicatesWindow) {
    let report = inner.duplicates.lock().ok().and_then(|slot| slot.clone());
    let selections = inner
        .duplicate_selection
        .lock()
        .map(|slot| slot.clone())
        .unwrap_or_default();
    let Some(report) = report else {
        return;
    };
    let model = window.get_duplicates_rows();
    let mut rows: Vec<crate::DuplicateCopyRow> = (0..model.row_count())
        .filter_map(|index| model.row_data(index))
        .collect();
    if !view::sync_selection_rows(&mut rows, &report, &selections) {
        return;
    }
    for (index, row) in rows.into_iter().enumerate() {
        model.set_row_data(index, row);
    }
    window.set_duplicates_summary(SharedString::from(view::report_summary(
        &report,
        &selections,
    )));
    let (count, _bytes) = view::pending_totals(&report, &selections);
    window.set_duplicates_pending_count(count as i32);
}

/// 当前勾选下每组的删除计划（保留 id + 待删 id 列表）；没有可删的组不进结果。
fn delete_plans(
    report: &comic_library_core::DuplicatesReport,
    selections: &std::collections::HashMap<String, view::GroupSelection>,
) -> Vec<(i64, Vec<i64>)> {
    report
        .groups
        .iter()
        .filter_map(|group| {
            let selection = selections
                .get(&group.hash)
                .cloned()
                .unwrap_or_else(|| view::default_selection(group));
            view::group_delete_plan(group, &selection)
        })
        .collect()
}

/// 主窗口的「重复」入口：打开独立窗口（窗口内的操作走它自己的回调）。
pub(super) fn wire_duplicates(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_open_duplicates(move || this.open_duplicates_window());
}
