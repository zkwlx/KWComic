//! 「重复文件管理」对话框的展示层（LIB-29，GAP-P1-4）：
//! core 的 `DuplicatesReport` + 用户勾选（保留项 / 待删项）→ 扁平化的 Slint 行模型。
//!
//! 一行 = 组头（`first`，标题 + 摘要 + 组级操作）或一份副本（保留/删除 + 文件、目录、
//! 入库/修改时间、大小页数）。用户 2026-10-03 要求「一眼看到哪些文件重复、在哪些目录、
//! 谁新谁旧」，所以这里把 core 的 `added_at` / `mtime` / `path` 拆成独立字段，而不是塞进
//! 一行 detail 字符串。
//!
//! 数据来源：`comic_library_core::duplicates`。
//! 被谁消费：`src/library/app/duplicates.rs` 的重复文件管理对话框回调。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeSet, HashMap};

use comic_library_core::{DuplicateGroup, DuplicatesReport};

use crate::DuplicateCopyRow;

/// 一组里勾选「删除」的副本集合；没勾的自动保留（每组至少留一份，由 `rows` 标出
/// `last_keep`、由 `app::duplicates` 的开关逻辑兜底）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupSelection {
    pub remove_comic_ids: Vec<i64>,
}

/// 默认勾选：保留建议项（最近打开优先），其余全部标为待删；已忽略的组一律不勾。
pub fn default_selection(group: &DuplicateGroup) -> GroupSelection {
    if group.ignored {
        return GroupSelection::default();
    }
    selection_keeping(group, suggested_keeper(group))
}

/// 只保留 `keeper`，其余全部标为待删。
pub fn selection_keeping(group: &DuplicateGroup, keeper: Option<i64>) -> GroupSelection {
    let Some(keeper) = keeper else {
        return GroupSelection::default();
    };
    GroupSelection {
        remove_comic_ids: group
            .copies
            .iter()
            .filter(|copy| copy.comic_id != keeper)
            .map(|copy| copy.comic_id)
            .collect(),
    }
}

/// core 的建议保留项（最近打开优先、其次路径最短）；没有建议就退回第一份。
pub fn suggested_keeper(group: &DuplicateGroup) -> Option<i64> {
    group
        .copies
        .iter()
        .find(|copy| copy.suggested_keeper)
        .or_else(|| group.copies.first())
        .map(|copy| copy.comic_id)
}

/// 按入库时间保留**最新**的一份（时间全相同就退回建议项）。
pub fn keeper_newest(group: &DuplicateGroup) -> Option<i64> {
    let times: BTreeSet<i64> = group.copies.iter().map(|copy| copy.added_at).collect();
    if times.len() <= 1 {
        return suggested_keeper(group);
    }
    group
        .copies
        .iter()
        .max_by_key(|copy| (copy.added_at, std::cmp::Reverse(copy.comic_id)))
        .map(|copy| copy.comic_id)
}

/// 按入库时间保留**最旧**的一份（时间全相同就退回建议项）。
pub fn keeper_oldest(group: &DuplicateGroup) -> Option<i64> {
    let times: BTreeSet<i64> = group.copies.iter().map(|copy| copy.added_at).collect();
    if times.len() <= 1 {
        return suggested_keeper(group);
    }
    group
        .copies
        .iter()
        .min_by_key(|copy| (copy.added_at, copy.comic_id))
        .map(|copy| copy.comic_id)
}

