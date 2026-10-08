//! 书库应用状态机（由 `app.rs` 拆出）：库内目录操作（LIB-33）、拖入导入（LIB-08）、
//! 单本重扫（LIB-03）与「自动更新」开关（GAP-P2-1 的暂停语义）。
//!
//! 线程规则：文件系统与 SQLite 都在后台线程；UI 线程只写 Slint 模型与弹提示。
//! 唯一写入方：目录行/漫画路径的写入口都在 `comic-library-core`（`folder_ops`/`import`/`scan`）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::scan::*;
use super::sidebar::push_sidebar;
use super::sidebar_tree::*;
use super::status::*;
use super::*;

use crate::library::folder_view;

/// 目录编辑对话框的意图（新建 / 重命名）；放在 `Inner` 里是因为要跨到后台线程执行。
#[derive(Clone, Copy, Debug)]
pub(super) enum FolderEdit {
    Create { parent_id: i64 },
    Rename { folder_id: i64 },
}

impl App {
    /// 目录右键「更新此文件夹」（`docs/12` R12）：只扫描这个目录的子树——
    /// 缺失标记与空目录清理都限制在前缀内（`ScanOptions.under`），前缀外一律不动。
    pub(super) fn update_folder_subtree(self: &Rc<Self>, folder_id: i32) {
        if folder_id <= 0 {
            return;
        }
        scan_subtree_async(
            Arc::clone(&self.inner),
            self.ui.clone(),
            i64::from(folder_id),
        );
    }

    /// 目录右键「设为根」（`docs/12` R12）：侧栏目录树只显示这个子树（**视图状态，不写库**），
    /// 并切到该目录；面包屑首项变成「← 返回全部目录」。
    pub(super) fn set_tree_root(self: &Rc<Self>, folder_id: i32) {
        if folder_id <= 0 {
            return;
        }
        let path = self.inner.folders.lock().ok().and_then(|folders| {
            folders
                .iter()
                .find(|folder| folder.id == i64::from(folder_id))
                .map(|folder| folder.path.clone())
        });
        let Some(path) = path else {
            return;
        };
        if let Ok(mut slot) = self.inner.tree_root.lock() {
            *slot = Some(path);
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_tree_root_id(folder_id);
        }
        self.select_item_without_nav(format!("folder:{folder_id}"));
    }

    /// 面包屑「← 返回全部目录」（`docs/12` R12）：恢复完整目录树，当前范围不变。
    pub(super) fn clear_tree_root(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Ok(mut slot) = self.inner.tree_root.lock() {
            *slot = None;
        }
        ui.set_tree_root_id(-1);
        push_sidebar(&ui, &self.inner);
    }

    /// 目录节点（侧栏缓存里查，找不到返回 None）。
    fn folder_node(&self, folder_id: i64) -> Option<FolderNode> {
        self.inner
            .folders
            .lock()
            .ok()
            .and_then(|folders| folders.iter().find(|node| node.id == folder_id).cloned())
    }

    /// 「新建目录…」（LIB-33）：`parent_id = 0` 表示库根。
    pub(super) fn begin_create_folder(self: &Rc<Self>, parent_id: i32) {
        let parent_name = self
            .folder_node(parent_id as i64)
            .map(|node| node.name)
            .unwrap_or_default();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Ok(mut slot) = self.inner.folder_edit.lock() {
            *slot = Some(FolderEdit::Create {
                parent_id: parent_id as i64,
            });
        }
        ui.set_folder_edit_title(SharedString::from(folder_view::folder_edit_title(
            false,
            Some(parent_name.as_str()),
        )));
        ui.set_folder_edit_name(SharedString::default());
        ui.set_folder_edit_status(SharedString::default());
        ui.set_show_folder_edit(true);
    }

    /// 「重命名目录…」（LIB-33）：磁盘目录与库内路径前缀一起改。
    pub(super) fn begin_rename_folder(self: &Rc<Self>, folder_id: i32) {
        let Some(node) = self.folder_node(folder_id as i64) else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Ok(mut slot) = self.inner.folder_edit.lock() {
            *slot = Some(FolderEdit::Rename {
                folder_id: folder_id as i64,
            });
        }
        ui.set_folder_edit_title(SharedString::from(folder_view::folder_edit_title(
            true, None,
        )));
        ui.set_folder_edit_name(SharedString::from(node.name));
        ui.set_folder_edit_status(SharedString::default());
        ui.set_show_folder_edit(true);
    }

