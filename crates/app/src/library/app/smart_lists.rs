//! 智能列表 / 保存的搜索（`docs/17` 第一梯队 #4；对标 Calibre 虚拟库、ComicRack Smart Lists）。
//!
//! 数据来源 / 唯一写入方：core 的 `smart_list` 模块（库内设置 `smartLists`）。
//! 消费方：侧栏「智能列表」分区（点击 = 把查询填进搜索框）与本对话框（保存 / 删除）。

use comic_library_core::SmartList;

use super::sidebar::push_sidebar;
use super::*;
use crate::library::smart_lists_view as view;

impl App {
    /// 打开「智能列表」对话框：列出已保存的查询 + 用当前搜索保存一条新的。
    pub(super) fn open_smart_lists(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_smart_list_name(SharedString::default());
        ui.set_smart_list_status(SharedString::default());
        ui.set_smart_list_query(ui.get_search_text());
        ui.set_show_smart_lists(true);
        self.refresh_smart_lists();
    }

    pub(super) fn close_smart_lists(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_smart_lists(false);
        }
    }

    /// 用当前搜索保存一条（同名覆盖）。
    pub(super) fn save_smart_list(self: &Rc<Self>, name: String) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let query = ui.get_search_text().trim().to_string();
        if query.is_empty() {
            ui.set_smart_list_status(SharedString::from(crate::tr!(
                "先在搜索框输入查询，再保存为智能列表"
            )));
            return;
        }
        let name = name.trim().to_string();
        if name.is_empty() {
            ui.set_smart_list_status(SharedString::from(crate::tr!("给这条智能列表起个名字")));
            return;
        }
        // 写库放到后台线程（SQLite 不在 UI 线程做）
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let result = store
                .save_smart_list(&SmartList {
                    name: name.clone(),
                    query,
                })
                .map_err(|error| error.to_string());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match result {
                    Ok(lists) => {
                        push_smart_lists(&inner, &ui, lists);
                        ui.set_smart_list_name(SharedString::default());
                        ui.set_smart_list_status(SharedString::from(crate::tr!(
                            "已保存「{}」",
                            name
                        )));
                    }
                    Err(error) => {
                        ui.set_smart_list_status(SharedString::from(crate::tr!(
                            "保存失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 删除一条。
    pub(super) fn delete_smart_list(self: &Rc<Self>, name: String) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let result = store
                .delete_smart_list(&name)
                .and_then(|_| store.smart_lists())
                .map_err(|error| error.to_string());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match result {
                    Ok(lists) => {
                        push_smart_lists(&inner, &ui, lists);
                        ui.set_smart_list_status(SharedString::from(crate::tr!(
                            "已删除「{}」",
                            name
                        )));
                    }
                    Err(error) => {
                        ui.set_smart_list_status(SharedString::from(crate::tr!(
                            "删除失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 重新读库内设置（后台线程；结果回投 UI 线程）。
    fn refresh_smart_lists(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || match store.smart_lists() {
            Ok(lists) => {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    push_smart_lists(&inner, &ui, lists);
                });
            }
            Err(error) => {
                tracing::warn!(%error, "读取智能列表失败");
            }
        });
    }
}

/// 写缓存 + 刷新对话框与侧栏（UI 线程）。
fn push_smart_lists(inner: &Arc<Inner>, ui: &AppWindow, lists: Vec<SmartList>) {
    if let Ok(mut slot) = inner.smart_lists.lock() {
        *slot = lists.clone();
    }
    ui.set_smart_list_rows(ModelRc::new(VecModel::from(view::rows(&lists))));
    ui.set_smart_list_query(ui.get_search_text());
    push_sidebar(ui, inner);
}