/// 报告 + 勾选 → 扁平行模型；组头（第一行）带组摘要与组级操作所需信息。
///
/// `now_unix` 由调用方注入（相对时间文案用，见 AGENTS.md：时间要可注入）。
pub fn rows(
    report: &DuplicatesReport,
    selections: &HashMap<String, GroupSelection>,
    now_unix: i64,
) -> Vec<DuplicateCopyRow> {
    let mut rows = Vec::new();
    for group in &report.groups {
        let selection = selections
            .get(&group.hash)
            .cloned()
            .unwrap_or_else(|| default_selection(group));
        let title = group_title(group);
        let summary = group_summary(group);
        let difference = group.differences.join("、");
        let remove_count = group
            .copies
            .iter()
            .filter(|copy| selection.remove_comic_ids.contains(&copy.comic_id))
            .count() as i32;
        let keep_count = group.copies.len() as i32 - remove_count;
        let (newest_id, oldest_id) = newest_oldest_added(group);
        // 组头单独一行（`first`），随后每份副本各一行——组头不再兼任第一份副本，
        // 否则那一份的保留/删除勾选与文件信息在界面上就没有位置（2026-10-03 重做时踩过）。
        rows.push(DuplicateCopyRow {
            hash: group.hash.clone().into(),
            comic_id: 0,
            first: true,
            title: title.clone().into(),
            summary: summary.clone().into(),
            difference: difference.clone().into(),
            ignored: group.ignored,
            remove_count,
            keep_count,
            file_name: Default::default(),
            folder: Default::default(),
            size_text: Default::default(),
            pages_text: Default::default(),
            added_text: Default::default(),
            mtime_text: Default::default(),
            newest: false,
            oldest: false,
            remove: false,
            last_keep: false,
            suggested: false,
            read: false,
            cover: Default::default(),
        });
        for copy in &group.copies {
            let remove = selection.remove_comic_ids.contains(&copy.comic_id);
            // 「每组至少留一份」：组内只剩这一份没勾选时，它就是保护位（勾选框禁用 + 提示）。
            let last_keep = keep_count == 1 && !remove;
            rows.push(DuplicateCopyRow {
                hash: group.hash.clone().into(),
                comic_id: copy.comic_id as i32,
                first: false,
                title: title.clone().into(),
                summary: summary.clone().into(),
                difference: difference.clone().into(),
                ignored: group.ignored,
                remove_count,
                keep_count,
                file_name: copy.file_name.clone().into(),
                folder: folder_text(&copy.path).into(),
                size_text: crate::common::format_bytes(copy.size_bytes).into(),
                pages_text: match copy.num_pages {
                    Some(0) | None => "—".to_string().into(),
                    Some(pages) => crate::tr!("{} 页", pages).into(),
                },
                added_text: time_text(copy.added_at, now_unix).into(),
                mtime_text: time_text(copy.mtime, now_unix).into(),
                newest: Some(copy.comic_id) == newest_id,
                oldest: Some(copy.comic_id) == oldest_id,
                remove,
                last_keep,
                suggested: copy.suggested_keeper,
                read: copy.read,
                cover: Default::default(),
            });
        }
    }
    rows
}

/// 只同步勾选相关字段，保持行数量、顺序和封面等其它字段不变。
///
/// 用户在窗口里逐个勾选时，整表重建会让 ListView 重置滚动位置；这里返回 true 表示
/// 至少一行变化，调用方应通过 `VecModel::set_row_data` 原位更新，而不是替换模型。
pub fn sync_selection_rows(
    rows: &mut [DuplicateCopyRow],
    report: &DuplicatesReport,
    selections: &HashMap<String, GroupSelection>,
) -> bool {
    let groups: HashMap<&str, &DuplicateGroup> = report
        .groups
        .iter()
        .map(|group| (group.hash.as_str(), group))
        .collect();
    let mut changed = false;
    for row in rows {
        let hash = row.hash.to_string();
        let Some(group) = groups.get(hash.as_str()) else {
            continue;
        };
        let selection = selections
            .get(&hash)
            .cloned()
            .unwrap_or_else(|| default_selection(group));
        let remove_count = group
            .copies
            .iter()
            .filter(|copy| selection.remove_comic_ids.contains(&copy.comic_id))
            .count() as i32;
        let keep_count = group.copies.len() as i32 - remove_count;
        if row.first {
            if row.remove_count != remove_count || row.keep_count != keep_count {
                row.remove_count = remove_count;
                row.keep_count = keep_count;
                changed = true;
            }
            continue;
        }
        let Some(copy) = group
            .copies
            .iter()
            .find(|copy| copy.comic_id as i32 == row.comic_id)
        else {
            continue;
        };
        let remove = selection.remove_comic_ids.contains(&copy.comic_id);
        let last_keep = keep_count == 1 && !remove;
        if row.remove != remove || row.last_keep != last_keep {
            row.remove = remove;
            row.last_keep = last_keep;
            changed = true;
        }
    }
    changed
}

