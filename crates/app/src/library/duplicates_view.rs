//! 「查找重复项」对话框的展示层（LIB-29，GAP-P1-4）：
//! core 的 `DuplicatesReport` + 用户勾选（保留项 / 待删项）→ 扁平化的 Slint 行模型。
//!
//! 数据来源：`comic_library_core::duplicates`。
//! 被谁消费：`src/library/app/duplicates.rs` 的重复项对话框回调。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;

use comic_library_core::{DuplicateGroup, DuplicatesReport};

use crate::DuplicateCopyRow;

/// 一组里「保留哪份 / 删除哪些」的勾选状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSelection {
    pub keep_comic_id: i64,
    pub remove_comic_ids: Vec<i64>,
}

/// 默认勾选：保留建议项（最近打开优先），其余全部标为待删。
pub fn default_selection(group: &DuplicateGroup) -> GroupSelection {
    let keeper = group
        .copies
        .iter()
        .find(|copy| copy.suggested_keeper)
        .or_else(|| group.copies.first());
    let keep_comic_id = keeper.map(|copy| copy.comic_id).unwrap_or(0);
    GroupSelection {
        keep_comic_id,
        remove_comic_ids: group
            .copies
            .iter()
            .filter(|copy| copy.comic_id != keep_comic_id)
            .map(|copy| copy.comic_id)
            .collect(),
    }
}

/// 切换保留项：其它副本全部标为待删（LIB-29 的验收口径）。
pub fn select_keeper(group: &DuplicateGroup, comic_id: i64) -> GroupSelection {
    GroupSelection {
        keep_comic_id: comic_id,
        remove_comic_ids: group
            .copies
            .iter()
            .filter(|copy| copy.comic_id != comic_id)
            .map(|copy| copy.comic_id)
            .collect(),
    }
}

/// 报告 + 勾选 → 扁平行模型；组头（第一行）带组摘要与组级操作所需信息。
pub fn rows(
    report: &DuplicatesReport,
    selections: &HashMap<String, GroupSelection>,
) -> Vec<DuplicateCopyRow> {
    let mut rows = Vec::new();
    for group in &report.groups {
        let selection = selections
            .get(&group.hash)
            .cloned()
            .unwrap_or_else(|| default_selection(group));
        let title = if group.title.trim().is_empty() {
            group.series.clone()
        } else {
            group.title.clone()
        };
        let summary = group_summary(group);
        for (index, copy) in group.copies.iter().enumerate() {
            let mut detail = crate::tr!(
                "{} · {} · {} 页",
                copy.path,
                crate::common::format_bytes(copy.size_bytes),
                copy.num_pages.unwrap_or(0),
            );
            if copy.read {
                detail.push_str(&crate::tr!(" · 已读"));
            }
            if copy.missing {
                detail.push_str(&crate::tr!(" · 缺失"));
            }
            if !group.differences.is_empty() {
                detail.push_str(" · ");
                detail.push_str(&group.differences.join("、"));
            }
            rows.push(DuplicateCopyRow {
                hash: group.hash.clone().into(),
                comic_id: copy.comic_id as i32,
                first: index == 0,
                title: title.clone().into(),
                summary: summary.clone().into(),
                ignored: group.ignored,
                file_name: copy.file_name.clone().into(),
                detail: detail.into(),
                keeper: copy.comic_id == selection.keep_comic_id,
                remove: selection.remove_comic_ids.contains(&copy.comic_id),
            });
        }
    }
    rows
}

/// 组头摘要：副本数 + 可释放空间（按当前勾选重新算）。
pub fn group_summary(group: &DuplicateGroup) -> String {
    let diff = if group.differences.is_empty() {
        String::new()
    } else {
        crate::tr!(" · 差异：{}", group.differences.join("、"))
    };
    let state = if group.ignored {
        crate::tr!(" · 已忽略")
    } else {
        String::new()
    };
    crate::tr!(
        "{} 份副本 · 可释放 {}{}{}",
        group.copies.len(),
        crate::common::format_bytes(group.wasted_bytes),
        diff,
        state,
    )
}

