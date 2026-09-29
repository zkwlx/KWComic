//! 「按当前顺序分配期号」对话框（GAP-P1-3 / LIB-28）与「撤销上一次批量编号」。
//!
//! 数据来源：core 的 `assign_numbers_*`（预览冲突检测、整批事务应用、按批次撤销）。
//! 消费方：`ui/tidy-dialogs.slint` 的「按当前顺序分配期号」对话框。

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
use crate::library::numbers_view as view;

impl App {
    /// 打开「按当前顺序分配期号」：目标是当前选择（空选择则整个视图，按网格顺序）。
    pub(super) fn open_numbers_dialog(self: &Rc<Self>) {
        // 一定要按网格顺序（LIB-28「按当前顺序」）；选中集合是无序的 HashSet
        let mut targets = self.ids_in_view_order(&self.selected_ids());
        if targets.is_empty()
            && let Ok(results) = self.inner.results.lock()
        {
            targets = results.iter().map(|row| row.id).collect();
        }
        if targets.is_empty() {
            if let Some(ui) = self.ui.upgrade() {
                ui.set_toast_text(SharedString::from(crate::tr!("当前视图没有可编号的漫画")));
            }
            return;
        }
        if let Ok(mut slot) = self.inner.numbers_targets.lock() {
            *slot = targets;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_numbers_start(SharedString::from("1"));
        ui.set_numbers_step(SharedString::from("1"));
        ui.set_numbers_only_empty(true);
        ui.set_numbers_rows(ModelRc::default());
        ui.set_numbers_run_id(-1);
        ui.set_numbers_status(SharedString::from(crate::tr!(
            "先点「预览」确认要写入的期号。"
        )));
        self.refresh_numbers_last();
        ui.set_show_numbers(true);
        self.preview_numbers();
    }

    /// 底部「撤销上一次批量编号（N 部）」提示。
    pub(super) fn refresh_numbers_last(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let last = store.last_assign_numbers_run().unwrap_or(None);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_numbers_last_text(SharedString::from(view::last_run_text(last)));
        }
    }

    /// 参数解析：起始 / 步长都是整数（范围由 core 校验）；不合法就提示。
    fn numbers_options(ui: &AppWindow) -> Option<AssignNumbersOptions> {
        let start: i64 = ui.get_numbers_start().trim().parse().ok()?;
        let step: i64 = ui.get_numbers_step().trim().parse().ok()?;
        let options = AssignNumbersOptions {
            start,
            step,
            only_empty: ui.get_numbers_only_empty(),
        };
        if let Err(error) = options.validate() {
            ui.set_numbers_status(SharedString::from(crate::tr!("参数不合法：{}", error)));
            return None;
        }
        Some(options)
    }

