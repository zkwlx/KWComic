//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：侧栏模型（默认列表 / 标签 / 目录树）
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
use super::stats::*;
#[allow(unused_imports)]
use super::status::*;
#[allow(unused_imports)]
use super::taxonomy::*;
#[allow(unused_imports)]
use super::view::*;
use super::*;

/// 侧栏模型（默认列表 / 标签 / 目录树）——只读内存缓存，可在 UI 线程直接重建。
pub(super) fn push_sidebar(ui: &AppWindow, inner: &Arc<Inner>) {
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

    let view_items = vec![
        sidebar_item(
            "view:all",
            crate::tr!("全部漫画"),
            counts.all,
            active_key == "view:all",
            0.0,
        ),
        sidebar_item(
            "view:favorites",
            crate::tr!("收藏"),
            counts.favorites,
            active_key == "view:favorites",
            0.0,
        ),
        sidebar_item(
            "view:unread",
            crate::tr!("未读"),
            counts.unread,
            active_key == "view:unread",
            0.0,
        ),
        sidebar_item(
            "view:in-progress",
            crate::tr!("在读"),
            counts.in_progress,
            active_key == "view:in-progress",
            0.0,
        ),
        sidebar_item(
            "view:highly-rated",
            crate::tr!("高评分"),
            counts.highly_rated,
            active_key == "view:highly-rated",
            0.0,
        ),
        sidebar_item(
            "view:recent",
            crate::tr!("最近添加"),
            counts.recent,
            active_key == "view:recent",
            0.0,
        ),
    ];
    ui.set_view_items(ModelRc::new(VecModel::from(view_items)));

    let labels = inner
        .labels
        .lock()
        .map(|labels| labels.clone())
        .unwrap_or_default();
    let label_items: Vec<SidebarItem> = labels
        .iter()
        .map(|label| {
            let mut item = sidebar_item(
                &format!("label:{}", label.id),
                &label.name,
                label.comic_count,
                active_key == format!("label:{}", label.id),
                0.0,
            );
            item.dot_color = parse_color(&label.color);
            item.kind = 1;
            item
        })
        .collect();
    ui.set_label_items(ModelRc::new(VecModel::from(label_items)));

    // 阅读列表分区（LIB-16）：选中后按列表顺序显示，并可「按当前顺序保存列表顺序」
    let lists = inner
        .lists
        .lock()
        .map(|lists| lists.clone())
        .unwrap_or_default();
    let list_items: Vec<SidebarItem> = lists
        .iter()
        .map(|list| {
            sidebar_item(
                &format!("list:{}", list.id),
                &list.name,
                list.comic_count,
                active_key == format!("list:{}", list.id),
                0.0,
            )
        })
        .collect();
    ui.set_list_items(ModelRc::new(VecModel::from(list_items)));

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
    ui.set_folder_items(ModelRc::new(VecModel::from(flatten_folders(
        &folders,
        &expanded,
        query.folder_id,
        &active_key,
    ))));
}

pub(super) fn sidebar_item(
    key: &str,
    label: impl Into<SharedString>,
    count: u32,
    active: bool,
    indent: f32,
) -> SidebarItem {
    SidebarItem {
        id: 0,
        key: SharedString::from(key),
        label: label.into(),
        count_text: SharedString::from(if count == 0 {
            String::new()
        } else {
            count.to_string()
        }),
        active,
        indent,
        kind: 0,
        has_children: false,
        expanded: false,
        dot_color: transparent_color(),
    }
}

/// 扁平化目录树（按父节点分组 + 展开状态过滤），返回带缩进的行。
pub(super) fn flatten_folders(
    nodes: &[FolderNode],
    expanded: &HashSet<i64>,
    active_folder: Option<i64>,
    active_key: &str,
) -> Vec<SidebarItem> {
    let mut children: HashMap<i64, Vec<&FolderNode>> = HashMap::new();
    for node in nodes {
        children.entry(node.parent_id).or_default().push(node);
    }
    let mut items = vec![SidebarItem {
        id: 0,
        key: SharedString::from("folder:all"),
        label: SharedString::from(crate::tr!("全部目录")),
        count_text: SharedString::default(),
        active: active_key == "folder:all",
        indent: 0.0,
        kind: 2,
        has_children: false,
        expanded: false,
        dot_color: transparent_color(),
    }];

    struct Walker<'a> {
        children: HashMap<i64, Vec<&'a FolderNode>>,
    }
    impl Walker<'_> {
        fn walk(
            &self,
            parent: i64,
            depth: usize,
            expanded: &HashSet<i64>,
            active_folder: Option<i64>,
            items: &mut Vec<SidebarItem>,
        ) {
            let Some(list) = self.children.get(&parent) else {
                return;
            };
            for node in list {
                let has_children = self.children.contains_key(&node.id);
                let is_expanded = expanded.contains(&node.id);
                items.push(SidebarItem {
                    id: node.id as i32,
                    key: SharedString::from(format!("folder:{}", node.id)),
                    label: SharedString::from(node.name.clone()),
                    count_text: SharedString::from(if node.total_comic_count == 0 {
                        String::new()
                    } else {
                        node.total_comic_count.to_string()
                    }),
                    active: active_folder == Some(node.id),
                    indent: (depth as f32) * 12.0,
                    kind: 2,
                    has_children,
                    expanded: is_expanded,
                    dot_color: transparent_color(),
                });
                if has_children && is_expanded {
                    self.walk(node.id, depth + 1, expanded, active_folder, items);
                }
            }
        }
    }
    Walker { children }.walk(0, 0, expanded, active_folder, &mut items);
    items
}

/// "#RRGGBB" → slint 颜色（标签色板只有这一种格式，解析失败退回灰色）。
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