/// 组标题：标题优先，空则用系列 + 期号。
fn group_title(group: &DuplicateGroup) -> String {
    if !group.title.trim().is_empty() {
        return group.title.clone();
    }
    match (group.series.trim(), group.number.trim()) {
        ("", "") => crate::tr!("（无标题）").to_string(),
        (series, "") => series.to_string(),
        ("", number) => number.to_string(),
        (series, number) => crate::tr!("{} 第{}期", series, number),
    }
}

/// 组头摘要：副本数 + 可释放空间（按建议保留项算，diff 状态见 `group.differences`）。
pub fn group_summary(group: &DuplicateGroup) -> String {
    crate::tr!(
        "{} 份副本 · 可释放 {}{}",
        group.copies.len(),
        crate::common::format_bytes(group.wasted_bytes),
        if group.ignored {
            crate::tr!(" · 已忽略")
        } else {
            String::new()
        },
    )
}

/// 对话框顶部汇总：组数 / 副本数 / 可释放 + 当前勾选（用户随时看得到影响面）。
pub fn report_summary(
    report: &DuplicatesReport,
    selections: &HashMap<String, GroupSelection>,
) -> String {
    if report.groups.is_empty() {
        if report.ignored_group_count > 0 {
            return crate::tr!(
                "没有未忽略的重复组（已忽略 {} 组，可勾选「包含已忽略」查看）。",
                report.ignored_group_count,
            );
        }
        return crate::tr!("没有发现重复文件（按内容哈希分组）。").to_string();
    }
    let copies: usize = report.groups.iter().map(|group| group.copies.len()).sum();
    let (pending_count, pending_bytes) = pending_totals(report, selections);
    let pending = if pending_count > 0 {
        crate::tr!(
            " · 已勾选 {} 份待删（{}）",
            pending_count,
            crate::common::format_bytes(pending_bytes),
        )
    } else {
        String::new()
    };
    crate::tr!(
        "重复组 {} 个 · {} 份副本 · 可释放 {}{}{}",
        report.groups.len(),
        copies,
        crate::common::format_bytes(report.total_wasted_bytes),
        if report.ignored_group_count > 0 {
            crate::tr!("（另有 {} 组已忽略）", report.ignored_group_count)
        } else {
            String::new()
        },
        pending,
    )
}

/// 当前勾选下「待删份数 / 可释放字节」（顶部汇总与底部操作条用）。
pub fn pending_totals(
    report: &DuplicatesReport,
    selections: &HashMap<String, GroupSelection>,
) -> (usize, i64) {
    let mut count = 0usize;
    let mut bytes = 0i64;
    for group in &report.groups {
        let selection = selections
            .get(&group.hash)
            .cloned()
            .unwrap_or_else(|| default_selection(group));
        for copy in group
            .copies
            .iter()
            .filter(|copy| selection.remove_comic_ids.contains(&copy.comic_id))
        {
            count += 1;
            bytes += copy.size_bytes;
        }
    }
    (count, bytes)
}

/// 一组的删除执行口径：保留 = 第一份没勾选的副本（至少留一份）；没有勾选返回 `None`。
///
/// 勾选只来自界面（勾上 = 删除），这里再兜一次底，防止把整组都交给 `delete_duplicate_copies`。
pub fn group_delete_plan(
    group: &DuplicateGroup,
    selection: &GroupSelection,
) -> Option<(i64, Vec<i64>)> {
    let removes: Vec<i64> = group
        .copies
        .iter()
        .filter(|copy| selection.remove_comic_ids.contains(&copy.comic_id))
        .map(|copy| copy.comic_id)
        .collect();
    if removes.is_empty() {
        return None;
    }
    let keep = group
        .copies
        .iter()
        .map(|copy| copy.comic_id)
        .find(|id| !removes.contains(id))?;
    Some((keep, removes))
}

