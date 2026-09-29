//! 维护对话框（GAP-P1-5 / LIB-30）：立即备份 / 备份历史（恢复·删除）/ 快速与深度修复 /
//! 重建索引 / 体检（当前库与任意库目录）/ 对库目录做修复。
//!
//! 数据来源：core 的 `backup_now` / `backups` / `restore_backup` / `repair` / `rebuild_index`
//! 与 `maintenance::{diagnose_library, repair_library}`；消费方：`ui/maintenance-dialogs.slint`。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::delete::*;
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
use crate::library::maintenance_view as view;
use comic_library_core::{BackupKind, maintenance};

impl App {
    /// 打开维护对话框并列出备份历史。
    pub(super) fn open_maintenance_dialog(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_maintenance_status(SharedString::default());
        ui.set_maintenance_confirm(SharedString::default());
        ui.set_show_maintenance(true);
        self.refresh_backups();
    }

    /// 备份历史（含「文件已丢失」状态）。
    pub(super) fn refresh_backups(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let entries = store.backups().unwrap_or_default();
        if let Some(ui) = self.ui.upgrade() {
            let rows: Vec<BackupRow> = entries.iter().map(view::backup_row).collect();
            ui.set_maintenance_backups(ModelRc::new(VecModel::from(rows)));
            ui.set_maintenance_backups_text(SharedString::from(view::backups_summary(&entries)));
        }
    }

    /// 立即备份（手动类型，超出手动保留份数会自动清理最旧的）。
    pub(super) fn backup_now(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        match store.backup_now(BackupKind::Manual, util::now_unix()) {
            Ok(entry) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_maintenance_status(SharedString::from(view::backup_done(&entry)));
                }
                self.refresh_backups();
            }
            Err(error) => self.set_maintenance_status(crate::tr!("备份失败：{}", error)),
        }
    }

    /// 删除一份备份（历史记录 + 文件）。
    pub(super) fn delete_backup(self: &Rc<Self>, backup_id: i64) {
        let Some(store) = self.inner.store() else {
            return;
        };
        match store.delete_backup(backup_id) {
            Ok(()) => {
                self.set_maintenance_status(crate::tr!("已删除这份备份").to_string());
                self.refresh_backups();
            }
            Err(error) => self.set_maintenance_status(crate::tr!("删除备份失败：{}", error)),
        }
    }

    /// 「恢复」按钮：先给确认文案（恢复会覆盖当前库，恢复前的库会另存到 recovery/）。
    pub(super) fn request_restore_backup(self: &Rc<Self>, backup_id: i64) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_maintenance_confirm(SharedString::from(crate::tr!(
                "恢复会用这份备份覆盖当前库（恢复前会先把当前库另存到 recovery/）。继续？"
            )));
            ui.set_maintenance_confirm_action(1);
            ui.set_maintenance_confirm_id(backup_id as i32);
        }
    }

    /// 「重建索引」按钮：先确认（会清空 comic/folder 后按磁盘重扫，再回放用户状态）。
    pub(super) fn request_rebuild(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_maintenance_confirm(SharedString::from(crate::tr!(
                "重建索引会按磁盘重新扫描，并把进度/评分/标签/阅读列表回放到新索引上。继续？"
            )));
            ui.set_maintenance_confirm_action(2);
            ui.set_maintenance_confirm_id(-1);
        }
    }

    /// 确认执行（恢复 / 重建）。
    pub(super) fn confirm_maintenance(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let action = ui.get_maintenance_confirm_action();
        let backup_id = ui.get_maintenance_confirm_id() as i64;
        ui.set_maintenance_confirm(SharedString::default());
        ui.set_maintenance_confirm_action(0);
        match action {
            1 => self.restore_backup(backup_id),
            2 => self.rebuild_index(),
            _ => {}
        }
    }

    /// 取消确认。
    pub(super) fn cancel_maintenance(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_maintenance_confirm(SharedString::default());
            ui.set_maintenance_confirm_action(0);
            ui.set_maintenance_confirm_id(-1);
        }
    }

    fn restore_backup(self: &Rc<Self>, backup_id: i64) {
        let Some(store) = self.inner.store() else {
            return;
        };
        self.set_maintenance_status(crate::tr!("正在恢复…").to_string());
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store
                .restore_backup(backup_id, util::now_unix())
                .map(|outcome| view::restore_done(&outcome))
                .map_err(|error| crate::tr!("恢复失败：{}", error));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                ui.set_maintenance_status(SharedString::from(match outcome {
                    Ok(text) => text,
                    Err(text) => text,
                }));
                refresh_all_async(Arc::clone(&inner), weak.clone());
                refresh_backups_of(&inner, &weak);
            });
        });
    }

    fn rebuild_index(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        self.set_maintenance_status(crate::tr!("正在重建索引（大库可能要一会儿）…").to_string());
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store
                .rebuild_index(util::now_unix())
                .map(|report| view::rebuild_report(&report))
                .map_err(|error| crate::tr!("重建失败：{}", error));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                ui.set_maintenance_status(SharedString::from(match outcome {
                    Ok(text) => text,
                    Err(text) => text,
                }));
                refresh_all_async(Arc::clone(&inner), weak.clone());
                refresh_backups_of(&inner, &weak);
            });
        });
    }

    /// 快速 / 深度检查 + 轻微修复（当前库）。
    pub(super) fn repair_current(self: &Rc<Self>, deep: bool) {
        let Some(store) = self.inner.store() else {
            return;
        };
        self.set_maintenance_status(if deep {
            crate::tr!("正在做深度检查…").to_string()
        } else {
            crate::tr!("正在检查…").to_string()
        });
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let text = match store.repair(deep, util::now_unix()) {
                Ok(report) => view::repair_report(&report),
                Err(error) => crate::tr!("检查失败：{}", error),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_maintenance_status(SharedString::from(text));
                }
            });
        });
    }

    /// 体检当前库（直接读磁盘，不依赖已打开的连接）。
    pub(super) fn diagnose_current(self: &Rc<Self>) {
        let Some(root) = self
            .inner
            .library
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|info| info.root_path.clone()))
        else {
            return;
        };
        self.set_maintenance_status(crate::tr!("正在体检…").to_string());
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let path = PathBuf::from(&root);
            let text = match maintenance::diagnose_library(&path) {
                Ok(diagnosis) => view::diagnosis_report(&root, &diagnosis),
                Err(error) => crate::tr!("体检失败：{}", error),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_maintenance_status(SharedString::from(text));
                }
            });
        });
    }

    /// 体检任意库目录（「库受损」时也能用）。
    pub(super) fn diagnose_path(self: &Rc<Self>) {
        let dialog = rfd::FileDialog::new().set_title(crate::tr!("选择要体检的库目录"));
        let Some(dir) = dialog.pick_folder() else {
            return;
        };
        let path = dir.to_string_lossy().to_string();
        self.set_maintenance_status(crate::tr!("正在体检…").to_string());
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let text = match maintenance::diagnose_library(&dir) {
                Ok(diagnosis) => view::diagnosis_report(&path, &diagnosis),
                Err(error) => crate::tr!("体检失败：{}", error),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_maintenance_status(SharedString::from(text));
                }
            });
        });
    }

    /// 对任意库目录做轻微修复（「修复库目录…」入口，LIB-30）。
    pub(super) fn repair_path(self: &Rc<Self>) {
        let dialog = rfd::FileDialog::new().set_title(crate::tr!("选择要修复的库目录"));
        let Some(dir) = dialog.pick_folder() else {
            return;
        };
        self.set_maintenance_status(crate::tr!("正在修复…").to_string());
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let text = match maintenance::repair_library(&dir, false, util::now_unix()) {
                Ok(report) => view::repair_report(&report),
                Err(error) => crate::tr!("修复失败：{}", error),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_maintenance_status(SharedString::from(text));
                }
            });
        });
    }

    fn set_maintenance_status(self: &Rc<Self>, text: String) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_maintenance_status(SharedString::from(text));
        }
    }
}

