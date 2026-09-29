//! 网格多选（`docs/05` LIB-08 / `docs/12` GAP-P1-2）：点击语义的纯计算。
//!
//! 规则（docs/05 LIB-08）：普通点击 = 单选；⌘ 点击 = 切换该项；⇧ 点击 = 从锚点选到该项；
//! 「多选模式」开着时普通点击也按切换处理（macOS 上 Slint 1.18 未必投递指针事件的修饰键，
//! 见 `docs/12` R8——多选模式是那条平台限制的兜底路径，工具栏可切换、⌘A 全选、Esc 清空）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashSet;

/// 一次点击后的选择结果（`primary` 是信息面板要展示的那一部）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionUpdate {
    pub selected: HashSet<i64>,
    pub primary: Option<i64>,
    pub anchor: Option<usize>,
}

/// 点击 `clicked_id` 后的新选择。`ids` 是当前视图的顺序（⇧ 范围按它算）。
pub fn apply_click(
    current: &HashSet<i64>,
    ids: &[i64],
    anchor: Option<usize>,
    clicked_id: i64,
    multi_select: bool,
    toggle: bool,
    range: bool,
) -> SelectionUpdate {
    let clicked_index = ids.iter().position(|id| *id == clicked_id);
    // ⇧ 点击：从锚点选到当前位置（替换整个选择集）
    if range && let (Some(anchor), Some(clicked_index)) = (anchor, clicked_index) {
        let (start, end) = if anchor <= clicked_index {
            (anchor, clicked_index)
        } else {
            (clicked_index, anchor)
        };
        let selected: HashSet<i64> = ids[start..=end].iter().copied().collect();
        return SelectionUpdate {
            selected,
            primary: Some(clicked_id),
            anchor: Some(anchor),
        };
    }
    if toggle || multi_select {
        let mut selected = current.clone();
        let now_selected = if selected.contains(&clicked_id) {
            selected.remove(&clicked_id);
            false
        } else {
            selected.insert(clicked_id);
            true
        };
        let primary = if now_selected {
            Some(clicked_id)
        } else {
            // 取消当前项后，面板回退到集合里剩下的最小项；集合空了就没有选中
            selected.iter().copied().min()
        };
        return SelectionUpdate {
            selected,
            primary,
            anchor: clicked_index.or(anchor),
        };
    }
    SelectionUpdate {
        selected: HashSet::from([clicked_id]),
        primary: Some(clicked_id),
        anchor: clicked_index,
    }
}

/// 全选当前视图。
pub fn select_all(ids: &[i64]) -> SelectionUpdate {
    SelectionUpdate {
        selected: ids.iter().copied().collect(),
        primary: ids.first().copied(),
        anchor: (!ids.is_empty()).then_some(0),
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{apply_click, select_all};
    use std::collections::HashSet;

    fn ids() -> Vec<i64> {
        vec![10, 20, 30, 40, 50]
    }

    #[test]
    fn plain_click_replaces_selection() {
        let update = apply_click(
            &HashSet::from([10, 20]),
            &ids(),
            None,
            30,
            false,
            false,
            false,
        );
        assert_eq!(update.selected, HashSet::from([30]));
        assert_eq!(update.primary, Some(30));
        assert_eq!(update.anchor, Some(2));
    }

    #[test]
    fn toggle_click_adds_and_removes() {
        let first = apply_click(&HashSet::from([10]), &ids(), None, 30, false, true, false);
        assert_eq!(first.selected, HashSet::from([10, 30]));
        assert_eq!(first.primary, Some(30));

        let second = apply_click(
            &first.selected,
            &ids(),
            first.anchor,
            30,
            false,
            true,
            false,
        );
        assert_eq!(second.selected, HashSet::from([10]));
        assert_eq!(second.primary, Some(10), "取消后回退到剩下的项");
    }

    #[test]
    fn multi_select_mode_toggles_without_modifier() {
        let update = apply_click(&HashSet::from([10]), &ids(), None, 20, true, false, false);
        assert_eq!(update.selected, HashSet::from([10, 20]));
    }

    #[test]
    fn shift_click_selects_range_from_anchor() {
        let update = apply_click(
            &HashSet::from([20]),
            &ids(),
            Some(1),
            40,
            false,
            false,
            true,
        );
        assert_eq!(update.selected, HashSet::from([20, 30, 40]));
        assert_eq!(update.primary, Some(40));
        assert_eq!(update.anchor, Some(1), "锚点不动，便于连续调整范围");

        let backwards = apply_click(&update.selected, &ids(), Some(1), 10, false, false, true);
        assert_eq!(backwards.selected, HashSet::from([10, 20]));
    }

    #[test]
    fn select_all_covers_view() {
        let update = select_all(&ids());
        assert_eq!(update.selected.len(), 5);
        assert_eq!(update.primary, Some(10));
        assert!(select_all(&[]).selected.is_empty());
    }

    #[test]
    fn unknown_id_keeps_anchor() {
        let update = apply_click(
            &HashSet::from([10]),
            &ids(),
            Some(1),
            999,
            false,
            true,
            false,
        );
        assert!(update.selected.contains(&999));
        assert_eq!(update.anchor, Some(1), "视图里没有的 id 不改锚点");
    }
}