/// 待删副本的合计体积（单组确认文案里给出预计释放空间）。
pub fn pending_bytes(group: &DuplicateGroup, selection: &GroupSelection) -> i64 {
    group
        .copies
        .iter()
        .filter(|copy| selection.remove_comic_ids.contains(&copy.comic_id))
        .map(|copy| copy.size_bytes)
        .sum()
}

/// 组内「最新 / 最旧入库」的 comic id；入库时间完全相同（同一次扫描）时两个都不标，
/// 避免给用户一个假的"新旧"结论。
fn newest_oldest_added(group: &DuplicateGroup) -> (Option<i64>, Option<i64>) {
    let times: BTreeSet<i64> = group.copies.iter().map(|copy| copy.added_at).collect();
    if times.len() <= 1 {
        return (None, None);
    }
    let newest = group
        .copies
        .iter()
        .max_by_key(|copy| (copy.added_at, std::cmp::Reverse(copy.comic_id)));
    let oldest = group
        .copies
        .iter()
        .min_by_key(|copy| (copy.added_at, copy.comic_id));
    (
        newest.map(|copy| copy.comic_id),
        oldest.map(|copy| copy.comic_id),
    )
}

/// 相对路径 → 所在目录的相对路径（`系列/卷一/a.cbz` → `系列/卷一`；库根 → 空串）。
fn folder_of(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(folder, _)| folder)
        .unwrap_or("")
}

/// 目录展示文案：库根给一个明确的词，不显示空串。
fn folder_text(path: &str) -> String {
    let folder = folder_of(path);
    if folder.is_empty() {
        crate::tr!("库根").to_string()
    } else {
        folder.to_string()
    }
}

/// 时间展示：`2026-09-12（3 天前）`——绝对日期便于比较，相对时间便于一眼看新旧。
fn time_text(unix_seconds: i64, now_unix: i64) -> String {
    if unix_seconds <= 0 {
        return "—".to_string();
    }
    crate::tr!(
        "{}（{}）",
        crate::common::format_date(unix_seconds),
        relative_text(unix_seconds, now_unix),
    )
}

