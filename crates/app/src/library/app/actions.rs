//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：单条漫画操作（收藏 / 评分 / 已读 / 打开 / 访达）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::covers::*;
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
    pub(super) fn select_comic(self: &Rc<Self>, comic_id: i32) {
        if comic_id <= 0 {
            return;
        }
        self.inner.selected.store(comic_id as i64, Ordering::SeqCst);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_selected_id(comic_id);
        }
        self.request_cover(comic_id);
        refresh_detail_async(Arc::clone(&self.inner), self.ui.clone(), comic_id as i64);
    }

    pub(super) fn request_cover(self: &Rc<Self>, comic_id: i32) {
        if comic_id <= 0 {
            return;
        }
        let id = comic_id as i64;
        let Some(key) = cover_key(&self.inner, id) else {
            return;
        };
        if COVER_CACHE.with(|cache| cache.borrow().get(&key).is_some()) {
            return;
        }
        {
            let Ok(mut pending) = self.inner.pending_covers.lock() else {
                return;
            };
            if !pending.insert(key.clone()) {
                return;
            }
        }
        match self.inner.store() {
            Some(store) => self.inner.covers.request(store, key),
            None => {
                if let Ok(mut pending) = self.inner.pending_covers.lock() {
                    pending.remove(&key);
                }
            }
        }
    }

    pub(super) fn toggle_favorite(self: &Rc<Self>, comic_id: i32) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let Some(store) = inner.store() else { return };
            let current = inner
                .results
                .lock()
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row.id == comic_id as i64)
                        .map(|row| row.favorite)
                })
                .unwrap_or(false);
            if let Err(error) = store.set_comic_favorite(comic_id as i64, !current) {
                toast_async(&weak, crate::tr!("收藏操作失败：{}", error));
                return;
            }
            after_action(inner, weak, comic_id);
        });
    }

    pub(super) fn set_rating(self: &Rc<Self>, comic_id: i32, rating: f32) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let Some(store) = inner.store() else { return };
            // 点同一颗星 = 取消评分（与旧版行为一致）
            let current = inner
                .results
                .lock()
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row.id == comic_id as i64)
                        .map(|row| row.rating as f32)
                })
                .unwrap_or(0.0);
            let next = if (current - rating).abs() < 0.01 {
                0.0
            } else {
                rating
            };
            if let Err(error) = store.set_rating(comic_id as i64, f64::from(next)) {
                toast_async(&weak, crate::tr!("评分失败：{}", error));
                return;
            }
            after_action(inner, weak, comic_id);
        });
    }

    pub(super) fn toggle_read(self: &Rc<Self>, comic_id: i32) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let Some(store) = inner.store() else { return };
            let current = inner
                .results
                .lock()
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row.id == comic_id as i64)
                        .map(|row| row.read)
                })
                .unwrap_or(false);
            if let Err(error) = store.set_read(comic_id as i64, !current) {
                toast_async(&weak, crate::tr!("标记失败：{}", error));
                return;
            }
            after_action(inner, weak, comic_id);
        });
    }

    pub(super) fn open_comic(self: &Rc<Self>, comic_id: i32) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Ok(path) = store.comic_absolute_path(comic_id as i64) else {
            return;
        };
        let weak = self.ui.clone();
        let data_root = self.inner.data_root.clone();
        std::thread::spawn(move || match util::open_in_reader(&data_root, &path) {
            Ok(notice) => {
                set_status(&weak, crate::tr!("已用阅读器打开：{}", path.display()));
                // 书库与阅读器版本不一致（或对端没回报版本）：状态条之外再给一条轻提示
                if let Some(notice) = notice {
                    toast_async(&weak, notice);
                }
            }
            Err(error) => {
                util::reveal_in_finder(&path);
                toast_async(&weak, crate::tr!("{}；已在访达中显示该文件", error));
            }
        });
    }

    pub(super) fn reveal_comic(self: &Rc<Self>, comic_id: i32) {
        let Some(store) = self.inner.store() else {
            return;
        };
        if let Ok(path) = store.comic_absolute_path(comic_id as i64) {
            util::reveal_in_finder(&path);
        }
    }

    /// 用第三方阅读器打开（LIB-34）：模板来自设置，占位符在 core 里替换成参数数组。
    pub(super) fn open_third_party(self: &Rc<Self>, comic_id: i32) {
        let template = self
            .settings
            .borrow()
            .value()
            .third_party_reader_command
            .clone();
        if template.trim().is_empty() {
            set_toast(&self.ui, crate::tr!("还没有配置第三方阅读器命令"));
            return;
        }
        let Some(store) = self.inner.store() else {
            return;
        };
        let path = match store.comic_absolute_path(comic_id as i64) {
            Ok(path) => path,
            Err(error) => {
                set_toast(&self.ui, crate::tr!("取漫画路径失败：{}", error));
                return;
            }
        };
        // 当前页：阅读状态里有进度就用它，否则按第 1 页
        let page = self
            .inner
            .store()
            .and_then(|store| store.reading_state(comic_id as i64).ok())
            .map(|state| state.current_page.max(1))
            .unwrap_or(1);
        let values = comic_library_core::ThirdPartyValues {
            comic_file_path: path.to_string_lossy().to_string(),
            page: Some(page),
            library_root: store.root().to_string_lossy().to_string(),
        };
        match comic_library_core::spawn_third_party(&template, &values) {
            Ok(()) => {
                tracing::info!(path = %path.display(), "已用第三方阅读器打开");
                set_status(
                    &self.ui,
                    crate::tr!("已用第三方阅读器打开：{}", path.display()),
                );
            }
            Err(error) => set_toast(&self.ui, crate::tr!("第三方阅读器启动失败：{}", error)),
        }
    }
}
