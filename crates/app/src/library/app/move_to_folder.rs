//! 移动到目录：选中漫画 → 指定一个库内目标目录 → 移动 / 撤销。
//!
//! 这是原「归集到作者目录」的收敛版：不做作者分组、不解析模板，只移动当前选中集合。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::*;
use comic_library_core::{ConflictPolicy, MoveTarget, RenameSummary, UndoSummary};

#[derive(Debug, Default)]
pub(super) struct MoveToFolderState {
    comic_ids: Vec<i64>,
    target_path: String,
    auto_suffix: bool,
    run_id: Option<i64>,
}

impl App {
    pub(super) fn open_move_to_folder(self: &Rc<Self>, comic_id: Option<i64>) {
        let ids = match comic_id {
            Some(id) => self.organize_targets_for(id),
            None => self.selected_ids(),
        };
        if ids.is_empty() {
            return;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Ok(mut state) = self.inner.move_to_folder.lock() {
            *state = MoveToFolderState {
                comic_ids: ids.clone(),
                auto_suffix: true,
                ..MoveToFolderState::default()
            };
        }
        ui.set_move_to_folder_count(ids.len() as i32);
        ui.set_move_to_folder_target(SharedString::default());
        ui.set_move_to_folder_status(SharedString::from(crate::tr!(
            "选择目标目录后移动 {} 部漫画",
            ids.len()
        )));
        ui.set_move_to_folder_auto_suffix(true);
        ui.set_move_to_folder_run_id(-1);
        ui.set_show_move_to_folder(true);
    }

    pub(super) fn edit_move_to_folder_target(self: &Rc<Self>, path: String) {
        if let Ok(mut state) = self.inner.move_to_folder.lock() {
            state.target_path = path.trim_matches('/').to_string();
        }
    }

    pub(super) fn choose_move_to_folder_target(self: &Rc<Self>) {
        let Some(root) = self.inner.library.lock().ok().and_then(|slot| {
            slot.as_ref()
                .map(|library| PathBuf::from(&library.root_path))
        }) else {
            return;
        };
        let Some(folder) = rfd::FileDialog::new()
            .set_title(crate::tr!("选择目标目录"))
            .set_directory(&root)
            .pick_folder()
        else {
            return;
        };
        let Ok(relative) = folder.strip_prefix(&root) else {
            if let Some(ui) = self.ui.upgrade() {
                ui.set_move_to_folder_status(SharedString::from(crate::tr!(
                    "目标目录必须在当前书库内"
                )));
            }
            return;
        };
        self.edit_move_to_folder_target(relative.to_string_lossy().to_string());
        if let Some(ui) = self.ui.upgrade() {
            ui.set_move_to_folder_target(SharedString::from(
                relative.to_string_lossy().to_string(),
            ));
        }
    }

    pub(super) fn set_move_to_folder_auto_suffix(self: &Rc<Self>, enabled: bool) {
        if let Ok(mut state) = self.inner.move_to_folder.lock() {
            state.auto_suffix = enabled;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_move_to_folder_auto_suffix(enabled);
        }
    }

    pub(super) fn apply_move_to_folder(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let (ids, target_path, auto_suffix) = self
            .inner
            .move_to_folder
            .lock()
            .map(|state| {
                (
                    state.comic_ids.clone(),
                    state.target_path.clone(),
                    state.auto_suffix,
                )
            })
            .unwrap_or_default();
        let target_path = target_path.trim_matches('/').to_string();
        if target_path.is_empty() {
            ui.set_move_to_folder_status(SharedString::from(crate::tr!("请选择或填写目标目录")));
            return;
        }
        if ids.is_empty() {
            return;
        }
        let policy = if auto_suffix {
            ConflictPolicy::AutoSuffix
        } else {
            ConflictPolicy::Skip
        };
        let targets: Vec<MoveTarget> = ids
            .into_iter()
            .map(|comic_id| MoveTarget {
                comic_id,
                target_dir: target_path.clone(),
            })
            .collect();
        ui.set_move_to_folder_status(SharedString::from(crate::tr!("正在移动…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let now = util::now_unix();
            let outcome = store
                .organize_move_preview(&targets, policy)
                .and_then(|rows| store.organize_move_apply(&rows, now))
                .map(|summary| (summary.run_id, summary_text(&summary)));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok((run_id, text)) => {
                        if let Ok(mut state) = inner.move_to_folder.lock() {
                            state.run_id = run_id;
                        }
                        ui.set_move_to_folder_run_id(run_id.unwrap_or(-1) as i32);
                        ui.set_move_to_folder_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                    }
                    Err(error) => ui.set_move_to_folder_status(SharedString::from(crate::tr!(
                        "移动失败：{}",
                        error
                    ))),
                }
            });
        });
    }

    pub(super) fn undo_move_to_folder(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let run_id = ui.get_move_to_folder_run_id() as i64;
        if run_id < 0 {
            return;
        }
        ui.set_move_to_folder_status(SharedString::from(crate::tr!("正在撤销…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store
                .organize_undo(run_id, util::now_unix())
                .map(|summary| undo_text(&summary));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok(text) => {
                        ui.set_move_to_folder_run_id(-1);
                        ui.set_move_to_folder_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                    }
                    Err(error) => ui.set_move_to_folder_status(SharedString::from(crate::tr!(
                        "撤销失败：{}",
                        error
                    ))),
                }
            });
        });
    }

    pub(super) fn close_move_to_folder(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_move_to_folder(false);
        }
    }
}

fn summary_text(summary: &RenameSummary) -> String {
    crate::tr!(
        "已移动 {} 部 · 跳过 {} · 失败 {}",
        summary.renamed,
        summary.skipped,
        summary.failed
    )
}

fn undo_text(summary: &UndoSummary) -> String {
    crate::tr!("已撤销 {} 部 · 失败 {}", summary.restored, summary.failed)
}

pub(super) fn wire_move_to_folder(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_open_move_to_folder(move |comic_id| {
        this.open_move_to_folder((comic_id >= 0).then_some(comic_id as i64));
    });
    let this = Rc::clone(app);
    ui.on_edit_move_to_folder_target(move |path| {
        this.edit_move_to_folder_target(path.to_string());
    });
    let this = Rc::clone(app);
    ui.on_choose_move_to_folder_target(move || this.choose_move_to_folder_target());
    let this = Rc::clone(app);
    ui.on_set_move_to_folder_auto_suffix(move |enabled| {
        this.set_move_to_folder_auto_suffix(enabled);
    });
    let this = Rc::clone(app);
    ui.on_apply_move_to_folder(move || this.apply_move_to_folder());
    let this = Rc::clone(app);
    ui.on_undo_move_to_folder(move || this.undo_move_to_folder());
    let this = Rc::clone(app);
    ui.on_close_move_to_folder(move || this.close_move_to_folder());
}
