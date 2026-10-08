//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：封面操作（封面页 / 自定义 / 重置 / 导出 / 缓存）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::status::*;
use super::*;

impl App {
    /// 网格卡片上的「◀ / ▶ 换封面」（LIB-07）：把封面页 ±1，越界时只提示、不写库。
    ///
    /// 性能：只在点击时对**单个** comic 生效——读一次 `cover_page`、后台重新提取一页封面并
    /// 更新这一行（不重跑查询、不重建整个网格模型，见 `refresh_after_cover_change`）。
    /// 读 `cover_page` 与写回都在后台线程（2026-10-02：此前读在 UI 回调里，虽只有一次索引
    /// 查询，但连点换封面时会反复占用 UI 线程）。
    pub(super) fn step_cover(self: &Rc<Self>, comic_id: i32, delta: i32) {
        if comic_id <= 0 || delta == 0 {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let Some(store) = inner.store() else {
                return;
            };
            let id = comic_id as i64;
            let Ok((_path, _hash, cover_page, _stamp)) = store.comic_cover_state(id) else {
                return;
            };
            // 总页数直接用网格当前结果里的值（卡片上显示的就是它）
            let page_count = inner
                .results
                .lock()
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row.id == id)
                        .map(|row| row.page_count)
                })
                .unwrap_or(0);
            let Some(page) = cover_step_target(cover_page, page_count, delta) else {
                let message = if delta < 0 {
                    crate::tr!("已经是第一页，没有上一张封面")
                } else {
                    crate::tr!("已经是最后一页，没有下一张封面")
                };
                toast_async(&weak, message.to_string());
                return;
            };
            let result =
                store.set_cover_page(id, page, crate::common::pdfium::locate_library().as_deref());
            let ok = result.is_ok();
            let message = match &result {
                Ok(()) => crate::tr!("已把第 {} 页设为封面", page),
                Err(error) => crate::tr!("设置封面失败：{}", error),
            };
            let inner_ui = Arc::clone(&inner);
            let weak_ui = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak_ui.upgrade() else { return };
                ui.set_toast_text(SharedString::from(message));
                if ok {
                    refresh_after_cover_change(Arc::clone(&inner_ui), weak_ui.clone(), id);
                }
            });
        });
    }

    /// 把第 N 页设为封面（LIB-07）：core `set_cover_page` → 失效缓存 → 卡片/信息面板重取。
    pub(super) fn confirm_cover_page(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let comic_id = ui.get_cover_target_id() as i64;
        let Ok(page) = ui.get_cover_page_text().trim().parse::<u32>() else {
            set_toast(&self.ui, crate::tr!("页码必须是整数").to_string());
            return;
        };
        if page == 0 {
            set_toast(&self.ui, crate::tr!("页码从 1 开始").to_string());
            return;
        }
        let Some(store) = self.inner.store() else {
            return;
        };
        ui.set_show_cover_dialog(false);
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let result = store.set_cover_page(
                comic_id,
                page,
                crate::common::pdfium::locate_library().as_deref(),
            );
            let ok = result.is_ok();
            let message = match &result {
                Ok(()) => crate::tr!("已把第 {} 页设为封面", page),
                Err(error) => crate::tr!("设置封面失败：{}", error),
            };
            let inner_ui = Arc::clone(&inner);
            let weak_ui = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak_ui.upgrade() else { return };
                ui.set_toast_text(SharedString::from(message));
                if ok {
                    refresh_after_cover_change(Arc::clone(&inner_ui), weak_ui.clone(), comic_id);
                }
            });
        });
    }

    /// 选一张本地图片当自定义封面（LIB-07：写入缓存并标记 custom）。
    pub(super) fn pick_custom_cover(self: &Rc<Self>, comic_id: i64) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let dialog = rfd::FileDialog::new()
            .set_title(crate::tr!("选择封面图片"))
            .add_filter(
                crate::tr!("图片"),
                &["jpg", "jpeg", "png", "webp", "bmp", "gif"],
            );
        let Some(path) = dialog.pick_file() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let result = std::fs::read(&path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    store
                        .set_custom_cover(comic_id, &bytes)
                        .map_err(|error| error.to_string())
                });
            let message = match &result {
                Ok(()) => crate::tr!("已设置自定义封面").to_string(),
                Err(error) => crate::tr!("设置自定义封面失败：{}", error),
            };
            let ok = result.is_ok();
            let inner_ui = Arc::clone(&inner);
            let weak_ui = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak_ui.upgrade() else { return };
                ui.set_toast_text(SharedString::from(message));
                if ok {
                    refresh_after_cover_change(Arc::clone(&inner_ui), weak_ui.clone(), comic_id);
                }
            });
        });
    }

    /// 重置为按 `cover_page` 生成的默认封面。
    pub(super) fn reset_cover(self: &Rc<Self>, comic_id: i64) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let result =
                store.reset_cover(comic_id, crate::common::pdfium::locate_library().as_deref());
            let message = match &result {
                Ok(()) => crate::tr!("已重置封面").to_string(),
                Err(error) => crate::tr!("重置封面失败：{}", error),
            };
            let ok = result.is_ok();
            let inner_ui = Arc::clone(&inner);
            let weak_ui = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak_ui.upgrade() else { return };
                ui.set_toast_text(SharedString::from(message));
                if ok {
                    refresh_after_cover_change(Arc::clone(&inner_ui), weak_ui.clone(), comic_id);
                }
            });
        });
    }

    /// 导出封面（LIB-23）：多选时导出整个选中集合，否则只导出当前这部。
    pub(super) fn export_covers(self: &Rc<Self>, comic_id: i64) {
        let mut ids = self.selected_ids();
        if ids.is_empty() || !ids.contains(&comic_id) {
            ids = vec![comic_id];
        }
        let Some(store) = self.inner.store() else {
            return;
        };
        let dialog = rfd::FileDialog::new().set_title(crate::tr!("导出封面到目录"));
        let Some(dir) = dialog.pick_folder() else {
            return;
        };
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let message = match store.export_covers(&ids, &dir, CoverExportFormat::Jpeg, Some(2000))
            {
                Ok(summary) => crate::tr!(
                    "已导出 {} 张封面到 {}（跳过 {}）",
                    summary.written,
                    summary.dir.display(),
                    summary.skipped,
                ),
                Err(error) => crate::tr!("导出封面失败：{}", error),
            };
            tracing::info!("{message}");
            set_toast(&weak, message);
        });
    }

    /// 清空封面缓存（LIB-22）：删掉缩略图并清空 `cover_file`，下次扫描重建。
    pub(super) fn clear_cover_cache(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let message = match store.clear_cover_cache() {
                Ok(removed) => crate::tr!("已清理 {} 个封面缓存文件", removed),
                Err(error) => crate::tr!("清理封面缓存失败：{}", error),
            };
            let weak_ui = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak_ui.upgrade() else { return };
                COVER_CACHE.with(|cache| cache.borrow_mut().clear());
                ui.set_toast_text(SharedString::from(message));
                refresh_rows_async(Arc::clone(&inner), weak_ui.clone());
                refresh_cover_cache_text(Arc::clone(&inner), weak_ui.clone());
            });
        });
    }

    /// 封面背景层开关（LIB-37）：写设置；打开时立刻给当前选中项取一张背景图，
    /// 关闭时清空两层（`docs/05` LIB-37 的 300ms 交叉淡入由 Slint 侧动画完成）。
    pub(super) fn set_background_from_cover(self: &Rc<Self>, enabled: bool) {
        if let Err(error) = self.settings.borrow_mut().set(
            SettingKey::LibraryBackgroundFromCover,
            SettingValue::Flag(enabled),
        ) {
            toast_async(&self.ui, crate::tr!("保存设置失败：{}", error));
            return;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_background_from_cover(enabled);
        if enabled {
            request_background_cover_for_selection(&ui, &self.inner);
        } else {
            clear_background_layer(&ui);
        }
    }

    /// 背景不透明度（0.05–0.8）：写设置 + 立刻改 UI（不重取图）。
    pub(super) fn set_background_opacity(self: &Rc<Self>, value: f32) {
        let value = value.clamp(0.05, 0.8);
        if let Err(error) = self.settings.borrow_mut().set(
            SettingKey::LibraryBackgroundOpacity,
            SettingValue::Number(f64::from(value)),
        ) {
            toast_async(&self.ui, crate::tr!("保存设置失败：{}", error));
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_background_opacity(value);
        }
    }

    /// 背景模糊（0–40）：写设置后按新档重取背景图（交付分辨率随档位变化）。
    pub(super) fn set_background_blur(self: &Rc<Self>, value: f32) {
        let value = value.clamp(0.0, 40.0);
        if let Err(error) = self.settings.borrow_mut().set(
            SettingKey::LibraryBackgroundBlur,
            SettingValue::Number(f64::from(value)),
        ) {
            toast_async(&self.ui, crate::tr!("保存设置失败：{}", error));
            return;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_background_blur(value);
        request_background_cover_for_selection(&ui, &self.inner);
    }
}

/// 网格「上一张 / 下一张封面」的目标页；越界返回 `None`（调用方只提示、不写库）。
///
/// `page_count == 0` 表示页数未知（异常数据）：只挡住 < 1，上界交给 `set_cover_page` 自己钳制。
fn cover_step_target(cover_page: u32, page_count: u32, delta: i32) -> Option<u32> {
    let next = i64::from(cover_page) + i64::from(delta);
    if next < 1 {
        return None;
    }
    if page_count > 0 && next > i64::from(page_count) {
        return None;
    }
    Some(next as u32)
}

#[cfg(test)]
mod cover_step_tests {
    use super::cover_step_target;

    #[test]
    fn steps_within_page_range() {
        assert_eq!(cover_step_target(1, 5, 1), Some(2));
        assert_eq!(cover_step_target(3, 5, -1), Some(2));
        assert_eq!(cover_step_target(5, 5, -1), Some(4));
    }

    #[test]
    fn rejects_out_of_range_steps() {
        assert_eq!(cover_step_target(1, 5, -1), None, "第一页没有上一张");
        assert_eq!(cover_step_target(5, 5, 1), None, "最后一页没有下一张");
        assert_eq!(cover_step_target(1, 1, 1), None, "单页漫画两边都没有");
    }

    #[test]
    fn unknown_page_count_only_blocks_before_first_page() {
        assert_eq!(cover_step_target(1, 0, 1), Some(2));
        assert_eq!(cover_step_target(1, 0, -1), None);
    }
}
