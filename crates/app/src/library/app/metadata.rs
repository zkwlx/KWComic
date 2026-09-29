//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：元数据编辑器（打开 / 保存 / 写回 / 清空 / 导出）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::lifecycle::*;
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
    /// 打开元数据编辑器（LIB-20）：后台读详情 → UI 线程填表单并记录基准（乐观锁）。
    pub(super) fn open_metadata_editor(self: &Rc<Self>, comic_id: i64) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_meta_editor(true);
            ui.set_meta_busy(true);
            ui.set_meta_error(SharedString::default());
            ui.set_meta_confirm_delete(false);
            ui.set_meta_info(SharedString::from(crate::tr!("正在读取元数据…")));
        }
        std::thread::spawn(move || {
            let detail = store.metadata_detail(comic_id);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_meta_busy(false);
                match detail {
                    Ok(detail) => {
                        let info = format!(
                            "{}；保存只写改动过的字段{}",
                            if detail.edited {
                                "已手工编辑过"
                            } else {
                                "未手工编辑过"
                            },
                            detail
                                .last_time_metadata_set
                                .map(|stamp| format!("（上次保存 unix={stamp}）"))
                                .unwrap_or_default(),
                        );
                        ui.set_meta_form(form_from_detail(&detail));
                        ui.set_meta_info(SharedString::from(info));
                        if let Ok(mut slot) = inner.meta_base.lock() {
                            *slot = Some((comic_id, detail));
                        }
                    }
                    Err(error) => {
                        ui.set_meta_error(SharedString::from(crate::tr!(
                            "读取元数据失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 保存元数据；`writeback = true` 时顺手写回文件（模式取设置 `metadataWritebackMode`）。
    pub(super) fn save_metadata(self: &Rc<Self>, writeback: bool) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let base = self
            .inner
            .meta_base
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        let Some((comic_id, detail)) = base else {
            ui.set_meta_error(SharedString::from(crate::tr!("编辑器基准丢失，请重新打开")));
            return;
        };
        let batch_ids = self
            .inner
            .meta_batch
            .lock()
            .map(|ids| ids.clone())
            .unwrap_or_default();
        // 批量模式：基准是「空详情」——只有填进表单的字段才算修改，其它保持原样
        let empty_base = MetadataDetail::default();
        let form_base = if batch_ids.is_empty() {
            &detail
        } else {
            &empty_base
        };
        let patch = match patch_from_form(&ui.get_meta_form(), form_base) {
            Ok(patch) => patch,
            Err(error) => {
                ui.set_meta_error(SharedString::from(error));
                return;
            }
        };
        if patch.is_empty() {
            ui.set_meta_error(SharedString::from(crate::tr!("没有修改任何字段")));
            return;
        }
        let Some(store) = self.inner.store() else {
            return;
        };
        let mode_key = self
            .settings
            .borrow()
            .value()
            .metadata_writeback_mode
            .clone();
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        ui.set_meta_busy(true);
        ui.set_meta_error(SharedString::default());
        std::thread::spawn(move || {
            let now = util::now_unix();
            let updated = if batch_ids.is_empty() {
                store
                    .update_metadata(comic_id, &patch, detail.last_time_metadata_set, now)
                    .map(|()| 1u32)
            } else {
                store.update_metadata_batch(&batch_ids, &patch, now)
            };
            let mut needs_full_refresh = false;
            let message = if let Err(error) = &updated {
                Err(crate::tr!("保存失败：{}", error))
            } else if writeback {
                match WritebackMode::from_key(&mode_key) {
                    Err(error) => Err(crate::tr!("元数据已保存，但写回模式无效：{}", error)),
                    Ok(mode) => {
                        let targets: Vec<i64> = if batch_ids.is_empty() {
                            vec![comic_id]
                        } else {
                            batch_ids.clone()
                        };
                        let mut written = 0usize;
                        let mut failed = 0usize;
                        for id in targets {
                            match store.writeback_metadata(id, mode, now) {
                                Ok(outcome) => {
                                    needs_full_refresh |=
                                        outcome.hash_changed || outcome.merged_into.is_some();
                                    if outcome.target.is_some() {
                                        written += 1;
                                    }
                                }
                                Err(_) => failed += 1,
                            }
                        }
                        if failed > 0 {
                            Err(crate::tr!(
                                "元数据已保存；写回成功 {} 个、失败 {} 个",
                                written,
                                failed,
                            ))
                        } else if written == 0 {
                            Ok(crate::tr!("已保存（当前写回模式为 skip，未改文件）").to_string())
                        } else {
                            Ok(crate::tr!("已保存并写回 {} 个 ComicInfo.xml", written))
                        }
                    }
                }
            } else {
                match updated {
                    Ok(1) if batch_ids.is_empty() => Ok(crate::tr!("元数据已保存").to_string()),
                    Ok(count) => Ok(crate::tr!("已批量更新 {} 部", count)),
                    Err(_) => Err(crate::tr!("保存失败").to_string()),
                }
            };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_meta_busy(false);
                match message {
                    Ok(message) => {
                        ui.set_toast_text(SharedString::from(message));
                        ui.set_meta_info(SharedString::from(crate::tr!("已保存")));
                    }
                    Err(error) => ui.set_meta_error(SharedString::from(error)),
                }
                if needs_full_refresh {
                    refresh_all_async(Arc::clone(&inner), weak.clone());
                } else {
                    refresh_rows_async(Arc::clone(&inner), weak.clone());
                }
                refresh_detail_async(Arc::clone(&inner), weak.clone(), comic_id);
            });
        });
    }

    /// 清空元数据（LIB-18 语义：进度/评分/标签/封面都保留）。
    pub(super) fn delete_metadata(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some((comic_id, _)) = self
            .inner
            .meta_base
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
        else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_meta_busy(true);
            ui.set_meta_confirm_delete(false);
        }
        std::thread::spawn(move || {
            let result = store.delete_metadata(comic_id);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_meta_busy(false);
                match result {
                    Ok(()) => {
                        ui.set_toast_text(SharedString::from(crate::tr!(
                            "元数据已清空（进度/评分/标签保留）"
                        )));
                        ui.set_meta_error(SharedString::default());
                    }
                    Err(error) => {
                        ui.set_meta_error(SharedString::from(crate::tr!("清空失败：{}", error)));
                    }
                }
                refresh_rows_async(Arc::clone(&inner), weak.clone());
                refresh_detail_async(Arc::clone(&inner), weak.clone(), comic_id);
            });
        });
    }

    pub(super) fn close_metadata_editor(self: &Rc<Self>) {
        if let Ok(mut slot) = self.inner.meta_batch.lock() {
            slot.clear();
        }
        if let Ok(mut slot) = self.inner.meta_base.lock() {
            *slot = None;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_meta_editor(false);
            ui.set_meta_confirm_delete(false);
            ui.set_meta_error(SharedString::default());
        }
    }

    /// 导出当前漫画的 ComicInfo.xml 到选定目录（LIB-21 的手动入口，不改原文件）。
    pub(super) fn export_metadata(self: &Rc<Self>) {
        let Some((comic_id, _)) = self
            .inner
            .meta_base
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
        else {
            return;
        };
        let Some(store) = self.inner.store() else {
            return;
        };
        let dialog = rfd::FileDialog::new().set_title(crate::tr!("导出 ComicInfo.xml 到目录"));
        let Some(dir) = dialog.pick_folder() else {
            return;
        };
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let message = match store.export_metadata_dir(&[comic_id], &dir) {
                Ok(count) => crate::tr!("已导出 {} 个 ComicInfo.xml 到 {}", dir.display(), count),
                Err(error) => crate::tr!("导出失败：{}", error),
            };
            tracing::info!("{message}");
            set_toast(&weak, message);
        });
    }
}