    /// 目录编辑对话框「确定」：名字由 core 校验（空 / 含 `/` / 重名都会报错）。
    pub(super) fn confirm_folder_edit(self: &Rc<Self>, name: String) {
        let Some(edit) = self
            .inner
            .folder_edit
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
        else {
            return;
        };
        let Some(store) = self.inner.store() else {
            set_toast(&self.ui, crate::tr!("请先打开漫画库").to_string());
            return;
        };
        let name = name.trim().to_string();
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = match edit {
                FolderEdit::Create { parent_id } => store
                    .create_folder(if parent_id > 0 { Some(parent_id) } else { None }, &name)
                    .map(|folder_id| (crate::tr!("已新建目录「{}」", name), Some(folder_id))),
                FolderEdit::Rename { folder_id } => store
                    .rename_folder(folder_id, &name)
                    .map(|()| (crate::tr!("已重命名为「{}」", name), None)),
            };
            match outcome {
                Ok((message, created_folder_id)) => {
                    // LIB-33：新建后直接选中这个目录（网格切到空目录也是明确反馈）
                    if let Some(folder_id) = created_folder_id {
                        // 新建子目录：展开祖先链 + 把键盘游标放到它身上（LIB-09，不然新目录藏在折叠的父节点里）
                        reveal_folder(&inner, folder_id);
                        if let Ok(mut query) = inner.query.lock() {
                            query.filter = LibraryFilter::All;
                            query.label_id = None;
                            query.list_id = None;
                            query.favorites_only = false;
                            query.folder_id = Some(folder_id);
                            query.view_key = format!("folder:{folder_id}");
                            query.view_title = name.clone();
                            // 搜索中新建目录 = 把搜索收窄到新目录（与点击目录行同一语义）
                            query.search_scope_set = !query.keyword.is_empty();
                        }
                        let weak_ui = weak.clone();
                        let title = name.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak_ui.upgrade() {
                                ui.set_view_title(SharedString::from(title));
                            }
                        });
                    }
                    close_folder_edit(&weak);
                    set_toast(&weak, message);
                    refresh_all_async(inner, weak);
                }
                Err(error) => {
                    // 校验失败留在对话框里，让用户改名字重试
                    tracing::warn!(%error, name, "目录操作失败");
                    if let Ok(mut slot) = inner.folder_edit.lock() {
                        *slot = Some(edit);
                    }
                    let message = format!("{error}");
                    let weak_ui = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak_ui.upgrade() {
                            ui.set_folder_edit_status(SharedString::from(message));
                        }
                    });
                }
            }
        });
    }

    pub(super) fn cancel_folder_edit(self: &Rc<Self>) {
        if let Ok(mut slot) = self.inner.folder_edit.lock() {
            *slot = None;
        }
        close_folder_edit(&self.ui);
    }

    /// 删除目录前的二次确认（文案带漫画数，见 `folder_view`）。
    pub(super) fn request_delete_folder(self: &Rc<Self>, folder_id: i32) {
        let Some(node) = self.folder_node(folder_id as i64) else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Ok(mut slot) = self.inner.folder_delete_target.lock() {
            *slot = Some(folder_id as i64);
        }
        ui.set_folder_delete_text(SharedString::from(folder_view::folder_delete_confirm_text(
            &node.name,
            node.total_comic_count,
        )));
        ui.set_show_folder_delete(true);
    }

    /// 确认删除：整棵树移入废纸篓 + 删库记录（漫画文件可恢复，重新扫描可再入库）。
    pub(super) fn confirm_delete_folder(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_show_folder_delete(false);
        ui.invoke_refocus();
        let Some(folder_id) = self
            .inner
            .folder_delete_target
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
        else {
            return;
        };
        let Some(store) = self.inner.store() else {
            return;
        };
        // 当前视图就是被删目录 → 切回「全部漫画」，避免留下空视图
        let mut reset_view = false;
        if let Ok(mut query) = self.inner.query.lock()
            && query.folder_id == Some(folder_id)
        {
            query.folder_id = None;
            query.view_key = "view:all".to_string();
            query.view_title = crate::tr!("全部漫画").to_string();
            reset_view = true;
        }
        if reset_view {
            ui.set_view_title(SharedString::from(crate::tr!("全部漫画")));
        }
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || match store.delete_folder(folder_id) {
            Ok(removed) => {
                set_toast(
                    &weak,
                    crate::tr!("已删除目录（移入废纸篓）· 清理 {} 条库记录", removed),
                );
                refresh_all_async(inner, weak);
            }
            Err(error) => toast_async(&weak, crate::tr!("删除目录失败：{}", error)),
        });
    }

    /// 「在访达中显示」目录（0 = 库根）。
    pub(super) fn reveal_folder(self: &Rc<Self>, folder_id: i32) {
        let Some(root) = self
            .inner
            .library
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|info| PathBuf::from(&info.root_path)))
        else {
            return;
        };
        let path = match self.folder_node(folder_id as i64) {
            Some(node) => root.join(node.path),
            None => root,
        };
        util::reveal_in_finder(&path);
    }

    /// 拖入导入（LIB-08）：把外部文件/目录复制进**当前目录**（无目录视图时进库根），随后自动扫描。
    pub(super) fn import_paths(self: &Rc<Self>, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let Some(store) = self.inner.store() else {
            set_toast(
                &self.ui,
                crate::tr!("请先打开漫画库，再拖入文件").to_string(),
            );
            return;
        };
        let folder_id = self
            .inner
            .query
            .lock()
            .ok()
            .and_then(|query| query.folder_id);
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let sources: Vec<String> = paths
                .iter()
                .map(|path| path.to_string_lossy().to_string())
                .collect();
            match store.import_paths(&sources, folder_id) {
                Ok(result) => {
                    for skipped in &result.skipped {
                        tracing::info!(item = %skipped, "导入跳过");
                    }
                    set_toast(&weak, folder_view::import_summary_text(&result));
                    if result.imported > 0 {
                        // 导入的是新文件：静默增量扫描（成功时才弹扫描汇总）
                        auto_scan_async(Arc::clone(&inner), weak);
                    }
                }
                Err(error) => toast_async(&weak, crate::tr!("导入失败：{}", error)),
            }
        });
    }

    /// 单本重扫（LIB-03）：文件内容被替换但时间戳没变时用；失败（文件缺失）会标记 missing。
    pub(super) fn rescan_comic(self: &Rc<Self>, comic_id: i32) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            match comic_library_core::rescan_comic(
                &store,
                comic_id as i64,
                crate::common::pdfium::locate_library().as_deref(),
            ) {
                Ok(()) => {
                    // 页数 / 封面都可能变：失效内存封面并重取（与换封面同一收尾）
                    refresh_after_cover_change(inner, weak.clone(), comic_id as i64);
                    set_toast(&weak, crate::tr!("已重新扫描这本书").to_string());
                }
                Err(error) => {
                    toast_async(&weak, crate::tr!("重新扫描失败：{}", error));
                    refresh_all_async(inner, weak);
                }
            }
        });
    }

    /// 「自动更新」开关（菜单「文件 → 自动更新」）：暂停后文件监听不再触发自动扫描。
    pub(super) fn set_auto_update(self: &Rc<Self>, enabled: bool) {
        self.inner
            .auto_scan_paused
            .store(!enabled, Ordering::SeqCst);
        tracing::info!(enabled, "库目录自动更新状态已切换");
        if let Some(ui) = self.ui.upgrade() {
            ui.set_auto_update_enabled(enabled);
        }
        set_toast(
            &self.ui,
            if enabled {
                crate::tr!("自动更新已恢复（库目录变化会增量扫描）").to_string()
            } else {
                crate::tr!("自动更新已暂停（仍可手动「更新库」）").to_string()
            },
        );
    }

    /// 把拖放数据里的路径交给导入链路（LIB-08）。
    pub(super) fn import_transfer(self: &Rc<Self>, transfer: &slint::DataTransfer) {
        let paths: Vec<PathBuf> = match transfer.file_paths() {
            Ok(paths) => paths.map(PathBuf::from).collect(),
            Err(error) => {
                tracing::warn!(%error, "拖放数据里没有文件路径");
                set_toast(
                    &self.ui,
                    crate::tr!("拖入的内容里没有可导入的文件").to_string(),
                );
                return;
            }
        };
        self.import_paths(paths);
    }
}

