//! 书库应用状态机（由 `library/app.rs` 拆出的模块）：侧栏统一行模型。
//!
//! 一个 `[SidebarItem]` 模型承载分区标题 / 默认列表 / 标签 / 阅读列表 / 目录树，
//! Slint 侧用一个 `ListView` 渲染（LIB-09：10,000 节点也要流畅；AGENTS.md 第 9 节「长列表必须虚拟化」）。
//! 模型对象**始终复用同一个 `VecModel`**：行内容变化走 `set_row_data`，结构变化走 `set_vec`，
//! ListView 的滚动位置因此能保住（每次新建模型会让滚动条跳回顶部）。
//!
//! 数据来源：`Inner` 里的目录树 / 标签 / 阅读列表缓存 + 展开集合 + 键盘游标。
//! 消费方：`ui/sidebar.slint`；面包屑与目录计数另外写进 `AppWindow` 的属性。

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
use super::sidebar_tree::ALL_FOLDERS_ID;
#[allow(unused_imports)]
use super::stats::*;
#[allow(unused_imports)]
use super::status::*;
#[allow(unused_imports)]
use super::taxonomy::*;
#[allow(unused_imports)]
use super::tree_nav::*;
#[allow(unused_imports)]
use super::view::*;
use super::*;

/// 侧栏行的类型（与 `ui/types.slint` 的 `SidebarItem.kind` 对齐）。
pub(super) const KIND_VIEW: i32 = 0;
pub(super) const KIND_LABEL: i32 = 1;
pub(super) const KIND_FOLDER: i32 = 2;
pub(super) const KIND_SECTION: i32 = 3;
pub(super) const KIND_LIST: i32 = 4;
/// 目录树每层的缩进（与 `sidebar.slint` 的参考线间距一致）。
const INDENT_STEP: f32 = 14.0;

/// 侧栏统一行模型（分区标题 / 默认列表 / 标签 / 阅读列表 / 目录树）——只读内存缓存，UI 线程直接重建。
pub(super) fn push_sidebar(ui: &AppWindow, inner: &Arc<Inner>) {
    let rows = build_sidebar_rows(inner);
    sync_sidebar_model(ui, rows);
    push_crumbs(ui, inner);
}

/// 组装全部侧栏行。
fn build_sidebar_rows(inner: &Arc<Inner>) -> Vec<SidebarItem> {
    let counts = inner
        .counts
        .lock()
        .ok()
        .and_then(|counts| *counts)
        .unwrap_or_default();
    let query = inner
        .query
        .lock()
        .map(|query| query.clone())
        .unwrap_or_default();
    let active_key = query.view_key.clone();
    let cursor = inner
        .tree_cursor
        .lock()
        .ok()
        .and_then(|cursor| cursor.clone());

    let mut rows = vec![
        section_row(crate::tr!("默认列表")),
        sidebar_item(
            KIND_VIEW,
            "view:all",
            crate::tr!("全部漫画"),
            counts.all,
            active_key == "view:all",
        ),
        sidebar_item(
            KIND_VIEW,
            "view:favorites",
            crate::tr!("收藏"),
            counts.favorites,
            active_key == "view:favorites",
        ),
        sidebar_item(
            KIND_VIEW,
            "view:unread",
            crate::tr!("未读"),
            counts.unread,
            active_key == "view:unread",
        ),
        sidebar_item(
            KIND_VIEW,
            "view:in-progress",
            crate::tr!("在读"),
            counts.in_progress,
            active_key == "view:in-progress",
        ),
        sidebar_item(
            KIND_VIEW,
            "view:highly-rated",
            crate::tr!("高评分"),
            counts.highly_rated,
            active_key == "view:highly-rated",
        ),
        sidebar_item(
            KIND_VIEW,
            "view:recent",
            crate::tr!("最近添加"),
            counts.recent,
            active_key == "view:recent",
        ),
    ];

    let labels = inner
        .labels
        .lock()
        .map(|labels| labels.clone())
        .unwrap_or_default();
    if !labels.is_empty() {
        rows.push(section_row(crate::tr!("标签")));
    }
    for label in &labels {
        let mut item = sidebar_item(
            KIND_LABEL,
            &format!("label:{}", label.id),
            &label.name,
            label.comic_count,
            active_key == format!("label:{}", label.id),
        );
        item.dot_color = parse_color(&label.color);
        rows.push(item);
    }

    // 阅读列表分区（LIB-16）：选中后按列表顺序显示，并可「按当前顺序保存列表顺序」
    let lists = inner
        .lists
        .lock()
        .map(|lists| lists.clone())
        .unwrap_or_default();
    if !lists.is_empty() {
        rows.push(section_row(crate::tr!("阅读列表")));
    }
    for list in &lists {
        rows.push(sidebar_item(
            KIND_LIST,
            &format!("list:{}", list.id),
            &list.name,
            list.comic_count,
            active_key == format!("list:{}", list.id),
        ));
    }

    let folders = inner
        .folders
        .lock()
        .map(|folders| folders.clone())
        .unwrap_or_default();
    let expanded = inner
        .expanded
        .lock()
        .map(|expanded| expanded.clone())
        .unwrap_or_default();
    rows.push(section_row(crate::tr!("目录")));
    if folders.is_empty() {
        rows.push(empty_row(crate::tr!("（还没有目录）")));
    } else {
        rows.extend(folder_rows(
            &folders,
            &expanded,
            query.folder_id,
            &active_key,
            cursor.as_deref(),
        ));
    }
    if rows.is_empty() {
        rows.push(sidebar_item(
            KIND_VIEW,
            "view:all",
            crate::tr!("全部漫画"),
            0,
            true,
        ));
    }
    rows
}