    /// 预览：core 按传入顺序生成新期号并标冲突。
    pub(super) fn preview_numbers(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(options) = Self::numbers_options(&ui) else {
            return;
        };
        let targets = self
            .inner
            .numbers_targets
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        if targets.is_empty() {
            return;
        }
        ui.set_numbers_status(SharedString::from(crate::tr!("正在生成预览…")));
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let payload = match store.assign_numbers_preview(&targets, options) {
                Ok(preview) => Ok((
                    preview.rows.clone(),
                    view::preview_summary(&preview.rows, preview.conflicts.len()),
                )),
                Err(error) => Err(crate::tr!("预览失败：{}", error)),
            };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match payload {
                    Ok((rows, text)) => {
                        let model: Vec<NumberRow> = rows.iter().map(view::row_of).collect();
                        ui.set_numbers_rows(ModelRc::new(VecModel::from(model)));
                        ui.set_numbers_status(SharedString::from(text));
                    }
                    Err(message) => ui.set_numbers_status(SharedString::from(message)),
                }
            });
        });
    }

    /// 应用：重新算一遍预览（拿最新状态）后整批写入。
    pub(super) fn apply_numbers(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(options) = Self::numbers_options(&ui) else {
            return;
        };
        let targets = self
            .inner
            .numbers_targets
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default();
        if targets.is_empty() {
            return;
        }
        ui.set_numbers_status(SharedString::from(crate::tr!("正在写入…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store
                .assign_numbers_preview(&targets, options)
                .and_then(|preview| {
                    store.assign_numbers_apply(&preview.rows, options, util::now_unix())
                })
                .map(|summary| (summary.run_id, view::apply_summary(&summary)))
                .map_err(|error| error.to_string());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok((run_id, text)) => {
                        ui.set_numbers_run_id(run_id.unwrap_or(-1) as i32);
                        ui.set_numbers_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                        refresh_numbers_last_of(&inner, &weak);
                    }
                    Err(error) => {
                        ui.set_numbers_status(SharedString::from(crate::tr!(
                            "写入失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 撤销一次编号批次（「撤销本次」与「撤销上一次」共用入口）。
    pub(super) fn undo_numbers_run(self: &Rc<Self>, run_id: i64) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_numbers_status(SharedString::from(crate::tr!("正在撤销…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store
                .assign_numbers_undo(run_id, util::now_unix())
                .map(|summary| {
                    crate::tr!("已撤销 {} 部（失败 {}）", summary.restored, summary.failed,)
                })
                .map_err(|error| error.to_string());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok(text) => {
                        ui.set_numbers_run_id(-1);
                        ui.set_numbers_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                        refresh_numbers_last_of(&inner, &weak);
                    }
                    Err(error) => {
                        ui.set_numbers_status(SharedString::from(crate::tr!(
                            "撤销失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 阅读列表视图里把一部漫画前移 / 后移一位（LIB-16）。
    ///
    /// 旧版用拖拽排序；Slint 网格里没有拖拽，这里用卡片上的 ◀/▶ 做等价操作，
    /// 仍然写同一份 `comic_reading_list.ordering`。
    pub(super) fn move_in_list(self: &Rc<Self>, comic_id: i64, delta: i32) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let list_id = ui.get_current_list_id() as i64;
        let Some(list_id) = (list_id > 0).then_some(list_id) else {
            ui.set_toast_text(SharedString::from(crate::tr!(
                "只有阅读列表视图能调整列表顺序"
            )));
            return;
        };
        let mut ids: Vec<i64> = self
            .inner
            .results
            .lock()
            .map(|rows| rows.iter().map(|row| row.id).collect())
            .unwrap_or_default();
        let Some(index) = ids.iter().position(|id| *id == comic_id) else {
            return;
        };
        let target = index as i64 + delta as i64;
        if target < 0 || target >= ids.len() as i64 {
            return;
        }
        ids.swap(index, target as usize);
        match store.reorder_reading_list(list_id, &ids) {
            Ok(()) => {
                ui.set_toast_text(SharedString::from(crate::tr!("已调整列表顺序")));
                refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
            }
            Err(error) => ui.set_toast_text(SharedString::from(crate::tr!("调整失败：{}", error))),
        }
    }

    /// 「撤销上一次批量编号」：先查最近一个可撤销批次，再走同一撤销入口。
    pub(super) fn undo_last_numbers(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        match store.last_assign_numbers_run() {
            Ok(Some(run)) => self.undo_numbers_run(run.run_id),
            Ok(None) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_numbers_status(SharedString::from(crate::tr!("没有可撤销的编号批次")));
                }
            }
            Err(error) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_numbers_status(SharedString::from(crate::tr!(
                        "查询批次失败：{}",
                        error
                    )));
                }
            }
        }
    }
}

/// 后台线程里刷新「撤销上一次批量编号」文案（应用 / 撤销完成后调用）。
pub(super) fn refresh_numbers_last_of(inner: &Arc<Inner>, weak: &slint::Weak<AppWindow>) {
    let Some(store) = inner.store() else {
        return;
    };
    let text = view::last_run_text(store.last_assign_numbers_run().unwrap_or(None));
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_numbers_last_text(SharedString::from(text));
        }
    });
}