fn close_folder_edit(weak: &slint::Weak<AppWindow>) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_show_folder_edit(false);
            ui.set_folder_edit_status(SharedString::default());
            // 输入框随对话框销毁后键盘焦点会丢，Esc / Return 等裸键依赖 FocusScope 有焦点
            ui.invoke_refocus();
        }
    });
}

pub(super) fn wire_folders(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_begin_create_folder(move |parent_id| this.begin_create_folder(parent_id));

    let this = Rc::clone(app);
    ui.on_begin_rename_folder(move |folder_id| this.begin_rename_folder(folder_id));

    let this = Rc::clone(app);
    ui.on_confirm_folder_edit(move |name| this.confirm_folder_edit(name.to_string()));

    let this = Rc::clone(app);
    ui.on_cancel_folder_edit(move || this.cancel_folder_edit());

    let this = Rc::clone(app);
    ui.on_request_delete_folder(move |folder_id| this.request_delete_folder(folder_id));

    let this = Rc::clone(app);
    ui.on_confirm_delete_folder(move || this.confirm_delete_folder());

    let this = Rc::clone(app);
    ui.on_cancel_delete_folder(move || {
        if let Some(ui) = this.ui.upgrade() {
            ui.set_show_folder_delete(false);
            ui.invoke_refocus();
        }
    });

    let this = Rc::clone(app);
    ui.on_reveal_folder(move |folder_id| this.reveal_folder(folder_id));

    // docs/12 R12：目录右键「更新此文件夹 / 设为根」+ 面包屑「← 返回全部目录」
    let this = Rc::clone(app);
    ui.on_update_folder(move |folder_id| this.update_folder_subtree(folder_id));

    let this = Rc::clone(app);
    ui.on_set_tree_root(move |folder_id| this.set_tree_root(folder_id));

    let this = Rc::clone(app);
    ui.on_clear_tree_root(move || this.clear_tree_root());

    let this = Rc::clone(app);
    ui.on_dropped_files(move |transfer| this.import_transfer(&transfer));

    let this = Rc::clone(app);
    ui.on_rescan_comic(move |comic_id| this.rescan_comic(comic_id));

    let this = Rc::clone(app);
    ui.on_set_auto_update(move |enabled| this.set_auto_update(enabled));

    let this = Rc::clone(app);
    ui.on_escape_pressed(move || this.escape_pressed());
}
