//! 删除与从库移除（GAP-P1-4 / LIB-18）：
//! 单删 / 批量删（移到废纸篓 或 仅移除记录）+ 清理缺失记录。
//!
//! 数据来源：core 的 `delete_many(ids, delete_file)` / `purge_missing` / `count_missing`。
//! 消费方：卡片右键菜单、批量条、重复项对话框的「清理缺失记录」。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::duplicates::*;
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

impl App {
    /// 右键「删除…」：右键那部在选中集合里就整批处理，否则只处理它自己。
    pub(super) fn request_delete_comics(self: &Rc<Self>, comic_id: i64) {
        let targets = self.organize_targets_for(comic_id);
        self.open_delete_confirm(targets);
    }

    /// 批量条的「删除…」：处理当前选中集合。
    pub(super) fn request_delete_selection(self: &Rc<Self>) {
        let targets = self.ids_in_view_order(&self.selected_ids());
        self.open_delete_confirm(targets);
    }

    fn open_delete_confirm(self: &Rc<Self>, targets: Vec<i64>) {
        if targets.is_empty() {
            return;
        }
        if let Ok(mut slot) = self.inner.delete_targets.lock() {
            *slot = targets.clone();
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_delete_confirm_text(SharedString::from(crate::tr!(
                "将处理 {} 部漫画：移到废纸篓可以从系统废纸篓恢复；「仅移除记录」保留磁盘文件（下次扫描会重新加入）。",
                targets.len(),
            )));
            ui.set_show_delete_confirm(true);
        }
    }

    /// 确认删除：`delete_file = true` 移入废纸篓，false 只删库记录。
    pub(super) fn confirm_delete_comics(self: &Rc<Self>, delete_file: bool) {
        let targets = self
            .inner
            .delete_targets
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        let Some(store) = self.inner.store() else {
            return;
        };
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_delete_confirm(false);
            ui.set_delete_confirm_text(SharedString::default());
        }
        if targets.is_empty() {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store.delete_many(&targets, delete_file);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok(count) => {
                        let action = if delete_file {
                            crate::tr!("已移入废纸篓")
                        } else {
                            crate::tr!("已从库中移除")
                        };
                        ui.set_toast_text(SharedString::from(crate::tr!(
                            "{} {} 部",
                            action,
                            count
                        )));
                        if let Ok(mut slot) = inner.selected_ids.lock() {
                            slot.clear();
                        }
                        if let Ok(mut slot) = inner.delete_targets.lock() {
                            slot.clear();
                        }
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                        refresh_missing_text_of(&inner, &weak);
                    }
                    Err(error) => {
                        ui.set_toast_text(SharedString::from(crate::tr!("删除失败：{}", error)));
                    }
                }
            });
        });
    }

    /// 取消删除确认。
    pub(super) fn cancel_delete_comics(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_delete_confirm(false);
            ui.set_delete_confirm_text(SharedString::default());
        }
        if let Ok(mut slot) = self.inner.delete_targets.lock() {
            slot.clear();
        }
    }

    /// 清理缺失记录（LIB-18：磁盘上没有文件的记录直接删）。
    pub(super) fn purge_missing(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        match store.purge_missing() {
            Ok(count) => {
                set_toast(&self.ui, crate::tr!("已清理 {} 条缺失记录", count));
                refresh_all_async(Arc::clone(&self.inner), self.ui.clone());
                refresh_missing_text_of(&self.inner, &self.ui);
            }
            Err(error) => set_toast(&self.ui, crate::tr!("清理失败：{}", error)),
        }
    }
}

/// 删除相关的 Slint 回调接线（由 `App::wire` 调用）。
pub(super) fn wire_delete(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_request_delete_comics(move |comic_id| this.request_delete_comics(comic_id as i64));

    let this = Rc::clone(app);
    ui.on_request_delete_selection(move || this.request_delete_selection());

    let this = Rc::clone(app);
    ui.on_confirm_delete_comics(move |delete_file| this.confirm_delete_comics(delete_file));

    let this = Rc::clone(app);
    ui.on_cancel_delete_comics(move || this.cancel_delete_comics());
}