/// 一个普通条目行。
fn sidebar_item(
    kind: i32,
    key: &str,
    label: impl Into<SharedString>,
    count: u32,
    active: bool,
) -> SidebarItem {
    SidebarItem {
        id: 0,
        key: SharedString::from(key),
        label: label.into(),
        count_text: SharedString::from(count_text(count)),
        active,
        indent: 0.0,
        kind,
        has_children: false,
        expanded: false,
        dot_color: transparent_color(),
        depth: 0,
        cursor: false,
    }
}

/// 分区标题行（不可选、不参与键盘游标）。
fn section_row(label: impl Into<SharedString>) -> SidebarItem {
    let mut item = sidebar_item(KIND_SECTION, "", label, 0, false);
    item.count_text = SharedString::default();
    item
}

/// 空态提示行。
fn empty_row(label: impl Into<SharedString>) -> SidebarItem {
    let mut item = sidebar_item(KIND_SECTION, "", label, 0, false);
    item.count_text = SharedString::default();
    item
}

fn count_text(count: u32) -> String {
    if count == 0 {
        String::new()
    } else {
        count.to_string()
    }
}

/// 扁平化目录树（与 `tree_nav::visible_rows` 同序），返回带缩进与游标标记的行。
pub(super) fn folder_rows(
    nodes: &[FolderNode],
    expanded: &HashSet<i64>,
    active_folder: Option<i64>,
    active_key: &str,
    cursor: Option<&str>,
) -> Vec<SidebarItem> {
    // 一次遍历建索引：10,000 个目录时不能在每个节点上再线性扫一遍（O(n²)）
    let by_id: HashMap<i64, &FolderNode> = nodes.iter().map(|node| (node.id, node)).collect();
    let parents: HashSet<i64> = nodes.iter().map(|node| node.parent_id).collect();
    let entries: Vec<TreeEntry> = nodes
        .iter()
        .map(|node| TreeEntry {
            id: node.id,
            parent_id: node.parent_id,
            has_children: parents.contains(&node.id),
        })
        .collect();
    let mut rows = vec![SidebarItem {
        id: ALL_FOLDERS_ID as i32,
        key: SharedString::from("folder:all"),
        label: SharedString::from(crate::tr!("全部目录")),
        count_text: SharedString::default(),
        active: active_key == "folder:all",
        indent: 0.0,
        kind: KIND_FOLDER,
        has_children: false,
        expanded: false,
        dot_color: transparent_color(),
        depth: 0,
        cursor: cursor == Some("folder:all"),
    }];
    for row in crate::library::app::tree_nav::visible_rows(&entries, expanded) {
        let Some(node) = by_id.get(&row.id) else {
            continue;
        };
        let key = format!("folder:{}", node.id);
        rows.push(SidebarItem {
            id: node.id as i32,
            key: SharedString::from(key.as_str()),
            label: SharedString::from(node.name.clone()),
            count_text: SharedString::from(count_text(node.total_comic_count)),
            active: active_folder == Some(node.id),
            indent: row.depth as f32 * INDENT_STEP,
            kind: KIND_FOLDER,
            has_children: row.has_children,
            expanded: expanded.contains(&node.id),
            dot_color: transparent_color(),
            depth: row.depth as i32,
            cursor: cursor == Some(key.as_str()),
        });
    }
    rows
}

