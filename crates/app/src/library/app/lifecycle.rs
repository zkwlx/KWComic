//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：库生命周期（切换 / 重命名 / 重新定位 / 移除 / 打开库）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::scan::*;
use super::sidebar::*;
use super::sidebar_tree::*;
use super::status::*;
use super::watch::*;
use super::*;

/// 注册表里该路径的显示名（用户重命名过就以它为准；library.rs 的 `rename` 只改这里）。
pub(super) fn registered_name(registry: &LibraryRegistry, path: &str) -> Option<String> {
    registry
        .list()
        .into_iter()
        .find(|entry| entry.path == path)
        .map(|entry| entry.name)
}

impl App {
    /// 打开「库切换」菜单（GAP-P1-9）：列出注册表里的库，当前库打勾。
    pub(super) fn open_library_menu(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let current = self
            .inner
            .library
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|info| info.root_path.clone()));
        let entries = self
            .inner
            .registry
            .lock()
            .map(|registry| registry.list())
            .unwrap_or_default();
        let items: Vec<LibraryEntryItem> = entries
            .iter()
            .map(|entry| LibraryEntryItem {
                name: SharedString::from(entry.name.clone()),
                path: SharedString::from(entry.path.clone()),
                current: current.as_deref() == Some(entry.path.as_str()),
            })
            .collect();
        ui.set_library_entries(ModelRc::new(VecModel::from(items)));
        ui.set_show_library_menu(true);
    }

    /// 重命名当前库（只改注册表里的显示名，不动目录）。
    pub(super) fn rename_library(self: &Rc<Self>, name: String) {
        let name = name.trim().to_string();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if name.is_empty() {
            ui.set_library_manage_status(SharedString::from(crate::tr!("名字不能为空")));
            return;
        }
        let Some(root) = self
            .inner
            .library
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|info| info.root_path.clone()))
        else {
            return;
        };
        match self
            .inner
            .registry
            .lock()
            .map(|mut registry| registry.rename(&root, &name))
        {
            Ok(Ok(())) => {
                if let Ok(mut slot) = self.inner.library.lock()
                    && let Some(info) = slot.as_mut()
                {
                    info.name = name.clone();
                }
                ui.set_library_name(SharedString::from(name.clone()));
                ui.set_library_manage_status(SharedString::from(crate::tr!(
                    "已重命名为：{}",
                    name
                )));
                push_sidebar(&ui, &self.inner);
                // 状态条也用库名（rename 只改注册表，刷新时同样以注册表为准）
                ui.set_status_text(SharedString::from(status_line(&self.inner)));
            }
            Ok(Err(error)) => {
                ui.set_library_manage_status(SharedString::from(crate::tr!(
                    "重命名失败：{}",
                    error
                )));
            }
            Err(_) => {}
        }
    }

    /// 重新定位：选新目录 → 校验是漫画库 → 更新注册表 → 打开新位置。
    pub(super) fn relocate_library(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(old) = self
            .inner
            .library
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|info| info.root_path.clone()))
        else {
            return;
        };
        let dialog = rfd::FileDialog::new().set_title(crate::tr!("选择库的新位置"));
        let Some(new_dir) = dialog.pick_folder() else {
            return;
        };
        if !new_dir.join(METADATA_DIR).join("library.db").is_file() {
            ui.set_library_manage_status(SharedString::from(crate::tr!(
                "该目录不是漫画库（缺少 .kwcomic/library.db）"
            )));
            return;
        }
        let new_path = new_dir.to_string_lossy().to_string();
        match self
            .inner
            .registry
            .lock()
            .map(|mut registry| registry.relocate(&old, &new_path))
        {
            Ok(Ok(())) => {
                ui.set_show_library_manage(false);
                ui.set_toast_text(SharedString::from(crate::tr!(
                    "已重新定位，正在打开新位置…"
                )));
                self.open_library_at(PathBuf::from(new_path), false);
            }
            Ok(Err(error)) => {
                ui.set_library_manage_status(SharedString::from(crate::tr!(
                    "重新定位失败：{}",
                    error
                )));
            }
            Err(_) => {}
        }
    }

    /// 从注册表移除当前库（磁盘文件保留）。
    pub(super) fn remove_library(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(root) = self
            .inner
            .library
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|info| info.root_path.clone()))
        else {
            return;
        };
        match self
            .inner
            .registry
            .lock()
            .map(|mut registry| registry.remove(&root))
        {
            Ok(Ok(())) => {
                ui.set_library_confirm_remove(false);
                ui.set_library_manage_status(SharedString::from(crate::tr!(
                    "已从注册表移除（磁盘文件保留）"
                )));
                ui.set_toast_text(SharedString::from(crate::tr!("已从注册表移除这个库")));
            }
            Ok(Err(error)) => {
                ui.set_library_manage_status(SharedString::from(crate::tr!("移除失败：{}", error)));
            }
            Err(_) => {}
        }
    }

    pub(super) fn pick_folder(self: &Rc<Self>, create: bool) {
        let dialog = rfd::FileDialog::new().set_title(if create {
            crate::tr!("选择要变成漫画库的目录")
        } else {
            crate::tr!("选择漫画库目录（含 .kwcomic）")
        });
        if let Some(directory) = dialog.pick_folder() {
            if create {
                // 新建库 = 建库 + 直接打开 + 首扫，不需要用户再点一次「打开库」
                self.create_library_at(directory);
            } else {
                self.open_library_at(directory, false);
            }
        }
    }

    /// 新建库并直接打开（UI 的「新建库」入口与集成测试共用；目录选择见 [`Self::pick_folder`]）。
    pub fn create_library_at(self: &Rc<Self>, path: PathBuf) {
        self.open_library_at(path, true);
    }

    pub(super) fn open_library_at(self: &Rc<Self>, path: PathBuf, create: bool) {
        let update_on_startup = self.settings.borrow().value().update_on_startup;
        open_library(&self.ui, &self.inner, path, create, update_on_startup);
    }

    /// Finder「打开方式」/ 拖到 Dock 图标（docs/12 GAP-P2-3）：
    /// 目录当库打开；漫画文件交给阅读器（书库自己不做单本阅读）。
    pub fn open_from_finder(self: &Rc<Self>, path: PathBuf) {
        if path.is_dir() {
            let looks_like_library = path.join(comic_library_core::METADATA_DIR).is_dir();
            if !looks_like_library {
                toast_async(
                    &self.ui,
                    crate::tr!(
                        "「{}」还不是漫画库（没有 {}）；可以先用「库 ▾ → 新建库」建库",
                        path.display(),
                        comic_library_core::METADATA_DIR,
                    ),
                );
                return;
            }
            tracing::info!(path = %path.display(), "Finder 打开：当作漫画库打开");
            self.open_library_at(path, false);
        } else if path.is_file() {
            tracing::info!(path = %path.display(), "Finder 打开：交给阅读器");
            match util::open_in_reader(&self.inner.data_root, &path) {
                Ok(None) => {}
                // 版本不一致：交给阅读器了，但要提示用户（书库与阅读器必须同版本）
                Ok(Some(notice)) => toast_async(&self.ui, notice),
                Err(error) => {
                    tracing::warn!(path = %path.display(), %error, "Finder 打开：转给阅读器失败");
                    toast_async(&self.ui, error);
                }
            }
        } else {
            toast_async(
                &self.ui,
                crate::tr!("Finder 打开的路径不存在：{}", path.display()),
            );
        }
    }
}

