//! 「库受损」启动向导（LIB-30 / `docs/05`）：打开库失败且库文件还在时的修复 / 恢复路径。
//!
//! 数据来源：core 的 `maintenance::{diagnose_library, repair_library, restore_library}`——
//! 这三个函数**不经过 `LibraryStore`**（损坏库里 store 本身就打不开）；
//! 消费方：`ui/library-corrupt-dialog.slint`（属性 / 回调见 `app.slint`）。
//!
//! 状态放 `Inner.corrupt`（唯一写入方是本模块）：异步回调只能拿到 `Arc<Inner>` + `Weak<AppWindow>`
//! （`App` 是 `Rc`，不能跨线程）；修复 / 恢复成功后用 [`super::lifecycle::open_library`] 重开。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::lifecycle;
use super::*;
use crate::library::maintenance_view as view;
use comic_library_core::{LibraryDiagnosis, maintenance};

/// 向导状态（库目录 + 重开时要用的设置）。
#[derive(Clone)]
pub(super) struct CorruptLibrary {
    pub(super) root: PathBuf,
    /// 重开成功后要不要挂「启动时增量扫描」（`scan.updateOnStartup`）。
    pub(super) update_on_startup: bool,
    /// 备份文件路径（与向导里的行号一一对应）：库文件坏了读不出 `backup_history`，
    /// 只能按路径恢复（`restore_library_file`）。
    pub(super) backups: Vec<PathBuf>,
}

impl App {
    /// 「尝试修复」：core 的轻度修复；通过就直接重开，不通过就引导从备份恢复。
    pub(super) fn corrupt_repair(self: &Rc<Self>) {
        let Some(state) = self.corrupt_state() else {
            return;
        };
        self.set_corrupt_busy(true);
        let weak = self.ui.clone();
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            let outcome = maintenance::repair_library(&state.root, false, util::now_unix());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok(report) if report.ok => {
                        ui.set_show_corrupt(false);
                        tracing::info!("库修复通过，重新打开");
                        lifecycle::open_library(
                            &weak,
                            &inner,
                            state.root,
                            false,
                            state.update_on_startup,
                        );
                    }
                    Ok(report) => {
                        ui.set_corrupt_busy(false);
                        ui.set_corrupt_status(SharedString::from(crate::tr!(
                            "{}。建议从备份恢复（或取消后手工重建）",
                            view::repair_report(&report)
                        )));
                        ui.set_corrupt_status_error(true);
                    }
                    Err(error) => {
                        ui.set_corrupt_busy(false);
                        ui.set_corrupt_status(SharedString::from(crate::tr!(
                            "修复失败：{}（可以试试从备份恢复）",
                            error
                        )));
                        ui.set_corrupt_status_error(true);
                    }
                }
            });
        });
    }

    /// 展开 / 收起备份列表。
    pub(super) fn corrupt_toggle_backups(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            let next = !ui.get_corrupt_show_backups();
            ui.set_corrupt_show_backups(next);
        }
    }

    /// 「从备份恢复」：恢复成功后重新打开。
    pub(super) fn corrupt_restore(self: &Rc<Self>, row_index: i64) {
        let Some(state) = self.corrupt_state() else {
            return;
        };
        let Some(backup_path) = usize::try_from(row_index)
            .ok()
            .and_then(|index| state.backups.get(index))
            .cloned()
        else {
            return;
        };
        self.set_corrupt_busy(true);
        let weak = self.ui.clone();
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            let outcome =
                maintenance::restore_library_file(&state.root, &backup_path, util::now_unix());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok(result) => {
                        ui.set_show_corrupt(false);
                        tracing::info!(backup = %backup_path.display(), "已从备份恢复，重新打开");
                        set_status(&weak, view::restore_done(&result));
                        lifecycle::open_library(
                            &weak,
                            &inner,
                            state.root,
                            false,
                            state.update_on_startup,
                        );
                    }
                    Err(error) => {
                        ui.set_corrupt_busy(false);
                        ui.set_corrupt_status(SharedString::from(crate::tr!(
                            "恢复失败：{}",
                            error
                        )));
                        ui.set_corrupt_status_error(true);
                    }
                }
            });
        });
    }

    /// 「重新打开」：关掉向导再走正常的打开流程。
    pub(super) fn corrupt_reopen(self: &Rc<Self>) {
        let Some(state) = self.corrupt_state() else {
            return;
        };
        self.corrupt_cancel();
        self.open_library_at(state.root, false);
    }

    /// 「取消」：清状态、关向导（当前已打开的库不受影响）。
    pub(super) fn corrupt_cancel(self: &Rc<Self>) {
        if let Ok(mut slot) = self.inner.corrupt.lock() {
            *slot = None;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_corrupt(false);
            ui.set_corrupt_busy(false);
            ui.set_corrupt_status(SharedString::default());
        }
    }

    fn corrupt_state(self: &Rc<Self>) -> Option<CorruptLibrary> {
        self.inner.corrupt.lock().ok().and_then(|slot| slot.clone())
    }

    fn set_corrupt_busy(self: &Rc<Self>, busy: bool) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_corrupt_busy(busy);
        }
    }
}

/// 展示向导（诊断结果 → 文案 + 备份列表），并把状态存进 `Inner.corrupt`。
pub(super) fn show_corrupt_dialog(
    ui: &AppWindow,
    inner: &Arc<Inner>,
    root: PathBuf,
    update_on_startup: bool,
    diagnosis: LibraryDiagnosis,
) {
    let path_text = root.display().to_string();
    let backups: Vec<BackupRow> = diagnosis
        .backups
        .iter()
        .enumerate()
        .map(|(index, entry)| view::backup_file_row(index, entry))
        .collect();
    let backup_paths: Vec<PathBuf> = diagnosis
        .backups
        .iter()
        .map(|entry| PathBuf::from(&entry.file_path))
        .collect();
    let has_backups = !backups.is_empty();
    if let Ok(mut slot) = inner.corrupt.lock() {
        *slot = Some(CorruptLibrary {
            root,
            update_on_startup,
            backups: backup_paths,
        });
    }
    ui.set_corrupt_path(SharedString::from(path_text.clone()));
    ui.set_corrupt_diagnosis(SharedString::from(view::diagnosis_report(
        &path_text, &diagnosis,
    )));
    ui.set_corrupt_backups(ModelRc::new(VecModel::from(backups)));
    // 没有备份时直接把「这个库还没有备份」摊开，省一次点击
    ui.set_corrupt_show_backups(!has_backups);
    ui.set_corrupt_busy(false);
    ui.set_corrupt_status(SharedString::from(if has_backups {
        crate::tr!("先试「尝试修复」；修复不了就「从备份恢复」")
    } else {
        crate::tr!("没有可用备份：只能尝试修复，或取消后手工处理")
    }));
    ui.set_corrupt_status_error(false);
    ui.set_show_corrupt(true);
    tracing::warn!(root = %path_text, "库受损，已弹出修复向导");
}

/// 「库受损」向导的回调接线（LIB-30；由 `app/wire.rs` 调用）。
pub(super) fn wire_corrupt(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_corrupt_repair(move || this.corrupt_repair());

    let this = Rc::clone(app);
    ui.on_corrupt_toggle_backups(move || this.corrupt_toggle_backups());

    let this = Rc::clone(app);
    ui.on_corrupt_restore(move |backup_id| this.corrupt_restore(backup_id as i64));

    let this = Rc::clone(app);
    ui.on_corrupt_reopen(move || this.corrupt_reopen());

    let this = Rc::clone(app);
    ui.on_corrupt_cancel(move || this.corrupt_cancel());
}
