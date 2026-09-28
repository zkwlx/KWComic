//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：查询视图（搜索 / 排序 / 侧栏选择 / 列数）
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
use super::*;

impl App {
    pub(super) fn search_changed(self: &Rc<Self>, text: String) {
        if let Ok(mut query) = self.inner.query.lock() {
            query.keyword = text.clone();
        }
        let generation = self.inner.search_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            // 输入防抖：220ms 内又敲了键就放弃这次
            if !text.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(220));
                if inner.search_generation.load(Ordering::SeqCst) != generation {
                    return;
                }
            }
            refresh_rows_async(inner, weak);
        });
    }

    pub(super) fn sort_changed(self: &Rc<Self>, index: i32) {
        let key = SORT_KEYS
            .get(index.max(0) as usize)
            .copied()
            .unwrap_or(SortKey::FileName);
        if let Ok(mut query) = self.inner.query.lock() {
            query.sort = key;
        }
        // 按库记忆（LIB-11；键与 Tauri 版一致）
        if let Some(store) = self.inner.store()
            && let Err(error) = store.set_setting("sortKey", preference::sort_key_name(key))
        {
            tracing::warn!(%error, "排序偏好写入失败");
        }
        refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
    }

    pub(super) fn select_item(self: &Rc<Self>, key: String) {
        let folders = self
            .inner
            .folders
            .lock()
            .map(|folders| folders.clone())
            .unwrap_or_default();
        let labels = self
            .inner
            .labels
            .lock()
            .map(|labels| labels.clone())
            .unwrap_or_default();
        let lists = self
            .inner
            .lists
            .lock()
            .map(|lists| lists.clone())
            .unwrap_or_default();
        {
            let Ok(mut query) = self.inner.query.lock() else {
                return;
            };
            // 每次切换都先清掉范围，再按 key 设置
            query.label_id = None;
            query.list_id = None;
            query.favorites_only = false;
            let mut title = "全部漫画".to_string();
            match key.as_str() {
                "view:all" => {
                    query.filter = LibraryFilter::All;
                    query.folder_id = None;
                }
                "view:favorites" => {
                    query.filter = LibraryFilter::All;
                    query.favorites_only = true;
                    query.folder_id = None;
                }
                "view:unread" => {
                    query.filter = LibraryFilter::Unread;
                    query.folder_id = None;
                    title = "未读".to_string();
                }
                "view:in-progress" => {
                    query.filter = LibraryFilter::InProgress;
                    query.folder_id = None;
                    title = "在读".to_string();
                }
                "view:highly-rated" => {
                    query.filter = LibraryFilter::HighlyRated;
                    query.folder_id = None;
                    title = "高评分".to_string();
                }
                "view:recent" => {
                    query.filter = LibraryFilter::Recent;
                    query.folder_id = None;
                    title = "最近添加".to_string();
                }
                "folder:all" => {
                    query.filter = LibraryFilter::All;
                    query.folder_id = None;
                }
                other => {
                    if let Some(id) = other.strip_prefix("folder:").and_then(|id| id.parse().ok()) {
                        query.filter = LibraryFilter::All;
                        query.folder_id = Some(id);
                        title = folders
                            .iter()
                            .find(|folder| folder.id == id)
                            .map(|folder| folder.name.clone())
                            .unwrap_or_else(|| "目录".to_string());
                    } else if let Some(id) =
                        other.strip_prefix("list:").and_then(|id| id.parse().ok())
                    {
                        query.filter = LibraryFilter::All;
                        query.folder_id = None;
                        query.list_id = Some(id);
                        title = lists
                            .iter()
                            .find(|list| list.id == id)
                            .map(|list| list.name.clone())
                            .unwrap_or_else(|| "阅读列表".to_string());
                    } else if let Some(id) =
                        other.strip_prefix("label:").and_then(|id| id.parse().ok())
                    {
                        query.filter = LibraryFilter::All;
                        query.folder_id = None;
                        query.label_id = Some(id);
                        title = labels
                            .iter()
                            .find(|label| label.id == id)
                            .map(|label| label.name.clone())
                            .unwrap_or_else(|| "标签".to_string());
                    }
                }
            }
            query.view_key = key;
            query.view_title = title.clone();
            if let Some(ui) = self.ui.upgrade() {
                ui.set_view_title(SharedString::from(title));
            }
        }
        if let Some(ui) = self.ui.upgrade() {
            push_sidebar(&ui, &self.inner);
        }
        refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
    }

    pub(super) fn layout_changed(self: &Rc<Self>, width: f32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let sidebar = if ui.get_show_sidebar() {
            SIDEBAR_WIDTH
        } else {
            0.0
        };
        let inspector = if ui.get_show_inspector() {
            INSPECTOR_WIDTH
        } else {
            0.0
        };
        // 减去 14px：ListViews 的垂直滚动条会占掉一部分视口宽度，
        // 不预留的话行宽会超出视口 → 出现横向滚动、首列被推偏。
        let content = (width - sidebar - inspector - 14.0).max(420.0);
        let gap = 14.0f32;
        let padding = 32.0f32;
        let columns = (((content - padding + gap) / (150.0 + gap)).floor() as i32).clamp(3, 10);
        let card_width =
            ((content - padding - gap * (columns - 1) as f32) / columns as f32).max(120.0);
        ui.set_columns(columns);
        ui.set_card_width(card_width);
        rebuild_rows(&ui);
    }
}
