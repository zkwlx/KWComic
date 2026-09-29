//! 整理对话框（GAP-P1-3）：LIB-26 按元数据重命名 / LIB-27 整理到文件夹。
//!
//! 数据来源：core 的 `organize_*`（预览六类状态、应用、按批次撤销、未完成批次）。
//! 消费方：`ui/tidy-dialogs.slint` 的「整理文件」对话框（预览 → 应用 → 撤销）。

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
use super::numbers::*;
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
use crate::library::organize_view as view;

impl App {
    /// 目标集合：右键那部在选中集合里就用整个选择，否则只处理它自己。
    pub(super) fn organize_targets_for(&self, comic_id: i64) -> Vec<i64> {
        let selected = self.selected_ids();
        if selected.contains(&comic_id) && selected.len() > 1 {
            return self.ids_in_view_order(&selected);
        }
        vec![comic_id]
    }

    /// 打开整理对话框（GAP-P1-3）：清空上次预览，先做一次默认模板的预览。
    pub(super) fn open_organize_dialog(self: &Rc<Self>, comic_id: i64) {
        let targets = self.organize_targets_for(comic_id);
        if targets.is_empty() {
            return;
        }
        if let Ok(mut slot) = self.inner.organize_targets.lock() {
            *slot = targets.clone();
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_organize_mode(0);
        ui.set_organize_template(SharedString::from("{series} {number:000}"));
        ui.set_organize_only_changes(false);
        ui.set_organize_rows(ModelRc::default());
        ui.set_organize_run_id(-1);
        ui.set_organize_status(SharedString::from(crate::tr!(
            "将对 {} 部漫画整理文件；先点「预览」确认结果。",
            targets.len(),
        )));
        ui.set_show_organize(true);
        self.refresh_organize_unfinished();
        self.preview_organize();
    }

    /// 右键菜单的「重命名文件… / 整理到文件夹…」：mode 决定模板与预览路径（0 / 1）。
    pub(super) fn open_organize_dialog_mode(self: &Rc<Self>, comic_id: i64, mode: i32) {
        self.open_organize_dialog(comic_id);
        if mode == 1
            && let Some(ui) = self.ui.upgrade()
        {
            ui.set_organize_mode(1);
            ui.set_organize_template(SharedString::from("{series}/{series} {number:000}"));
            self.preview_organize();
        }
    }

    /// 未完成批次提示（LIB-26 的「上次整理未完成」入口）。
    pub(super) fn refresh_organize_unfinished(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let runs = store.unfinished_organize_runs().unwrap_or_default();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_organize_unfinished(SharedString::from(view::unfinished_text(&runs)));
        }
    }