/// 打开 / 新建库（`App::open_library_at` 与「库受损」向导的异步回调共用）。
///
/// 只依赖 `Weak<AppWindow>` + `Arc<Inner>`，所以修复 / 恢复完成后的后台回调可以直接调它重开。
pub(super) fn open_library(
    ui: &slint::Weak<AppWindow>,
    inner: &Arc<Inner>,
    path: PathBuf,
    create: bool,
    update_on_startup: bool,
) {
    // 注册表里存绝对路径：相对路径换个工作目录启动就失效了
    let path = path.canonicalize().unwrap_or(path);
    let weak = ui.clone();
    set_status(
        &weak,
        if create {
            crate::tr!("正在建库…")
        } else {
            crate::tr!("正在打开库…")
        },
    );
    let inner = Arc::clone(inner);
    std::thread::spawn(move || {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| crate::tr!("漫画库").to_string());
        let opened = if create {
            LibraryStore::create(&path, &name)
        } else {
            LibraryStore::open(&path)
        };
        let store = match opened {
            Ok(store) => Arc::new(store),
            Err(error) => {
                let error_text = crate::tr!(
                    "{}：{}",
                    if create {
                        crate::tr!("建库失败")
                    } else {
                        crate::tr!("打开库失败")
                    },
                    error
                );
                if create {
                    // 新建失败没有「受损的库」可修：保持原来的提示
                    toast_async(&weak, error_text);
                    return;
                }
                // 打开失败：先体检（就在本后台线程里做——SQLite 读 + 文件头，别压 UI 线程），
                // 库文件在就弹「库受损」向导（LIB-30），否则维持原来的失败提示。
                let diagnosis = comic_library_core::maintenance::diagnose_library(&path);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    match diagnosis {
                        Ok(diagnosis) if diagnosis.db_exists => corrupt::show_corrupt_dialog(
                            &ui,
                            &inner,
                            path,
                            update_on_startup,
                            diagnosis,
                        ),
                        Ok(_) | Err(_) => toast_async(&weak, error_text),
                    }
                });
                return;
            }
        };

        if let Ok(mut info) = store.info() {
            // 显示名以注册表为准：用户在「库管理」里改过名时，库内名字不跟着变
            if let Ok(mut registry) = inner.registry.lock() {
                if let Some(name) = registered_name(&registry, &info.root_path) {
                    info.name = name;
                }
                let _ = registry.upsert(store.root(), &info.name, util::now_unix());
            }
        }
        if let Ok(mut slot) = inner.store.lock() {
            *slot = Some(Arc::clone(&store));
        }
        // 上一个库在途的封面请求已完成登记即可丢弃：结果回投时会按库根被拒收。
        if let Ok(mut pending) = inner.pending_covers.lock() {
            pending.clear();
        }
        if let Ok(mut slot) = inner.results.lock() {
            slot.clear();
        }
        // 目录树展开状态随库保存（LIB-09）：换库时清掉上一个库的，再按本库设置恢复。
        // 目录列表也从这里取一次：没有保存过展开状态时（第一次打开这个库）展开顶层目录。
        if let Ok(folders) = store.list_folders() {
            restore_expanded(&inner, &folders);
        }
        if let Ok(mut slot) = inner.tree_cursor.lock() {
            *slot = None;
        }
        // 「显示根」（docs/12 R12）是每个库的视图状态：换库清掉，免得指向上一个库的路径
        if let Ok(mut slot) = inner.tree_root.lock() {
            *slot = None;
        }
        if let Ok(mut slot) = inner.query.lock() {
            // 恢复该库上次的排序偏好（LIB-11；键见 docs/03 第 7 节）
            let mut query = QueryState::default();
            if let Ok(Some(name)) = store.setting("sortKey") {
                query.sort = preference::sort_key_from_name(&name);
            }
            if let Ok(Some(name)) = store.setting("sortDirection") {
                query.direction = preference::sort_direction_from_name(&name);
            }
            *slot = query;
        }
        // 跨重启恢复（`docs/05` LIB-38）：把上次退出时的视图 / 搜索 / 排序 / 选中 / 滚动写回。
        // 写在排序偏好之后：快照里的排序是退出那一刻的实际值，优先于 `sortKey` 偏好。
        let nav_restore = view::restore_nav_state(&inner, &store);
        if let Some(restore) = &nav_restore
            && let Ok(mut slot) = inner.tree_cursor.lock()
        {
            // 侧栏高亮跟随恢复的范围（目录行本身由下面的刷新重建）
            *slot = Some(restore.view_key.clone());
        }
        let (sort_index, sort_ascending) = inner
            .query
            .lock()
            .map(|query| {
                let index = SORT_KEYS
                    .iter()
                    .position(|key| *key == query.sort)
                    .unwrap_or(0) as i32;
                (index, matches!(query.direction, SortDirection::Asc))
            })
            .unwrap_or((0, true));

        let reset_weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = reset_weak.upgrade() {
                match &nav_restore {
                    Some(restore) => {
                        // 上次退出时的视图状态（LIB-38 跨重启恢复）
                        ui.set_search_text(SharedString::from(restore.search_text.clone()));
                        ui.set_view_title(SharedString::from(restore.view_title.clone()));
                        ui.set_sort_index(restore.sort_index);
                        ui.set_sort_ascending(restore.sort_ascending);
                        ui.set_selected_id(restore.selected_id);
                        ui.set_has_selection(restore.selected_id > 0);
                        ui.set_grid_scroll_y(restore.scroll_y);
                        ui.set_can_go_back(restore.can_go_back);
                        ui.set_can_go_forward(restore.can_go_forward);
                        if let Some(notice) = restore.folder_fallback_notice() {
                            set_toast(&reset_weak, notice);
                        }
                    }
                    None => {
                        ui.set_search_text(SharedString::default());
                        ui.set_sort_index(sort_index);
                        ui.set_sort_ascending(sort_ascending);
                        ui.set_view_title(SharedString::from(crate::tr!("全部漫画")));
                        ui.set_selected_id(-1);
                        ui.set_has_selection(false);
                        ui.set_tree_root_id(-1);
                    }
                }
            }
        });

        tracing::info!(path = %store.root().display(), "库已打开");
        // 每日首次打开自动备份（docs/03 §8.2 / LIB-30）：独立线程做，不拖慢打开与首屏查询；
        // 同一天重复打开直接跳过（`lastAutoBackupDay`），失败只记日志。
        // 新建库不备份（还没有内容，且首扫在途），它的第一次自动备份留给下次打开。
        if !create {
            let backup_store = Arc::clone(&store);
            std::thread::spawn(
                move || match backup_store.maybe_auto_backup(util::now_unix()) {
                    Ok(Some(entry)) => {
                        tracing::info!(backup = %entry.file_path, "已完成每日首次自动备份");
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(%error, "自动备份失败（不阻塞使用）");
                    }
                },
            );
        }
        // 打开库时先把阅读器的进度与阅读账本对进来（docs/03 第 6 节）：阅读器运行时
        // 书库可能没开着，通知会丢；这里补一次对账，统计面板的阅读排行才有数据。
        let reader_state_db = comic_core::paths::reader_state_db_path(&inner.data_root);
        // 全量对账（None）：阅读器关着的时候攒下的进度与账本在这里一次补齐
        match store.sync_from_reader_state(&reader_state_db, None) {
            Ok(updated) if updated > 0 => {
                tracing::info!(updated, "已合并阅读器的进度与阅读账本");
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "合并阅读器状态失败"),
        }
        // 文件监听（GAP-P2-5）：拖进来的漫画 2s 内自动入库
        start_watching(Arc::clone(&inner), weak.clone(), store.root().to_path_buf());
        refresh_all_async(Arc::clone(&inner), weak.clone());
        if create {
            // 新建库后直接开扫（LIB-02 的首扫）：给一条明确提示，配合加载遮罩说明正在做什么
            toast_async(&weak, crate::tr!("漫画库已创建，正在首次扫描…").to_string());
            scan_async(inner, weak);
        } else if update_on_startup {
            // 启动时更新（docs/05 LIB-03 触发表）：静默增量，不打断浏览
            if let Ok(mut slot) = inner.last_scan_at.lock() {
                *slot = Some(util::now_unix());
            }
            tracing::info!(path = %store.root().display(), "打开库触发启动时更新");
            auto_scan_async(Arc::clone(&inner), weak.clone());
        }
    });
}
