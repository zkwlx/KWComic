//! 书库目录树的**状态**（由 `library/app/sidebar.rs` 拆出，满足 600 行上限）：
//! 键盘游标 / 展开集合的持久化 / 新目录的展开与定位。
//!
//! 纯导航逻辑在 `tree_nav.rs`（无 Slint、带单测）；这里负责把它接到 `Inner` 状态、
//! 库内设置（`sidebarExpandedFolders`）与侧栏模型上。
//!
//! 单一写入方：`expanded` / `tree_cursor` 只在本模块被写（打开库时的复位见 `lifecycle`）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::sidebar::{KIND_FOLDER, display_folders, push_sidebar, visible_folder_rows};
use super::tree_nav::{TreeNav, TreeStep, VisibleRow, compute_step};
use super::*;

/// 「全部目录」伪目录 id（查询 key `folder:all`）。
pub(super) const ALL_FOLDERS_ID: i64 = 0;
/// 展开集合的库内设置键（`docs/03` §7.3 的库设置表：键名不做兼容保证）。
pub(super) const EXPANDED_SETTING: &str = "sidebarExpandedFolders";

/// 目录 id → 侧栏行的 key（「全部目录」伪节点用 `folder:all`，与查询层对齐）。
pub(super) fn folder_key(id: i64) -> String {
    if id == ALL_FOLDERS_ID {
        "folder:all".to_string()
    } else {
        format!("folder:{id}")
    }
}

/// 侧栏行的 key → 目录 id（`folder:all` = 伪节点；其它无法解析的 key 返回 None）。
pub(super) fn folder_id_from_key(key: &str) -> Option<i64> {
    let id = key.strip_prefix("folder:")?;
    if id == "all" {
        return Some(ALL_FOLDERS_ID);
    }
    id.parse::<i64>().ok()
}

/// 只把「旧游标 / 新游标」两行的标记改掉（方向键移动时用，避免整模型重写）。
pub(super) fn set_tree_cursor(ui: &AppWindow, new_key: Option<&str>) {
    let model = ui.get_sidebar_rows();
    let mut cursor_index = -1i32;
    for index in 0..model.row_count() {
        let Some(mut item) = model.row_data(index) else {
            continue;
        };
        if item.kind != KIND_FOLDER {
            continue;
        }
        let key = item.key.to_string();
        let is_cursor = new_key == Some(key.as_str());
        if item.cursor != is_cursor {
            item.cursor = is_cursor;
            model.set_row_data(index, item);
        }
        if is_cursor {
            cursor_index = index as i32;
        }
    }
    ui.set_tree_cursor_index(cursor_index);
}

/// 目录树键盘导航（LIB-09）：↑↓←→ 移动游标 / 展开折叠；`activate` = 回车进入目录。
pub(super) fn folder_key_nav(app: &Rc<App>, action: &str) {
    let Some(ui) = app.ui.upgrade() else {
        return;
    };
    let Some(action) = parse_nav(action) else {
        tracing::debug!(action, "未知的侧栏方向键动作");
        return;
    };
    let folders = app
        .inner
        .folders
        .lock()
        .map(|folders| folders.clone())
        .unwrap_or_default();
    // 与侧栏渲染共用同一份「显示根」过滤（docs/12 R12）：否则键盘游标会走到看不见的行上
    let folders = display_folders(&app.inner, &folders);
    if folders.is_empty() {
        return;
    }
    let expanded = app
        .inner
        .expanded
        .lock()
        .map(|expanded| expanded.clone())
        .unwrap_or_default();
    let cursor = app
        .inner
        .tree_cursor
        .lock()
        .ok()
        .and_then(|cursor| cursor.clone());
    let search_active = app
        .inner
        .query
        .lock()
        .map(|query| !query.keyword.is_empty())
        .unwrap_or(false);
    // 与侧栏渲染共用同一份可见行：搜索时是命中剪枝树，游标不会走到看不见的行上
    let (visible, _) = visible_folder_rows(&app.inner, &folders, &expanded, search_active);
    let mut rows = vec![VisibleRow {
        id: ALL_FOLDERS_ID,
        parent_id: -1,
        has_children: false,
        depth: 0,
    }];
    rows.extend(visible);
    let cursor_id = cursor.as_deref().and_then(folder_id_from_key);
    let direction = match action {
        FolderNav::Up => TreeNav::Up,
        FolderNav::Down => TreeNav::Down,
        FolderNav::Left => TreeNav::Left,
        FolderNav::Right => TreeNav::Right,
        FolderNav::Activate => {
            // 回车：进入游标所在的目录（没有游标时不动作）
            if let Some(cursor_id) = cursor_id {
                app.select_item(format!("folder:{cursor_id}"));
            }
            return;
        }
    };
    let step = compute_step(&rows, cursor_id, direction);
    let (new_cursor, expand) = match step {
        TreeStep::Move(id) => (Some(id), None),
        TreeStep::Toggle { id, expand } => (Some(id), Some(expand)),
        TreeStep::Stay => return,
    };
    if let Some(expand) = expand {
        let changed = {
            let Ok(mut slot) = app.inner.expanded.lock() else {
                return;
            };
            let id = new_cursor.unwrap_or(ALL_FOLDERS_ID);
            if expand {
                slot.insert(id)
            } else {
                slot.remove(&id)
            }
        };
        if changed {
            persist_expanded(app);
        }
    }
    let new_key = new_cursor.map(folder_key);
    tracing::debug!(?action, ?cursor, ?new_key, "目录树键盘导航");
    if let Ok(mut slot) = app.inner.tree_cursor.lock() {
        *slot = new_key.clone();
    }
    if expand.is_some() {
        // 展开 / 折叠会改变行集合：整表重建（滚动位置由 tree-cursor-index 拉回来）
        push_sidebar(&ui, &app.inner);
    }
    set_tree_cursor(&ui, new_key.as_deref());
}

