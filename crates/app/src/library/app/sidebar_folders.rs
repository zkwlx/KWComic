//! 侧栏目录行：把扁平目录树投影成虚拟化 `SidebarItem`，并附上子树未打开计数。
//!
//! 数据来源：`FolderNode.unread_count`（`library::folder::list_folders` 已沿父子树聚合）。
//! 消费方：`sidebar.slint` 的目录图标绿点与悬停数量。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::sidebar::{INDENT_STEP, KIND_FOLDER, folder_meta_text};
use super::sidebar_tree::ALL_FOLDERS_ID;
use super::tree_nav::VisibleRow;
use super::*;

/// [`folder_rows`] 的输入（参数超过 3 个，用具名结构体；见 AGENTS.md 第 3 节）。
pub(super) struct FolderRowsInput<'a> {
    pub nodes: &'a [FolderNode],
    /// 可见行（`tree_nav::visible_rows` 或 `tree_nav::matched_rows` 的输出）。
    pub visible: &'a [VisibleRow],
    /// 展开集合（非搜索态决定箭头方向；搜索态忽略）。
    pub expanded: &'a HashSet<i64>,
    /// 搜索时的目录命中数（含子目录）；`None` = 非搜索态，按目录总数显示。
    pub matched: Option<&'a HashMap<i64, u32>>,
    pub active_folder: Option<i64>,
    pub all_folders_active: bool,
    /// 搜索时的总命中数（显示在「全部目录」行）；`None` = 不显示计数。
    pub match_total: Option<u32>,
    pub cursor: Option<&'a str>,
}

/// 扁平化目录树（顺序与 [`VisibleRow`] 一致），返回带缩进、游标与未打开提示的行。
pub(super) fn folder_rows(input: FolderRowsInput<'_>) -> Vec<SidebarItem> {
    let by_id: HashMap<i64, &FolderNode> = input.nodes.iter().map(|node| (node.id, node)).collect();
    let mut rows = vec![SidebarItem {
        id: ALL_FOLDERS_ID as i32,
        key: SharedString::from("folder:all"),
        label: SharedString::from(crate::tr!("全部目录")),
        count_text: SharedString::from(match input.match_total {
            // 搜索态：命中总数（整目录口径的大小不混进来）
            Some(total) => folder_meta_text(total, 0),
            None => String::new(),
        }),
        unread_count: 0,
        unread_tooltip: SharedString::default(),
        active: input.all_folders_active,
        indent: 0.0,
        kind: KIND_FOLDER,
        has_children: false,
        expanded: false,
        dot_color: transparent_color(),
        depth: 0,
        cursor: input.cursor == Some("folder:all"),
    }];
    for row in input.visible {
        let Some(node) = by_id.get(&row.id) else {
            continue;
        };
        let key = format!("folder:{}", node.id);
        // 搜索时目录行是「命中结果」，不是可展开的树：不画展开箭头（子行由剪枝结果决定）
        let searching = input.matched.is_some();
        rows.push(SidebarItem {
            id: node.id as i32,
            key: SharedString::from(key.as_str()),
            label: SharedString::from(node.name.clone()),
            count_text: SharedString::from(match input.matched {
                // 搜索态：只给命中数
                Some(totals) => folder_meta_text(totals.get(&node.id).copied().unwrap_or(0), 0),
                None => folder_meta_text(node.total_comic_count, node.total_size_bytes),
            }),
            // 搜索剪枝只影响“显示哪些目录”，不影响目录本身是否还有未打开漫画。
            unread_count: node.unread_count as i32,
            unread_tooltip: if node.unread_count > 0 {
                SharedString::from(crate::tr!("此目录含 {} 部从未打开", node.unread_count))
            } else {
                SharedString::default()
            },
            active: input.active_folder == Some(node.id),
            indent: row.depth as f32 * INDENT_STEP,
            kind: KIND_FOLDER,
            has_children: !searching && row.has_children,
            expanded: !searching && input.expanded.contains(&node.id),
            dot_color: transparent_color(),
            depth: row.depth as i32,
            cursor: input.cursor == Some(key.as_str()),
        });
    }
    rows
}
