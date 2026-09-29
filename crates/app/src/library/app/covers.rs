//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：封面操作（封面页 / 自定义 / 重置 / 导出 / 缓存）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::lifecycle::*;
#[allow(unused_imports)]
use super::metadata::*;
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
            let result = store.set_cover_page(comic_id, page);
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
            let result = store.reset_cover(comic_id);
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
}
