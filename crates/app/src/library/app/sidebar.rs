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

use super::sidebar_tree::ALL_FOLDERS_ID;
use super::tree_nav::*;
use super::*;

/// 侧栏行的类型（与 `ui/types.slint` 的 `SidebarItem.kind` 对齐）。
pub(super) const KIND_VIEW: i32 = 0;
pub(super) const KIND_LABEL: i32 = 1;
pub(super) const KIND_FOLDER: i32 = 2;
pub(super) const KIND_SECTION: i32 = 3;
pub(super) const KIND_LIST: i32 = 4;
/// 智能列表（保存的搜索；渲染与普通行一致，只是 key 前缀不同）。
pub(super) const KIND_SMART: i32 = 5;
/// 系列（docs/17 #2；同普通行渲染）。
pub(super) const KIND_SERIES: i32 = 6;
/// 目录树每层的缩进（与 `sidebar.slint` 的参考线间距一致）。
const INDENT_STEP: f32 = 14.0;

/// 面包屑首项在「显示根」下的特殊 key（`docs/12` R12）：点它 = 退出子树、恢复完整目录树，
/// 不是切到「全部目录」视图（`select_item` 里拦下来）。
pub(super) const TREE_ROOT_CLEAR_KEY: &str = "tree-root:clear";

/// 显示用的目录树（`docs/12` R12「设为根」）：设了显示根时只留它的子树，
/// 并把根的**直接子目录**当成顶层（`parent_id` 归 0），深度 / 缩进与全库视图一致。
///
/// 根目录已被外部删掉时退回完整树（免得侧栏整段空掉）。
pub(super) fn display_folders(inner: &Arc<Inner>, folders: &[FolderNode]) -> Vec<FolderNode> {
    let Some(root_path) = inner.tree_root.lock().ok().and_then(|root| root.clone()) else {
        return folders.to_vec();
    };
    let Some(root_id) = folders
        .iter()
        .find(|folder| folder.path == root_path)
        .map(|folder| folder.id)
    else {
        return folders.to_vec();
    };
    folders
        .iter()
        .filter(|folder| {
            folder.id != root_id
                && comic_library_core::path_in_subtree(&folder.path, Some(&root_path))
        })
        .map(|folder| FolderNode {
            parent_id: if folder.parent_id == root_id {
                0
            } else {
                folder.parent_id
            },
            ..folder.clone()
        })
        .collect()
}