    /// 预览（只读）：模板 + 目标集合 → 逐行状态；结果在后台线程算完回 UI 线程写模型。
    pub(super) fn preview_organize(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let template = ui.get_organize_template().to_string();
        let folder_mode = ui.get_organize_mode() == 1;
        let targets = self
            .inner
            .organize_targets
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        if targets.is_empty() {
            return;
        }
        ui.set_organize_status(SharedString::from(crate::tr!("正在生成预览…")));
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let preview = if folder_mode {
                store.organize_folder_preview(&targets, &template)
            } else {
                store.organize_preview(&targets, &template)
            };
            let payload = match preview {
                Ok(rows) => Ok((rows.clone(), view::preview_summary(&rows))),
                Err(error) => Err(crate::tr!("预览失败：{}", error)),
            };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match payload {
                    Ok((rows, text)) => {
                        let model: Vec<OrganizeRow> = rows.iter().map(view::row_of).collect();
                        ui.set_organize_rows(ModelRc::new(VecModel::from(model)));
                        ui.set_organize_status(SharedString::from(text));
                    }
                    Err(message) => ui.set_organize_status(SharedString::from(message)),
                }
            });
        });
    }

    /// 应用：用当前模板重新算一遍（避免拿旧预览），再逐行改名并记批次。
    pub(super) fn apply_organize(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let template = ui.get_organize_template().to_string();
        let folder_mode = ui.get_organize_mode() == 1;
        let targets = self
            .inner
            .organize_targets
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        if targets.is_empty() {
            return;
        }
        ui.set_organize_status(SharedString::from(crate::tr!("正在应用…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let now = util::now_unix();
            let preview = if folder_mode {
                store.organize_folder_preview(&targets, &template)
            } else {
                store.organize_preview(&targets, &template)
            };
            let outcome = match preview {
                Ok(rows) => {
                    let summary = if folder_mode {
                        store.organize_folder_apply(&rows, &template, now)
                    } else {
                        store.organize_apply(&rows, &template, now)
                    };
                    summary.map(|summary| (summary.run_id, view::apply_summary(&summary)))
                }
                Err(error) => Err(error),
            };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok((run_id, text)) => {
                        ui.set_organize_run_id(run_id.unwrap_or(-1) as i32);
                        ui.set_organize_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                        refresh_organize_unfinished_of(&inner, &weak);
                    }
                    Err(error) => {
                        ui.set_organize_status(SharedString::from(crate::tr!(
                            "应用失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 撤销一次批次（「撤销本次整理」与「撤销上次未完成」共用入口）。
    pub(super) fn undo_organize_run(self: &Rc<Self>, run_id: i64) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_organize_status(SharedString::from(crate::tr!("正在撤销…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store
                .organize_undo(run_id, util::now_unix())
                .map(|summary| view::undo_summary(&summary))
                .map_err(|error| error.to_string());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok(text) => {
                        ui.set_organize_run_id(-1);
                        ui.set_organize_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                        refresh_organize_unfinished_of(&inner, &weak);
                    }
                    Err(error) => {
                        ui.set_organize_status(SharedString::from(crate::tr!(
                            "撤销失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }
}

/// 后台线程里刷新「未完成批次」提示（撤销完成后调用）。
pub(super) fn refresh_organize_unfinished_of(inner: &Arc<Inner>, weak: &slint::Weak<AppWindow>) {
    let Some(store) = inner.store() else {
        return;
    };
    let text = view::unfinished_text(&store.unfinished_organize_runs().unwrap_or_default());
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_organize_unfinished(SharedString::from(text));
        }
    });
}

/// 整理 / 编号对话框的 Slint 回调接线（由 `App::wire` 调用）。
pub(super) fn wire_tidy(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_open_organize(move |comic_id, mode| {
        this.open_organize_dialog_mode(comic_id as i64, mode);
    });

    let this = Rc::clone(app);
    ui.on_preview_organize(move || this.preview_organize());

    let this = Rc::clone(app);
    ui.on_apply_organize(move || this.apply_organize());

    let this = Rc::clone(app);
    ui.on_undo_organize(move || {
        let run_id = this
            .ui
            .upgrade()
            .map(|ui| ui.get_organize_run_id() as i64)
            .unwrap_or(-1);
        if run_id >= 0 {
            this.undo_organize_run(run_id);
        }
    });

    let this = Rc::clone(app);
    ui.on_undo_unfinished(move || {
        let Some(store) = this.inner.store() else {
            return;
        };
        let runs = store.unfinished_organize_runs().unwrap_or_default();
        let Some((run_id, kind, _)) = runs.first().cloned() else {
            if let Some(ui) = this.ui.upgrade() {
                ui.set_organize_unfinished(SharedString::default());
            }
            return;
        };
        if kind == "assign_numbers" {
            this.undo_numbers_run(run_id);
        } else {
            this.undo_organize_run(run_id);
        }
    });

    let this = Rc::clone(app);
    ui.on_close_organize(move || {
        if let Some(ui) = this.ui.upgrade() {
            ui.set_show_organize(false);
        }
    });

    let this = Rc::clone(app);
    ui.on_open_numbers(move || this.open_numbers_dialog());

    let this = Rc::clone(app);
    ui.on_preview_numbers(move || this.preview_numbers());

    let this = Rc::clone(app);
    ui.on_apply_numbers(move || this.apply_numbers());

    let this = Rc::clone(app);
    ui.on_undo_numbers(move || {
        let run_id = this
            .ui
            .upgrade()
            .map(|ui| ui.get_numbers_run_id() as i64)
            .unwrap_or(-1);
        if run_id >= 0 {
            this.undo_numbers_run(run_id);
        }
    });

    let this = Rc::clone(app);
    ui.on_undo_last_numbers(move || this.undo_last_numbers());

    let this = Rc::clone(app);
    ui.on_move_in_list(move |comic_id, delta| {
        this.move_in_list(comic_id as i64, delta);
    });

    let this = Rc::clone(app);
    ui.on_close_numbers(move || {
        if let Some(ui) = this.ui.upgrade() {
            ui.set_show_numbers(false);
        }
    });
}
