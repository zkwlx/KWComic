//! 「查找重复项」对话框（GAP-P1-4 / LIB-29）：
//! 按内容哈希检测重复 → 每组选保留项、勾选待删副本 → 删除 / 忽略 / 导出 CSV。
//!
//! 数据来源：core 的 `duplicate_groups` / `set_duplicate_ignored` / `delete_duplicate_copies` /
//! `export_duplicates_csv`；消费方：`ui/duplicates-dialogs.slint`。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::delete::*;
#[allow(unused_imports)]
use super::lifecycle::*;
#[allow(unused_imports)]
use super::metadata::*;
#[allow(unused_imports)]
use super::numbers::*;
#[allow(unused_imports)]
use super::organize::*;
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
#[allow(unused_imports)]
use super::view::*;
use super::*;
use crate::library::duplicates_view as view;

impl App {
    /// 打开「查找重复项」对话框（GAP-P1-4）。
    pub(super) fn open_duplicates_dialog(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_duplicates_status(SharedString::default());
        ui.set_duplicates_confirm(SharedString::default());
        ui.set_duplicates_confirm_hash(SharedString::default());
        ui.set_show_duplicates(true);
        self.refresh_duplicates();
    }

    /// 重新检测（勾选「包含已忽略」时连忽略组一起列）。
    pub(super) fn refresh_duplicates(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let include_ignored = ui.get_duplicates_include_ignored();
        ui.set_duplicates_status(SharedString::from(crate::tr!("正在检测重复项…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let report = store.duplicate_groups(2, include_ignored);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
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
                        selections.retain(|hash, _| {
                            report.groups.iter().any(|group| &group.hash == hash)
                        });
                        for group in &report.groups {
                            selections
                                .entry(group.hash.clone())
                                .or_insert_with(|| view::default_selection(group));
                        }
                        if let Ok(mut slot) = inner.duplicate_selection.lock() {
                            *slot = selections.clone();
                        }
                        let model = view::rows(&report, &selections);
                        let summary = view::report_summary(&report);
                        if let Ok(mut slot) = inner.duplicates.lock() {
                            *slot = Some(report);
                        }
                        ui.set_duplicates_rows(ModelRc::new(VecModel::from(model)));
                        ui.set_duplicates_summary(SharedString::from(summary));
                        ui.set_duplicates_status(SharedString::default());
                        refresh_missing_text_of(&inner, &weak);
                    }
                    Err(error) => {
                        ui.set_duplicates_status(SharedString::from(crate::tr!(
                            "检测失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 用当前报告与勾选重建行模型（不重新查库）。
    fn push_duplicate_rows(inner: &Arc<Inner>, ui: &AppWindow) {
        let report = inner.duplicates.lock().ok().and_then(|slot| slot.clone());
        let selections = inner
            .duplicate_selection
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        let Some(report) = report else {
            return;
        };
        ui.set_duplicates_rows(ModelRc::new(VecModel::from(view::rows(
            &report,
            &selections,
        ))));
        ui.set_duplicates_summary(SharedString::from(view::report_summary(&report)));
    }

    fn group_selection(&self, hash: &str) -> Option<(DuplicatesReport, view::GroupSelection)> {
        let report = self.inner.duplicates.lock().ok()?.clone()?;
        let selection = self
            .inner
            .duplicate_selection
            .lock()
            .ok()
            .and_then(|slot| slot.get(hash).cloned())?;
        Some((report, selection))
    }

    /// 点某份副本的「保留」：其它副本全部标为待删。
    pub(super) fn set_duplicate_keeper(self: &Rc<Self>, comic_id: i64) {
        let Some(ui) = self.ui.upgrade() else {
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
        let selection = view::select_keeper(group, comic_id);
        if let Ok(mut slot) = self.inner.duplicate_selection.lock() {
            slot.insert(group.hash.clone(), selection);
        }
        Self::push_duplicate_rows(&self.inner, &ui);
    }

    /// 勾选 / 取消某份副本的「删除」（保留项不能勾）。
    pub(super) fn toggle_duplicate_remove(self: &Rc<Self>, comic_id: i64) {
        let Some(ui) = self.ui.upgrade() else {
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
        let hash = group.hash.clone();
        let mut selections = self
            .inner
            .duplicate_selection
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        let selection = selections
            .entry(hash)
            .or_insert_with(|| view::default_selection(group));
        if selection.keep_comic_id == comic_id {
            return; // 保留项本身不能删除，与 core 的「至少留一份」一致
        }
        if let Some(index) = selection
            .remove_comic_ids
            .iter()
            .position(|id| *id == comic_id)
        {
            selection.remove_comic_ids.remove(index);
        } else {
            selection.remove_comic_ids.push(comic_id);
        }
        if let Ok(mut slot) = self.inner.duplicate_selection.lock() {
            *slot = selections;
        }
        Self::push_duplicate_rows(&self.inner, &ui);
    }

    /// 「删除选中副本…」：先给确认文案（预计释放空间），确认后才真删。
    pub(super) fn request_delete_duplicates(self: &Rc<Self>, hash: String) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some((report, selection)) = self.group_selection(&hash) else {
            return;
        };
        let Some(group) = report.groups.iter().find(|group| group.hash == hash) else {
            return;
        };
        if selection.remove_comic_ids.is_empty() {
            ui.set_duplicates_status(SharedString::from(crate::tr!("没有勾选任何要删除的副本")));
            return;
        }
        let bytes = view::pending_bytes(group, &selection);
        ui.set_duplicates_confirm(SharedString::from(crate::tr!(
            "将把 {} 个副本移入废纸篓（可恢复），预计释放 {}。",
            selection.remove_comic_ids.len(),
            util::format_bytes(bytes),
        )));
        ui.set_duplicates_confirm_hash(SharedString::from(hash));
    }

    /// 确认删除：core 只允许删「同哈希、且保留项不在删除列表里」的副本。
    pub(super) fn confirm_delete_duplicates(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let hash = ui.get_duplicates_confirm_hash().to_string();
        let Some((report, selection)) = self.group_selection(&hash) else {
            return;
        };
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(group) = report.groups.iter().find(|group| group.hash == hash) else {
            return;
        };
        let keep = selection.keep_comic_id;
        let mut removes = selection.remove_comic_ids.clone();
        removes.retain(|id| *id != keep);
        if removes.is_empty() {
            ui.set_duplicates_status(SharedString::from(crate::tr!("至少要保留一份副本")));
            return;
        }
        let _ = group;
        ui.set_duplicates_confirm(SharedString::default());
        ui.set_duplicates_status(SharedString::from(crate::tr!("正在删除副本…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store.delete_duplicate_copies(keep, &removes);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok(summary) => {
                        let mut text = crate::tr!("已删除 {} 个副本", summary.deleted);
                        if !summary.failures.is_empty() {
                            text.push_str(&format!("（{}）", summary.failures.join("；")));
                        }
                        ui.set_duplicates_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                        refresh_missing_text_of(&inner, &weak);
                    }
                    Err(error) => {
                        ui.set_duplicates_status(SharedString::from(crate::tr!(
                            "删除失败：{}",
                            error
                        )));
                    }
                }
            });
        });
        self.refresh_duplicates();
    }

    /// 取消「删除选中副本」确认。
    pub(super) fn cancel_delete_duplicates(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_duplicates_confirm(SharedString::default());
            ui.set_duplicates_confirm_hash(SharedString::default());
        }
    }

    /// 忽略 / 取消忽略一组（写 `library_settings.duplicateIgnores`）。
    pub(super) fn toggle_duplicate_ignore(self: &Rc<Self>, hash: String) {
        let Some(store) = self.inner.store() else {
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
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_duplicates_status(SharedString::from(if ignored {
                        crate::tr!("已取消忽略这一组")
                    } else {
                        crate::tr!("已忽略这一组（可在「包含已忽略」里找回）")
                    }));
                }
                self.refresh_duplicates();
            }
            Err(error) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_duplicates_status(SharedString::from(crate::tr!("忽略失败：{}", error)));
                }
            }
        }
    }