/// 把行写进侧栏模型：同一个 `VecModel` 上做增量更新（长度不变只改变化的行）。
fn sync_sidebar_model(ui: &AppWindow, rows: Vec<SidebarItem>) {
    let existing = ui.get_sidebar_rows();
    let Some(model) = existing.as_any().downcast_ref::<VecModel<SidebarItem>>() else {
        ui.set_sidebar_rows(ModelRc::new(VecModel::from(rows)));
        return;
    };
    if model.row_count() == rows.len() {
        for (index, row) in rows.into_iter().enumerate() {
            let same = model
                .row_data(index)
                .map(|current| sidebar_row_same(&current, &row))
                .unwrap_or(false);
            if !same {
                model.set_row_data(index, row);
            }
        }
    } else {
        model.set_vec(rows);
    }
    ui.set_tree_cursor_index(cursor_index(&existing));
}

/// 两行是否完全一致（跳过无意义的 set_row_data，避免整屏重绘）。
fn sidebar_row_same(left: &SidebarItem, right: &SidebarItem) -> bool {
    left.id == right.id
        && left.key == right.key
        && left.label == right.label
        && left.count_text == right.count_text
        && left.active == right.active
        && left.indent == right.indent
        && left.kind == right.kind
        && left.has_children == right.has_children
        && left.expanded == right.expanded
        && left.depth == right.depth
        && left.cursor == right.cursor
}

/// 当前游标行在模型里的下标（-1 = 没有游标）。
fn cursor_index(model: &ModelRc<SidebarItem>) -> i32 {
    for index in 0..model.row_count() {
        if model.row_data(index).is_some_and(|item| item.cursor) {
            return index as i32;
        }
    }
    -1
}

/// 面包屑（LIB-09）：当前目录的路径分段 + 目录计数；非目录视图清空。
fn push_crumbs(ui: &AppWindow, inner: &Arc<Inner>) {
    let query = inner
        .query
        .lock()
        .map(|query| query.clone())
        .unwrap_or_default();
    let folders = inner
        .folders
        .lock()
        .map(|folders| folders.clone())
        .unwrap_or_default();
    let Some(folder_id) = query.folder_id else {
        ui.set_folder_crumbs(ModelRc::new(VecModel::from(Vec::<CrumbItem>::new())));
        ui.set_folder_meta(SharedString::default());
        return;
    };
    let Some(node) = folders.iter().find(|node| node.id == folder_id) else {
        ui.set_folder_crumbs(ModelRc::new(VecModel::from(Vec::<CrumbItem>::new())));
        ui.set_folder_meta(SharedString::default());
        return;
    };
    // path 是相对库根的路径（如 "系列/卷一"），逐级映射回目录 id
    let mut crumbs = vec![CrumbItem {
        label: SharedString::from(crate::tr!("全部目录")),
        key: SharedString::from("folder:all"),
        current: false,
    }];
    let mut prefix = String::new();
    let segments: Vec<&str> = node
        .path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for (index, segment) in segments.iter().enumerate() {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(segment);
        let key = folders
            .iter()
            .find(|candidate| candidate.path == prefix)
            .map(|candidate| format!("folder:{}", candidate.id))
            .unwrap_or_default();
        crumbs.push(CrumbItem {
            label: SharedString::from(*segment),
            key: SharedString::from(key.as_str()),
            current: index + 1 == segments.len(),
        });
    }
    ui.set_folder_crumbs(ModelRc::new(VecModel::from(crumbs)));
    ui.set_folder_meta(SharedString::from(crate::tr!(
        "{} 部 · {} 个子目录",
        node.total_comic_count,
        node.folder_count,
    )));
}

/// `#RRGGBB` → slint 颜色（标签色板只有这一种格式，解析失败退回灰色）。
pub(super) fn parse_color(value: &str) -> slint::Color {
    let hex = value.trim_start_matches('#');
    if hex.len() >= 6
        && let (Ok(red), Ok(green), Ok(blue)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        )
    {
        return slint::Color::from_rgb_u8(red, green, blue);
    }
    slint::Color::from_rgb_u8(0x6b, 0x6b, 0x70)
}