/// 目录树方向键动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderNav {
    Up,
    Down,
    Left,
    Right,
    Activate,
}

fn parse_nav(action: &str) -> Option<FolderNav> {
    match action {
        "up" => Some(FolderNav::Up),
        "down" => Some(FolderNav::Down),
        "left" => Some(FolderNav::Left),
        "right" => Some(FolderNav::Right),
        "activate" => Some(FolderNav::Activate),
        _ => None,
    }
}

/// 展开集合落盘（LIB-09「状态持久化」）：写在库内 setting 表，随库保存。
///
/// 唯一写入方是目录树模块；SQLite 写在后台线程，UI 线程不碰 IO。
pub(super) fn persist_expanded(app: &Rc<App>) {
    persist_expanded_inner(&app.inner);
}

/// 同 [`persist_expanded`]，但只收 `Arc<Inner>`（后台线程也可以调用）。
pub(super) fn persist_expanded_inner(inner: &Arc<Inner>) {
    let expanded = inner
        .expanded
        .lock()
        .map(|expanded| expanded.clone())
        .unwrap_or_default();
    let Some(store) = inner.store() else {
        return;
    };
    std::thread::spawn(move || {
        let mut ids: Vec<i64> = expanded.into_iter().collect();
        ids.sort_unstable();
        let json = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_string());
        if let Err(error) = store.set_setting(EXPANDED_SETTING, &json) {
            tracing::warn!(%error, "侧栏展开状态写入失败");
        }
    });
}

/// 展开某个目录的祖先链并把键盘游标放到它身上（新建子目录后「看得见」新目录）。
///
/// 可以在后台线程调用（只碰 `Inner` 的 Mutex 与 `LibraryStore`）。
pub(super) fn reveal_folder(inner: &Arc<Inner>, folder_id: i64) {
    let Some(store) = inner.store() else {
        return;
    };
    let folders = store.list_folders().unwrap_or_default();
    let Some(node) = folders.iter().find(|node| node.id == folder_id) else {
        return;
    };
    let mut ancestors = Vec::new();
    let mut current = node.parent_id;
    while current != ALL_FOLDERS_ID {
        ancestors.push(current);
        let Some(parent) = folders.iter().find(|node| node.id == current) else {
            break;
        };
        current = parent.parent_id;
    }
    if let Ok(mut slot) = inner.expanded.lock() {
        for id in ancestors {
            slot.insert(id);
        }
    }
    if let Ok(mut slot) = inner.tree_cursor.lock() {
        *slot = Some(folder_key(folder_id));
    }
    persist_expanded_inner(inner);
}

/// 从设置里恢复展开集合；没有记录（首次打开该库）时展开顶层目录。
pub(super) fn restore_expanded(inner: &Arc<Inner>, folders: &[FolderNode]) {
    let stored = inner.store().and_then(|store| {
        store
            .setting(EXPANDED_SETTING)
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str::<Vec<i64>>(&json).ok())
    });
    let Ok(mut expanded) = inner.expanded.lock() else {
        return;
    };
    expanded.clear();
    match stored {
        Some(ids) => {
            for id in ids {
                if folders.iter().any(|folder| folder.id == id) {
                    expanded.insert(id);
                }
            }
        }
        None => {
            for folder in folders.iter().filter(|folder| folder.parent_id == 0) {
                expanded.insert(folder.id);
            }
        }
    }
}