    /// 导出重复项 CSV（选一个目录，core 写 `duplicates.csv`）。
    pub(super) fn export_duplicates(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let include_ignored = self
            .ui
            .upgrade()
            .map(|ui| ui.get_duplicates_include_ignored())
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

/// 后台线程里刷新「清理缺失记录（N 条）」按钮文案。
pub(super) fn refresh_missing_text_of(inner: &Arc<Inner>, weak: &slint::Weak<AppWindow>) {
    let Some(store) = inner.store() else {
        return;
    };
    let missing = store.count_missing().unwrap_or(0);
    let text = if missing == 0 {
        String::new()
    } else {
        crate::tr!("清理缺失记录（{} 条）", missing,)
    };
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_duplicates_missing_text(SharedString::from(text));
        }
    });
}

/// 重复项 / 删除确认对话框的 Slint 回调接线（由 `App::wire` 调用）。
pub(super) fn wire_duplicates(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_open_duplicates(move || this.open_duplicates_dialog());

    let this = Rc::clone(app);
    ui.on_refresh_duplicates(move || this.refresh_duplicates());

    let this = Rc::clone(app);
    ui.on_set_duplicate_keeper(move |comic_id| this.set_duplicate_keeper(comic_id as i64));

    let this = Rc::clone(app);
    ui.on_toggle_duplicate_remove(move |comic_id| this.toggle_duplicate_remove(comic_id as i64));

    let this = Rc::clone(app);
    ui.on_request_delete_duplicates(move |hash| {
        this.request_delete_duplicates(hash.to_string());
    });

    let this = Rc::clone(app);
    ui.on_confirm_delete_duplicates(move || this.confirm_delete_duplicates());

    let this = Rc::clone(app);
    ui.on_cancel_delete_duplicates(move || this.cancel_delete_duplicates());

    let this = Rc::clone(app);
    ui.on_toggle_duplicate_ignore(move |hash| this.toggle_duplicate_ignore(hash.to_string()));

    let this = Rc::clone(app);
    ui.on_export_duplicates(move || this.export_duplicates());

    let this = Rc::clone(app);
    ui.on_purge_missing(move || this.purge_missing());

    let this = Rc::clone(app);
    ui.on_close_duplicates(move || {
        if let Some(ui) = this.ui.upgrade() {
            ui.set_show_duplicates(false);
        }
    });
}