/// 后台线程里刷新备份列表（恢复 / 重建完成后调用）。
pub(super) fn refresh_backups_of(inner: &Arc<Inner>, weak: &slint::Weak<AppWindow>) {
    let Some(store) = inner.store() else {
        return;
    };
    let entries = store.backups().unwrap_or_default();
    let rows: Vec<BackupRow> = entries.iter().map(view::backup_row).collect();
    let summary = view::backups_summary(&entries);
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_maintenance_backups(ModelRc::new(VecModel::from(rows)));
            ui.set_maintenance_backups_text(SharedString::from(summary));
        }
    });
}

/// 维护对话框的 Slint 回调接线（由 `App::wire` 调用）。
pub(super) fn wire_maintenance(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_open_maintenance(move || this.open_maintenance_dialog());

    let this = Rc::clone(app);
    ui.on_backup_now(move || this.backup_now());

    let this = Rc::clone(app);
    ui.on_delete_backup(move |backup_id| this.delete_backup(backup_id as i64));

    let this = Rc::clone(app);
    ui.on_request_restore_backup(move |backup_id| this.request_restore_backup(backup_id as i64));

    let this = Rc::clone(app);
    ui.on_request_rebuild(move || this.request_rebuild());

    let this = Rc::clone(app);
    ui.on_confirm_maintenance(move || this.confirm_maintenance());

    let this = Rc::clone(app);
    ui.on_cancel_maintenance(move || this.cancel_maintenance());

    let this = Rc::clone(app);
    ui.on_repair_current(move |deep| this.repair_current(deep));

    let this = Rc::clone(app);
    ui.on_diagnose_current(move || this.diagnose_current());

    let this = Rc::clone(app);
    ui.on_diagnose_path(move || this.diagnose_path());

    let this = Rc::clone(app);
    ui.on_repair_path(move || this.repair_path());

    let this = Rc::clone(app);
    ui.on_close_maintenance(move || {
        if let Some(ui) = this.ui.upgrade() {
            ui.set_show_maintenance(false);
        }
    });
}
