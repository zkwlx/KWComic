//! 删除与从库移除（GAP-P1-4 / LIB-18）：单删 / 批量删（移到废纸篓 或 仅移除记录）。
//!
//! 数据来源：core 的 `delete_many(ids, delete_file)`。
//! 消费方：卡片右键菜单、批量条、删除确认对话框。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::*;
use std::collections::HashSet;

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
        let preview = self
            .inner
            .results
            .lock()
            .map(|rows| delete_preview(&rows, &targets))
            .unwrap_or_default();
        if let Ok(mut slot) = self.inner.delete_targets.lock() {
            *slot = targets.clone();
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_delete_confirm_text(SharedString::from(crate::tr!(
                "将处理 {} 部漫画：{}。移到废纸篓可以从系统废纸篓恢复；「仅移除记录」保留磁盘文件（下次扫描会重新加入）。",
                targets.len(),
                preview,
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
        // 破坏性操作的审计线索：记录数量 / 模式，便于事后从日志确认批次规模。
        tracing::info!(count = targets.len(), delete_file, "确认删除漫画");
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
}

/// 删除确认里的标题预览：最多 3 个，长标题截断，避免对话框被长文件名撑爆。
fn delete_preview(rows: &[ComicRow], targets: &[i64]) -> String {
    const PREVIEW_LIMIT: usize = 3;
    const TITLE_CHARS: usize = 16;

    let target_set: HashSet<i64> = targets.iter().copied().collect();
    let mut matched = rows
        .iter()
        .filter(|row| target_set.contains(&row.id))
        .map(|row| short_title(&super::rows::display_title(row), TITLE_CHARS));
    let names: Vec<String> = matched.by_ref().take(PREVIEW_LIMIT).collect();
    let mut preview = names.join("、");
    if matched.next().is_some() {
        preview.push_str(&crate::tr!(" 等"));
    }
    preview
}

fn short_title(title: &str, limit: usize) -> String {
    let mut chars = title.chars();
    let head: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        title.to_string()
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
