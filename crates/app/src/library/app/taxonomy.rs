//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：标签与阅读列表管理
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
use super::view::*;
use super::*;

impl App {
    /// 打开「标签与阅读列表」管理对话框（GAP-P1-7）。
    pub(super) fn open_taxonomy_dialog(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_taxonomy_dialog(true);
            ui.set_taxo_rename_id(-1);
            ui.set_taxo_color_id(-1);
            ui.set_taxo_status(SharedString::default());
        }
        self.refresh_taxonomy_models();
    }

    /// 重建「管理对话框」与「右键勾选菜单」的标签/列表模型。
    pub(super) fn refresh_taxonomy_models(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let labels = store.list_labels().unwrap_or_default();
        let lists = store.list_reading_lists().unwrap_or_default();
        // 重写会话里的标签/列表缓存（侧栏与筛选都用它）
        if let Ok(mut slot) = self.inner.labels.lock() {
            *slot = labels.clone();
        }
        // 右键菜单的勾选态：针对当前右键的那部漫画
        let context_id = self
            .ui
            .upgrade()
            .map(|ui| ui.get_context_menu_id() as i64)
            .unwrap_or(-1);
        let taxonomy = if context_id > 0 {
            store.taxonomy_of_comic(context_id).ok()
        } else {
            None
        };
        let label_items: Vec<TaxoItem> = labels
            .iter()
            .map(|label| TaxoItem {
                kind: 0,
                id: label.id as i32,
                name: SharedString::from(label.name.clone()),
                count_text: SharedString::from(crate::tr!("{} 部", label.comic_count)),
                color: parse_color(&label.color),
                checked: taxonomy
                    .as_ref()
                    .is_some_and(|tax| tax.label_ids.contains(&label.id)),
            })
            .collect();
        let list_items: Vec<TaxoItem> = lists
            .iter()
            .map(|list| TaxoItem {
                kind: 1,
                id: list.id as i32,
                name: SharedString::from(list.name.clone()),
                count_text: SharedString::from(crate::tr!("{} 部", list.comic_count)),
                color: transparent_color(),
                checked: taxonomy
                    .as_ref()
                    .is_some_and(|tax| tax.list_ids.contains(&list.id)),
            })
            .collect();
        let label_model = ModelRc::new(VecModel::from(label_items.clone()));
        let list_model = ModelRc::new(VecModel::from(list_items.clone()));
        if let Some(ui) = self.ui.upgrade() {
            ui.set_manage_labels(label_model);
            ui.set_manage_lists(list_model);
            let context_labels: Vec<TaxoItem> = label_items;
            let context_lists: Vec<TaxoItem> = list_items;
            ui.set_context_labels(ModelRc::new(VecModel::from(context_labels)));
            ui.set_context_lists(ModelRc::new(VecModel::from(context_lists)));
        }
        // 侧栏也要跟着更新计数
        if let Some(ui) = self.ui.upgrade() {
            push_sidebar(&ui, &self.inner);
        }
    }

    /// 新建标签（kind=0）或阅读列表（kind=1）。
    pub(super) fn create_taxonomy(self: &Rc<Self>, kind: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let name = ui.get_taxo_new_text().trim().to_string();
        if name.is_empty() {
            ui.set_taxo_status(SharedString::from(crate::tr!("名称不能为空")));
            return;
        }
        let Some(store) = self.inner.store() else {
            return;
        };
        let result = if kind == 0 {
            store.create_label(&name, None).map(|label| label.name)
        } else {
            store.create_reading_list(&name).map(|list| list.name)
        };
        match result {
            Ok(name) => {
                ui.set_taxo_new_text(SharedString::default());
                ui.set_taxo_status(SharedString::from(crate::tr!("已创建：{}", name)));
                self.refresh_taxonomy_models();
            }
            Err(error) => ui.set_taxo_status(SharedString::from(crate::tr!("创建失败：{}", error))),
        }
    }

    /// 改名（标签 / 阅读列表）。
    pub(super) fn rename_taxonomy(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let kind = ui.get_taxo_rename_kind();
        let id = ui.get_taxo_rename_id() as i64;
        let name = ui.get_taxo_rename_text().trim().to_string();
        if id < 0 {
            return;
        }
        if name.is_empty() {
            ui.set_taxo_status(SharedString::from(crate::tr!("名称不能为空")));
            return;
        }
        let Some(store) = self.inner.store() else {
            return;
        };
        let result = if kind == 0 {
            store.rename_label(id, &name).map(|label| label.name)
        } else {
            store.rename_reading_list(id, &name).map(|_| name.clone())
        };
        match result {
            Ok(_) => {
                ui.set_taxo_rename_id(-1);
                ui.set_taxo_status(SharedString::from(crate::tr!("已改名为：{}", name)));
                self.refresh_taxonomy_models();
            }
            Err(error) => ui.set_taxo_status(SharedString::from(crate::tr!("改名失败：{}", error))),
        }
    }

    /// 改标签颜色（颜色只接受 core 调色板里的值）。
    pub(super) fn set_label_color(self: &Rc<Self>, label_id: i32, color_index: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(color) = usize::try_from(color_index)
            .ok()
            .and_then(|index| comic_library_core::LABEL_COLORS.get(index))
            .map(|color| (*color).to_string())
        else {
            ui.set_taxo_status(SharedString::from(crate::tr!("颜色下标越界")));
            return;
        };
        match store.set_label_color(label_id as i64, &color) {
            Ok(()) => {
                ui.set_taxo_color_id(-1);
                ui.set_taxo_status(SharedString::from(crate::tr!("已改色：{}", color)));
                self.refresh_taxonomy_models();
            }
            Err(error) => ui.set_taxo_status(SharedString::from(crate::tr!("改色失败：{}", error))),
        }
    }

    /// 删除标签 / 阅读列表（关联关系随外键级联删除）。
    pub(super) fn delete_taxonomy(self: &Rc<Self>, kind: i32, id: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(store) = self.inner.store() else {
            return;
        };
        let result = if kind == 0 {
            store.delete_label(id as i64)
        } else {
            store.delete_reading_list(id as i64)
        };
        match result {
            Ok(()) => {
                ui.set_taxo_status(SharedString::from(if kind == 0 {
                    crate::tr!("已删除标签")
                } else {
                    crate::tr!("已删除阅读列表")
                }));
                self.refresh_taxonomy_models();
                refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
            }
            Err(error) => ui.set_taxo_status(SharedString::from(crate::tr!("删除失败：{}", error))),
        }
    }

    /// 切换「当前右键卡片」的标签 / 列表归属。
    pub(super) fn toggle_taxonomy(self: &Rc<Self>, kind: i32, id: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let comic_id = ui.get_context_menu_id() as i64;
        if comic_id <= 0 {
            return;
        }
        let Some(store) = self.inner.store() else {
            return;
        };
        let current = store.taxonomy_of_comic(comic_id).unwrap_or_default();
        let included = if kind == 0 {
            !current.label_ids.contains(&(id as i64))
        } else {
            !current.list_ids.contains(&(id as i64))
        };
        let result = if kind == 0 {
            store.set_comic_label(comic_id, id as i64, included)
        } else {
            store.set_comic_in_list(comic_id, id as i64, included)
        };
        match result {
            Ok(()) => {
                tracing::info!(comic_id, kind, id, included, "归属已更新");
                self.refresh_taxonomy_models();
                refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
            }
            Err(error) => {
                ui.set_taxo_status(SharedString::from(crate::tr!("更新归属失败：{}", error)));
            }
        }
    }
}