/// 相对时间（天粒度）：今天 / 昨天 / N 天前 / N 个月前 / N 年前。
fn relative_text(unix_seconds: i64, now_unix: i64) -> String {
    let days = now_unix.saturating_sub(unix_seconds).max(0) / 86_400;
    match days {
        0 => crate::tr!("今天").to_string(),
        1 => crate::tr!("昨天").to_string(),
        2..=30 => crate::tr!("{} 天前", days),
        31..=364 => crate::tr!("{} 个月前", days / 30),
        _ => crate::tr!("{} 年前", days / 365),
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use comic_library_core::{DuplicateCopy, DuplicateGroup, DuplicatesReport};

    const DAY: i64 = 86_400;
    /// 测试基准时间（2026-01-31 UTC）。
    const NOW: i64 = 1_769_817_600;

    fn copy(id: i64, keeper: bool, size: i64) -> DuplicateCopy {
        DuplicateCopy {
            comic_id: id,
            file_name: format!("{id}.cbz"),
            path: format!("目录/{id}.cbz"),
            size_bytes: size,
            num_pages: Some(7),
            mtime: NOW - 10 * DAY,
            added_at: NOW - id * DAY,
            read: false,
            current_page: 0,
            last_time_opened: None,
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
            copies: vec![copy(1, true, 1024), copy(3, false, 2048)],
            wasted_bytes: 2048,
            differences: vec!["修改时间相差 3 天".to_string()],
            ignored,
        }
    }

    #[test]
    fn sync_selection_updates_rows_without_reordering() {
        let report = DuplicatesReport {
            groups: vec![group(false)],
            total_wasted_bytes: 2048,
            ignored_group_count: 0,
        };
        let selections = HashMap::new();
        let mut rows = rows(&report, &selections, NOW);
        let order: Vec<(String, i32)> = rows
            .iter()
            .map(|row| (row.hash.to_string(), row.comic_id))
            .collect();
        let mut next_selections = HashMap::new();
        next_selections.insert(
            "hash-1".to_string(),
            GroupSelection {
                remove_comic_ids: vec![1],
            },
        );
        assert!(sync_selection_rows(&mut rows, &report, &next_selections));
        assert_eq!(
            rows.iter()
                .map(|row| (row.hash.to_string(), row.comic_id))
                .collect::<Vec<_>>(),
            order,
            "原位同步不能改变行顺序"
        );
        assert_eq!(rows[0].remove_count, 1);
        assert_eq!(rows[0].keep_count, 1);
        let one = rows.iter().find(|row| row.comic_id == 1).expect("副本 1");
        assert!(one.remove);
        assert!(!one.last_keep);
        let three = rows.iter().find(|row| row.comic_id == 3).expect("副本 3");
        assert!(!three.remove);
        assert!(three.last_keep, "剩下的一份应标记为保留位");
    }

    #[test]
    fn default_selection_keeps_suggested_copy() {
        let selection = default_selection(&group(false));
        assert_eq!(selection.remove_comic_ids, vec![3]);
        assert_eq!(pending_bytes(&group(false), &selection), 2048);
        assert!(
            default_selection(&group(true)).remove_comic_ids.is_empty(),
            "已忽略的组默认一份都不勾选"
        );
    }

    #[test]
    fn selection_keeping_moves_the_removal_mark() {
        let selection = selection_keeping(&group(false), Some(3));
        assert_eq!(selection.remove_comic_ids, vec![1]);
    }

    #[test]
    fn newest_and_oldest_keeper_follow_added_time() {
        // fixture：id 越小入库越新（id 1 = 最新、id 3 = 最旧）
        assert_eq!(keeper_newest(&group(false)), Some(1));
        assert_eq!(keeper_oldest(&group(false)), Some(3));
        // 入库时间完全相同时不给假的新旧结论，退回建议项
        let mut same = group(false);
        for copy in &mut same.copies {
            copy.added_at = NOW - DAY;
        }
        assert_eq!(keeper_newest(&same), suggested_keeper(&same));
        assert_eq!(keeper_oldest(&same), suggested_keeper(&same));
        assert_eq!(
            selection_keeping(&group(false), keeper_oldest(&group(false))).remove_comic_ids,
            vec![1]
        );
    }

    #[test]
    fn group_delete_plan_keeps_one_and_rejects_full_selection() {
        let group = group(false);
        let plan = group_delete_plan(
            &group,
            &GroupSelection {
                remove_comic_ids: vec![3],
            },
        );
        assert_eq!(plan, Some((1, vec![3])));
        assert_eq!(group_delete_plan(&group, &GroupSelection::default()), None);
        assert_eq!(
            group_delete_plan(
                &group,
                &GroupSelection {
                    remove_comic_ids: vec![1, 3],
                },
            ),
            None,
            "整组都勾选时不能给出删除计划（至少留一份）"
        );
    }

    #[test]
    fn rows_carry_folder_times_and_newest_mark() {
        let report = DuplicatesReport {
            groups: vec![group(false)],
            total_wasted_bytes: 2048,
            ignored_group_count: 0,
        };
        let rows = rows(&report, &HashMap::new(), NOW);
        assert_eq!(rows.len(), 3, "组头 1 行 + 2 份副本");
        // 组头
        assert!(rows[0].first);
        assert_eq!(rows[0].title.as_str(), "标题");
        assert_eq!(rows[0].summary.as_str(), "2 份副本 · 可释放 2.0 KB");
        assert_eq!(rows[0].difference.as_str(), "修改时间相差 3 天");
        assert_eq!(rows[0].remove_count, 1, "组头应给出待删份数");
        assert_eq!(rows[0].keep_count, 1, "组头应给出保留份数");
        assert_eq!(rows[0].comic_id, 0, "组头不指向某一份副本");
        // 副本：目录 + 入库/修改时间 + 新旧标记（fixture 里 id 越小入库越新：id 1 = 最新）
        assert_eq!(rows[1].folder.as_str(), "目录");
        assert!(rows[1].newest && !rows[1].oldest);
        assert!(rows[2].oldest && !rows[2].newest);
        assert!(
            rows[1].added_text.as_str().contains("昨天"),
            "{}",
            rows[1].added_text
        );
        assert!(
            rows[2].added_text.as_str().contains("3 天前"),
            "{}",
            rows[2].added_text
        );
        assert!(rows[1].mtime_text.as_str().contains("10 天前"));
        assert!(rows[1].last_keep && !rows[1].remove, "保留项不该被勾选");
        assert!(rows[2].remove && !rows[2].last_keep);
        assert_eq!(rows[2].size_text.as_str(), "2.0 KB");
        assert_eq!(rows[2].pages_text.as_str(), "7 页");
    }

    #[test]
    fn last_keep_moves_when_selection_clears() {
        let group = group(false);
        let report = DuplicatesReport {
            groups: vec![group.clone()],
            total_wasted_bytes: 2048,
            ignored_group_count: 0,
        };
        // 一份都没勾选（显式空选择）：两份都是「没勾」，不标保护位（可以自由勾选到只剩一份）
        let mut empty = HashMap::new();
        empty.insert(group.hash.clone(), GroupSelection::default());
        let empty_rows = rows(&report, &empty, NOW);
        assert!(
            !empty_rows.iter().any(|row| row.last_keep),
            "没有勾选时不该有保护位"
        );
        // 勾掉一份：另一份成为保护位
        let mut selections = HashMap::new();
        selections.insert(
            group.hash.clone(),
            GroupSelection {
                remove_comic_ids: vec![3],
            },
        );
        let checked_rows = rows(&report, &selections, NOW);
        assert!(checked_rows[1].last_keep && !checked_rows[2].last_keep);
        assert_eq!(checked_rows[0].remove_count, 1);
        assert_eq!(checked_rows[0].keep_count, 1);
    }

    #[test]
    fn same_added_time_has_no_newest_mark() {
        let mut same = group(false);
        for copy in &mut same.copies {
            copy.added_at = NOW - DAY;
        }
        let report = DuplicatesReport {
            groups: vec![same],
            total_wasted_bytes: 0,
            ignored_group_count: 0,
        };
        let rows = rows(&report, &HashMap::new(), NOW);
        assert!(
            !rows.iter().any(|row| row.newest || row.oldest),
            "入库时间相同（同一次扫描）时不给假的新旧标记"
        );
    }

    #[test]
    fn report_summary_counts_groups_copies_and_pending() {
        let report = DuplicatesReport {
            groups: vec![group(false)],
            total_wasted_bytes: 2048,
            ignored_group_count: 0,
        };
        let summary = report_summary(&report, &HashMap::new());
        assert!(summary.contains("重复组 1 个"), "{summary}");
        assert!(summary.contains("2 份副本"), "{summary}");
        assert!(summary.contains("已勾选 1 份待删"), "{summary}");
        assert_eq!(pending_totals(&report, &HashMap::new()).0, 1);
    }

    #[test]
    fn summaries_cover_empty_and_ignored() {
        let empty = DuplicatesReport::default();
        assert_eq!(
            report_summary(&empty, &HashMap::new()),
            "没有发现重复文件（按内容哈希分组）。"
        );
        let only_ignored = DuplicatesReport {
            groups: Vec::new(),
            total_wasted_bytes: 0,
            ignored_group_count: 2,
        };
        assert!(report_summary(&only_ignored, &HashMap::new()).contains("已忽略 2 组"));
        let report = DuplicatesReport {
            groups: vec![group(true)],
            total_wasted_bytes: 2048,
            ignored_group_count: 0,
        };
        assert_eq!(
            group_summary(&report.groups[0]),
            "2 份副本 · 可释放 2.0 KB · 已忽略"
        );
    }

    #[test]
    fn folder_text_marks_library_root() {
        assert_eq!(folder_text("a.cbz"), "库根");
        assert_eq!(folder_text("系列/卷一/a.cbz"), "系列/卷一");
    }
}