/// 对话框顶部汇总。
pub fn report_summary(report: &DuplicatesReport) -> String {
    if report.groups.is_empty() {
        if report.ignored_group_count > 0 {
            return crate::tr!(
                "没有未忽略的重复组（已忽略 {} 组，可勾选「包含已忽略」查看）。",
                report.ignored_group_count,
            );
        }
        return crate::tr!("没有发现重复项（按内容哈希分组）。").to_string();
    }
    crate::tr!(
        "重复组 {} 个 · 可释放 {}{}",
        report.groups.len(),
        crate::common::format_bytes(report.total_wasted_bytes),
        if report.ignored_group_count > 0 {
            crate::tr!("（另有 {} 组已忽略）", report.ignored_group_count)
        } else {
            String::new()
        },
    )
}

/// 待删副本的合计体积（确认文案里给出预计释放空间）。
pub fn pending_bytes(group: &DuplicateGroup, selection: &GroupSelection) -> i64 {
    group
        .copies
        .iter()
        .filter(|copy| selection.remove_comic_ids.contains(&copy.comic_id))
        .map(|copy| copy.size_bytes)
        .sum()
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use comic_library_core::{DuplicateCopy, DuplicateGroup, DuplicatesReport};

    fn copy(id: i64, keeper: bool, size: i64) -> DuplicateCopy {
        DuplicateCopy {
            comic_id: id,
            file_name: format!("{id}.cbz"),
            path: crate::tr!("目录/{}.cbz", id,),
            size_bytes: size,
            num_pages: Some(7),
            mtime: 0,
            read: false,
            current_page: 0,
            last_time_opened: None,
            missing: false,
            suggested_keeper: keeper,
        }
    }

    fn group(ignored: bool) -> DuplicateGroup {
        DuplicateGroup {
            hash: "hash-1".to_string(),
            comic_info_id: 1,
            title: "标题".to_string(),
            series: "系列".to_string(),
            number: "1".to_string(),
            copies: vec![copy(1, true, 1024), copy(2, false, 2048)],
            wasted_bytes: 2048,
            differences: Vec::new(),
            ignored,
        }
    }

    #[test]
    fn default_selection_keeps_suggested_copy() {
        let selection = default_selection(&group(false));
        assert_eq!(selection.keep_comic_id, 1);
        assert_eq!(selection.remove_comic_ids, vec![2]);
        assert_eq!(pending_bytes(&group(false), &selection), 2048);
    }

    #[test]
    fn select_keeper_moves_the_removal_mark() {
        let selection = select_keeper(&group(false), 2);
        assert_eq!(selection.keep_comic_id, 2);
        assert_eq!(selection.remove_comic_ids, vec![1]);
    }

    #[test]
    fn rows_flatten_groups_and_mark_group_header() {
        let report = DuplicatesReport {
            groups: vec![group(false)],
            total_wasted_bytes: 2048,
            ignored_group_count: 0,
        };
        let rows = rows(&report, &HashMap::new());
        assert_eq!(rows.len(), 2);
        assert!(rows[0].first);
        assert!(!rows[1].first);
        assert!(rows[0].keeper);
        assert!(rows[1].remove);
        assert_eq!(rows[0].summary.as_str(), "2 份副本 · 可释放 2.0 KB");
        assert!(rows[1].detail.as_str().contains("目录/2.cbz"));
    }

    #[test]
    fn summaries_cover_empty_and_ignored() {
        let empty = DuplicatesReport::default();
        assert_eq!(report_summary(&empty), "没有发现重复项（按内容哈希分组）。");
        let only_ignored = DuplicatesReport {
            groups: Vec::new(),
            total_wasted_bytes: 0,
            ignored_group_count: 2,
        };
        assert!(report_summary(&only_ignored).contains("已忽略 2 组"));
        let report = DuplicatesReport {
            groups: vec![group(true)],
            total_wasted_bytes: 2048,
            ignored_group_count: 0,
        };
        assert!(report_summary(&report).contains("重复组 1 个"));
        assert!(group_summary(&group(true)).contains("已忽略"));
    }
}
