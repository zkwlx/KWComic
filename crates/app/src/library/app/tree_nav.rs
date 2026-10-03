//! 目录树键盘导航（`docs/05` LIB-09）：↑↓←→ 的纯逻辑。
//!
//! 数据来源：`comic_library_core` 的目录树（id / parent_id / 是否有子目录）+ 展开集合。
//! 消费方：`library::app::sidebar` 的 `folder_key_nav`（把它翻译成游标移动与展开/折叠）。
//!
//! 与显示层同构：`visible_rows` 的过滤顺序与侧栏模型的行顺序一致（父行在前、展开的子行紧随其后），
//! 这样「键盘游标」和「侧栏高亮」永远指同一行。

#![deny(clippy::unwrap_used, clippy::panic)]

use std::collections::HashMap;
use std::collections::HashSet;

/// 输入：一个目录节点（只需导航用的字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeEntry {
    pub id: i64,
    pub parent_id: i64,
    pub has_children: bool,
}

/// 输出：按显示顺序展开的一行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleRow {
    pub id: i64,
    pub parent_id: i64,
    pub has_children: bool,
    pub depth: usize,
}

/// 方向键动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeNav {
    Up,
    Down,
    Left,
    Right,
}

/// 一步导航的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeStep {
    /// 游标移到该目录（不改变展开状态）。
    Move(i64),
    /// 游标留在原处，只改这个目录的展开状态。
    Toggle { id: i64, expand: bool },
    /// 没有可去的地方（例如顶层按 ←、叶子按 →）。
    Stay,
}

/// 按 `expanded` 展开树，返回显示顺序的可见行。
///
/// 层级从 1 起：侧栏里 `folder:all`（库根）是第 0 层，顶层目录是它的孩子（第 1 层）。
pub fn visible_rows(entries: &[TreeEntry], expanded: &HashSet<i64>) -> Vec<VisibleRow> {
    let mut children: HashMap<i64, Vec<&TreeEntry>> = HashMap::new();
    for entry in entries {
        children.entry(entry.parent_id).or_default().push(entry);
    }
    let mut rows = Vec::new();
    walk(0, 1, &children, expanded, &mut rows);
    rows
}

/// 搜索命中的剪枝树：只保留**含命中漫画**的目录，并保留它们的祖先链。
///
/// `matches` 是「含子目录」的命中数（调用方按目录聚合查询结果）：命中目录的祖先链
/// 也必然 > 0，所以 0 就表示「这棵子树没有命中」，整棵剪掉。
/// 搜索时用它替代 [`visible_rows`]：忽略折叠状态（命中目录再深也要看得见），
/// 侧栏渲染与键盘游标共用同一份行，两者不会错位。
pub fn matched_rows(entries: &[TreeEntry], matches: &HashMap<i64, u32>) -> Vec<VisibleRow> {
    let mut children: HashMap<i64, Vec<&TreeEntry>> = HashMap::new();
    for entry in entries {
        children.entry(entry.parent_id).or_default().push(entry);
    }
    let mut rows = Vec::new();
    walk_matched(0, 1, &children, matches, &mut rows);
    rows
}

fn walk_matched(
    parent: i64,
    depth: usize,
    children: &HashMap<i64, Vec<&TreeEntry>>,
    matches: &HashMap<i64, u32>,
    rows: &mut Vec<VisibleRow>,
) {
    let Some(list) = children.get(&parent) else {
        return;
    };
    for entry in list {
        if matches.get(&entry.id).copied().unwrap_or(0) == 0 {
            continue;
        }
        // 剪枝后的「有没有子行」= 有没有命中的子目录（决定缩进参考线与键盘 →/← 的行为）
        let has_visible_children = children.get(&entry.id).is_some_and(|children| {
            children
                .iter()
                .any(|child| matches.get(&child.id).copied().unwrap_or(0) > 0)
        });
        rows.push(VisibleRow {
            id: entry.id,
            parent_id: entry.parent_id,
            has_children: has_visible_children,
            depth,
        });
        if has_visible_children {
            walk_matched(entry.id, depth + 1, children, matches, rows);
        }
    }
}

fn walk(
    parent: i64,
    depth: usize,
    children: &HashMap<i64, Vec<&TreeEntry>>,
    expanded: &HashSet<i64>,
    rows: &mut Vec<VisibleRow>,
) {
    let Some(list) = children.get(&parent) else {
        return;
    };
    for entry in list {
        rows.push(VisibleRow {
            id: entry.id,
            parent_id: entry.parent_id,
            has_children: entry.has_children,
            depth,
        });
        if entry.has_children && expanded.contains(&entry.id) {
            walk(entry.id, depth + 1, children, expanded, rows);
        }
    }
}