/// 侧栏统一行模型（分区标题 / 默认列表 / 标签 / 阅读列表 / 目录树）——只读内存缓存，UI 线程直接重建。
pub(super) fn push_sidebar(ui: &AppWindow, inner: &Arc<Inner>) {
    let rows = build_sidebar_rows(inner);
    sync_sidebar_model(ui, rows);
    push_view_header(ui, inner);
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
    // 搜索默认全库：关键词生效且用户还没在搜索里选过范围时，忽略当前目录 / 列表范围。
    // 此时左栏不点亮任何「视图」行，目录区只列命中目录，由「全部目录」行代表全库范围。
    let library_wide_search = !query.keyword.is_empty() && !query.search_scope_set;
    let active_key = if library_wide_search {
        String::new()
    } else {
        query.view_key.clone()
    };
    let search_active = !query.keyword.is_empty();
    let folder_view = active_key.starts_with("folder:");
    let active_folder = if folder_view { query.folder_id } else { None };
    let all_folders_active = library_wide_search || active_key == "folder:all";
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

    // 智能列表分区（保存的搜索；点击 = 把查询填进搜索框）
    let smart_lists = inner
        .smart_lists
        .lock()
        .map(|lists| lists.clone())
        .unwrap_or_default();
    if !smart_lists.is_empty() {
        rows.push(section_row(crate::tr!("智能列表")));
    }
    for smart in &smart_lists {
        let key = format!("smart:{}", smart.name);
        rows.push(sidebar_item(
            KIND_SMART,
            &key,
            &smart.name,
            0,
            active_key == key,
        ));
    }

    // 系列分区（docs/17 #2）：点一个系列 = 按 series:"<名字>" 过滤网格
    let series = inner
        .series
        .lock()
        .map(|series| series.clone())
        .unwrap_or_default();
    if !series.is_empty() {
        rows.push(section_row(crate::tr!("系列")));
    }
    for item in &series {
        let key = format!("series:{}", item.name);
        let mut row = sidebar_item(
            KIND_SERIES,
            &key,
            &item.name,
            item.volumes,
            active_key == key,
        );
        // 缺卷提示（docs/17 #2）：ComicInfo `Count` 比库里卷数多时，角标改成「缺 N」
        if item.missing > 0 {
            row.count_text = SharedString::from(crate::tr!("缺 {}", item.missing));
        }
        rows.push(row);
    }

    let folders = inner
        .folders
        .lock()
        .map(|folders| folders.clone())
        .unwrap_or_default();
    let folders = display_folders(inner, &folders);
    let expanded = inner
        .expanded
        .lock()
        .map(|expanded| expanded.clone())
        .unwrap_or_default();
    let (visible_folders, match_totals) =
        visible_folder_rows(inner, &folders, &expanded, search_active);
    if search_active {
        rows.push(section_row(crate::tr!(
            "匹配的目录（{}）",
            visible_folders.len()
        )));
    } else {
        rows.push(section_row(crate::tr!("目录")));
    }
    if folders.is_empty() {
        rows.push(empty_row(crate::tr!("（还没有目录）")));
    } else if search_active && visible_folders.is_empty() {
        rows.push(empty_row(crate::tr!("（没有匹配的目录）")));
    } else {
        rows.extend(folder_rows(FolderRowsInput {
            nodes: &folders,
            visible: &visible_folders,
            expanded: &expanded,
            matched: search_active.then_some(&match_totals),
            active_folder,
            all_folders_active,
            match_total: search_active.then(|| total_matches(inner)),
            cursor: cursor.as_deref(),
        }));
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

/// 目录行的尾部文字：`N 部`，有大小再跟 ` · 1.2 GB`。
///
/// 用户 2026-10-11：「510 B 2」这种裸数字加大小容易混淆（看不出 2 是什么）——
/// 统一成「2 部 · 510 B」；搜索态只给命中数（大小是整目录口径，和命中数不是一回事）。
fn folder_meta_text(count: u32, size_bytes: u64) -> String {
    if count == 0 {
        return String::new();
    }
    let count_text = crate::tr!("{} 部", count);
    if size_bytes == 0 {
        count_text
    } else {
        format!(
            "{count_text} · {}",
            crate::common::format_bytes(size_bytes as i64)
        )
    }
}

/// 目录区的可见行（搜索 = 命中剪枝、忽略折叠；否则按展开状态），以及搜索时的目录命中数。
///
/// 侧栏渲染与键盘游标共用这一份结果，保证两者永远指同一批行。
pub(super) fn visible_folder_rows(
    inner: &Arc<Inner>,
    folders: &[FolderNode],
    expanded: &HashSet<i64>,
    search_active: bool,
) -> (Vec<VisibleRow>, HashMap<i64, u32>) {
    // 一次遍历建索引：10,000 个目录时不能在每个节点上再线性扫一遍（O(n²)）
    let parents: HashSet<i64> = folders.iter().map(|node| node.parent_id).collect();
    let entries: Vec<TreeEntry> = folders
        .iter()
        .map(|node| TreeEntry {
            id: node.id,
            parent_id: node.parent_id,
            has_children: parents.contains(&node.id),
        })
        .collect();
    if search_active {
        let totals = folder_match_totals(inner, folders);
        (matched_rows(&entries, &totals), totals)
    } else {
        (
            crate::library::app::tree_nav::visible_rows(&entries, expanded),
            HashMap::new(),
        )
    }
}

/// 当前查询结果里每个目录的命中数（含子目录）：键 = 目录 id。
///
/// 命中数从 `inner.results`（当前网格结果）聚合——与网格显示的是同一批漫画，
/// 所以「目录计数」和「网格条数」不会互相矛盾。
fn folder_match_totals(inner: &Arc<Inner>, folders: &[FolderNode]) -> HashMap<i64, u32> {
    let results = inner
        .results
        .lock()
        .map(|rows| rows.clone())
        .unwrap_or_default();
    let by_path: HashMap<&str, i64> = folders
        .iter()
        .map(|folder| (folder.path.as_str(), folder.id))
        .collect();
    let by_id: HashMap<i64, &FolderNode> =
        folders.iter().map(|folder| (folder.id, folder)).collect();
    let mut totals: HashMap<i64, u32> = HashMap::new();
    for row in &results {
        // comic.path 是「相对库根、含文件名」的路径；逐级向上给祖先目录累加（含子目录计数）
        let mut path = parent_dir(&row.path);
        while !path.is_empty() {
            let Some(id) = by_path.get(path).copied() else {
                break;
            };
            *totals.entry(id).or_default() += 1;
            let Some(node) = by_id.get(&id) else {
                break;
            };
            path = parent_dir(&node.path);
        }
    }
    totals
}

/// 相对路径的父目录（`a/b.cbz` → `a`，`b.cbz` → `""`）。
fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("")
}

/// 当前网格结果条数（「全部目录」行与「匹配的目录」标题的计数）。
fn total_matches(inner: &Arc<Inner>) -> u32 {
    inner
        .results
        .lock()
        .map(|rows| rows.len() as u32)
        .unwrap_or(0)
}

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

/// 扁平化目录树（顺序与 [`VisibleRow`] 一致），返回带缩进与游标标记的行。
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

/// 视图标题 / 面包屑（LIB-09）：当前目录的路径分段 + 目录计数；非目录视图清空面包屑。
///
/// 搜索态（关键词非空）：
/// - 全库搜索（还没在搜索里点过范围）→ 标题「搜索「关键词」」、无面包屑（左栏「全部目录」行点亮）；
/// - 收窄到某个目录 → 面包屑照常，计数改成「N 部匹配」。
fn push_view_header(ui: &AppWindow, inner: &Arc<Inner>) {
    let query = inner
        .query
        .lock()
        .map(|query| query.clone())
        .unwrap_or_default();
    let searching = !query.keyword.is_empty();
    let library_wide_search = searching && !query.search_scope_set;
    if library_wide_search {
        ui.set_view_title(SharedString::from(crate::tr!("搜索「{}」", query.keyword)));
        ui.set_folder_crumbs(ModelRc::new(VecModel::from(Vec::<CrumbItem>::new())));
        ui.set_folder_meta(SharedString::default());
        return;
    }
    ui.set_view_title(SharedString::from(query.view_title.clone()));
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
    // 「显示根」（docs/12 R12）下：根之上的层级不显示，首项变成「← 返回全部目录」
    let tree_root = inner.tree_root.lock().ok().and_then(|root| root.clone());
    let mut crumbs = vec![CrumbItem {
        label: SharedString::from(if tree_root.is_some() {
            crate::tr!("← 返回全部目录")
        } else {
            crate::tr!("全部目录")
        }),
        key: SharedString::from(if tree_root.is_some() {
            TREE_ROOT_CLEAR_KEY
        } else {
            "folder:all"
        }),
        current: false,
    }];
    let root_segments = tree_root
        .as_deref()
        .map(|root| root.split('/').filter(|part| !part.is_empty()).count())
        .unwrap_or(0);
    let mut prefix = tree_root.clone().unwrap_or_default();
    let segments: Vec<&str> = node
        .path
        .split('/')
        .filter(|part| !part.is_empty())
        .skip(root_segments)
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
    ui.set_folder_meta(SharedString::from(if searching {
        crate::tr!("{} 部匹配", total_matches(inner))
    } else {
        crate::tr!(
            "{} 部 · {} 个子目录",
            node.total_comic_count,
            node.folder_count,
        )
    }));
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