/// 在可见行上执行一步键盘导航。
///
/// - ↑↓ 在可见行之间移动（不越界）；
/// - → 折叠状态下的父节点先展开，已展开则进入第一个子节点；
/// - ← 展开中的父节点先折叠，否则回到父节点；
/// - 没有游标时，任意方向都落到第一行（从树外进入键盘导航）。
pub fn compute_step(rows: &[VisibleRow], cursor: Option<i64>, nav: TreeNav) -> TreeStep {
    let Some(first) = rows.first() else {
        return TreeStep::Stay;
    };
    let Some(cursor) = cursor.and_then(|id| rows.iter().position(|row| row.id == id)) else {
        return TreeStep::Move(first.id);
    };
    let row = rows[cursor];
    match nav {
        TreeNav::Up => match cursor.checked_sub(1).and_then(|index| rows.get(index)) {
            Some(previous) => TreeStep::Move(previous.id),
            None => TreeStep::Stay,
        },
        TreeNav::Down => match rows.get(cursor + 1) {
            Some(next) => TreeStep::Move(next.id),
            None => TreeStep::Stay,
        },
        TreeNav::Right => {
            if !row.has_children {
                TreeStep::Stay
            } else if !expanded_here(rows, cursor) {
                // 折叠状态由调用方从 `expanded` 集合判定；这里用「下一行是不是子节点」推断：
                // 已展开的父节点后面紧跟着它的第一个子节点。
                TreeStep::Toggle {
                    id: row.id,
                    expand: true,
                }
            } else {
                match rows.get(cursor + 1) {
                    Some(child) => TreeStep::Move(child.id),
                    None => TreeStep::Stay,
                }
            }
        }
        TreeNav::Left => {
            if row.has_children && expanded_here(rows, cursor) {
                TreeStep::Toggle {
                    id: row.id,
                    expand: false,
                }
            } else if let Some(parent) = rows
                .iter()
                .take(cursor)
                .rev()
                .find(|candidate| candidate.id == row.parent_id)
            {
                TreeStep::Move(parent.id)
            } else {
                TreeStep::Stay
            }
        }
    }
}

/// 这一行是否处于展开状态：已展开的父节点后面紧跟一个深度更大的子节点。
fn expanded_here(rows: &[VisibleRow], index: usize) -> bool {
    rows.get(index + 1)
        .is_some_and(|next| next.depth > rows[index].depth)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 两层树：a(1) → a1(2) → a1x(3)；b(4)（顶层目录的 parent_id 都是库根 0）。
    fn entries() -> Vec<TreeEntry> {
        vec![
            TreeEntry {
                id: 1,
                parent_id: 0,
                has_children: true,
            },
            TreeEntry {
                id: 2,
                parent_id: 1,
                has_children: true,
            },
            TreeEntry {
                id: 3,
                parent_id: 2,
                has_children: false,
            },
            TreeEntry {
                id: 4,
                parent_id: 0,
                has_children: false,
            },
        ]
    }

    fn expanded(ids: &[i64]) -> HashSet<i64> {
        ids.iter().copied().collect()
    }

    /// 侧栏实际用的行：库根伪行（`folder:all`）+ 展开后的目录行。
    fn tree_rows(expanded_ids: &[i64]) -> Vec<VisibleRow> {
        let mut rows = vec![VisibleRow {
            id: 0,
            parent_id: -1,
            has_children: false,
            depth: 0,
        }];
        rows.extend(visible_rows(&entries(), &expanded(expanded_ids)));
        rows
    }

    #[test]
    fn visible_rows_follow_expanded_state() {
        let rows = visible_rows(&entries(), &expanded(&[]));
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![1, 4],
            "只有顶层目录可见"
        );
        let rows = visible_rows(&entries(), &expanded(&[1, 2]));
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![1, 2, 3, 4],
            "展开后子行紧跟父行"
        );
        assert_eq!(rows[0].depth, 1, "顶层目录是库根的孩子");
        assert_eq!(rows[2].depth, 3, "第 3 级目录（侧栏里第 3 层缩进）");
    }

    #[test]
    fn up_down_move_within_visible_rows() {
        let rows = tree_rows(&[1, 2]);
        assert_eq!(
            compute_step(&rows, Some(0), TreeNav::Down),
            TreeStep::Move(1)
        );
        assert_eq!(
            compute_step(&rows, Some(3), TreeNav::Down),
            TreeStep::Move(4)
        );
        assert_eq!(compute_step(&rows, Some(4), TreeNav::Down), TreeStep::Stay);
        assert_eq!(compute_step(&rows, Some(0), TreeNav::Up), TreeStep::Stay);
        assert_eq!(compute_step(&rows, Some(4), TreeNav::Up), TreeStep::Move(3));
        assert_eq!(
            compute_step(&rows, None, TreeNav::Down),
            TreeStep::Move(0),
            "没有游标时落第一行"
        );
    }

    #[test]
    fn left_collapses_then_walks_to_parent() {
        let rows = tree_rows(&[1, 2]);
        // 展开中的 a1：先折叠
        assert_eq!(
            compute_step(&rows, Some(2), TreeNav::Left),
            TreeStep::Toggle {
                id: 2,
                expand: false
            }
        );
        // 折叠 a1 后：回到父节点 a
        let collapsed = tree_rows(&[1]);
        assert_eq!(
            compute_step(&collapsed, Some(2), TreeNav::Left),
            TreeStep::Move(1)
        );
        // 没有展开的顶层节点 a：回到「全部目录」（库根伪行）
        let all_collapsed = tree_rows(&[]);
        assert_eq!(
            compute_step(&all_collapsed, Some(1), TreeNav::Left),
            TreeStep::Move(0)
        );
        assert_eq!(
            compute_step(&all_collapsed, Some(0), TreeNav::Left),
            TreeStep::Stay
        );
    }

    #[test]
    fn right_expands_then_enters_first_child() {
        let collapsed = tree_rows(&[]);
        assert_eq!(
            compute_step(&collapsed, Some(1), TreeNav::Right),
            TreeStep::Toggle {
                id: 1,
                expand: true
            }
        );
        let rows = tree_rows(&[1, 2]);
        assert_eq!(
            compute_step(&rows, Some(1), TreeNav::Right),
            TreeStep::Move(2)
        );
        assert_eq!(
            compute_step(&rows, Some(3), TreeNav::Right),
            TreeStep::Stay,
            "叶子节点按 → 不动"
        );
    }

    #[test]
    fn handles_ten_thousand_nodes_in_linear_time() {
        // LIB-09 的规模要求：10,000 个目录（100 个顶层 × 100 个子目录）全部展开后，可见行计算保持 O(n)，
        // 键盘在首 / 尾之间移动也不越界（侧栏 ListView 只实例化可视行，靠这个顺序保证游标正确）。
        let mut entries = Vec::new();
        let mut id = 1i64;
        for _ in 0..100 {
            let parent_id = id;
            entries.push(TreeEntry {
                id: parent_id,
                parent_id: 0,
                has_children: true,
            });
            id += 1;
            for _ in 0..99 {
                entries.push(TreeEntry {
                    id,
                    parent_id,
                    has_children: false,
                });
                id += 1;
            }
        }
        assert_eq!(entries.len(), 10_000, "100 个顶层 × 100 个子目录");
        let expanded: HashSet<i64> = entries.iter().map(|entry| entry.id).collect();
        let mut rows = vec![VisibleRow {
            id: 0,
            parent_id: -1,
            has_children: false,
            depth: 0,
        }];
        rows.extend(visible_rows(&entries, &expanded));
        assert_eq!(rows.len(), 10_001, "全部展开后每行都在（含库根伪行）");
        assert_eq!(
            compute_step(&rows, Some(0), TreeNav::Down),
            TreeStep::Move(1)
        );
        let last = rows.last().map(|row| row.id).unwrap_or(0);
        let second_last = rows.get(rows.len() - 2).map(|row| row.id).unwrap_or(0);
        assert_eq!(
            compute_step(&rows, Some(last), TreeNav::Down),
            TreeStep::Stay
        );
        assert_eq!(
            compute_step(&rows, Some(last), TreeNav::Up),
            TreeStep::Move(second_last)
        );
    }

    /// 搜索剪枝：只留命中目录 + 祖先链，忽略折叠状态；深度与原始层级一致。
    #[test]
    fn matched_rows_keep_hits_and_ancestors() {
        let entries = entries();
        // 祖先 1 / 2 的「含子目录命中数」也 > 0（调用方聚合的就是这种总数）
        let matches = HashMap::from([(1, 2), (2, 2), (3, 2), (4, 1)]);
        let rows = matched_rows(&entries, &matches);
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![1, 2, 3, 4],
            "命中 3 与 4 时，1 / 2 作为祖先链保留"
        );
        assert_eq!(
            rows.iter().map(|row| row.depth).collect::<Vec<_>>(),
            vec![1, 2, 3, 1],
            "深度按原始层级算，缩进参考线不会错位"
        );
        assert!(rows[0].has_children && rows[1].has_children && !rows[2].has_children);

        let only_deep = matched_rows(&entries, &HashMap::from([(1, 1), (2, 1), (3, 1)]));
        assert_eq!(
            only_deep.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![1, 2, 3],
            "折叠状态被忽略：深层命中也能看到"
        );
        assert!(
            matched_rows(&entries, &HashMap::new()).is_empty(),
            "没有命中时不显示任何目录行"
        );
    }
}
