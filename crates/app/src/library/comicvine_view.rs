//! Comic Vine 三步向导的展示层（LIB-24）：core 的 `VolumeHit` / `IssueHit` 与目标漫画
//! → `ui/types.slint` 里的行结构。
//!
//! 数据来源：`crates/app/src/library/app/comicvine.rs` 的会话状态。
//! 被谁消费：`ui/comicvine-dialogs.slint`（卷列表 / 期号列表 / 匹配表 / 结果文案）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_library_core::comicvine::{IssueHit, VolumeHit};

use crate::library::app::comicvine::ComicVineTarget;
use crate::{ComicVineIssueRow, ComicVineMatchRow, ComicVineVolumeRow};

/// 卷搜索结果 → 行：`名称（起始年）` + `出版社 · N 期`。
pub fn volume_rows(volumes: &[VolumeHit]) -> Vec<ComicVineVolumeRow> {
    volumes
        .iter()
        .enumerate()
        .map(|(index, volume)| ComicVineVolumeRow {
            index: index as i32,
            title: match volume.start_year {
                Some(year) => format!("{} ({year})", volume.name),
                None => volume.name.clone(),
            }
            .into(),
            meta: match (volume.publisher.trim(), volume.count_of_issues) {
                ("", Some(count)) => crate::tr!("{} 期", count),
                ("", None) => crate::tr!("期数未知"),
                (publisher, Some(count)) => crate::tr!("{} · {} 期", publisher, count),
                (publisher, None) => publisher.to_string(),
            }
            .into(),
        })
        .collect()
}

/// 期号列表 → 行：`第 N 期 · 标题 · 日期`（选择浮层与匹配表共用）。
pub fn issue_rows(issues: &[IssueHit]) -> Vec<ComicVineIssueRow> {
    issues
        .iter()
        .enumerate()
        .map(|(index, issue)| ComicVineIssueRow {
            index: index as i32,
            number: issue_number_text(issue).into(),
            title: issue.title.clone().into(),
            date: date_text(issue).into(),
            summary: issue_summary(issue).into(),
        })
        .collect()
}

/// 匹配表 → 行：库中漫画 + 当前选中的期号（`-1` = 不写入 / 未匹配）。
pub(crate) fn match_rows(
    targets: &[ComicVineTarget],
    issues: &[IssueHit],
    matches: &[i32],
) -> Vec<ComicVineMatchRow> {
    targets
        .iter()
        .enumerate()
        .map(|(index, target)| {
            let selected = matches.get(index).copied().unwrap_or(-1);
            let issue = usize::try_from(selected)
                .ok()
                .and_then(|slot| issues.get(slot));
            ComicVineMatchRow {
                index: index as i32,
                title: target.title.clone().into(),
                current: current_text(target).into(),
                matched: match issue {
                    Some(issue) => issue_label(issue),
                    None => crate::tr!("不写入").to_string(),
                }
                .into(),
                matched_index: selected,
                unmatched: issue.is_none(),
            }
        })
        .collect()
}

/// 应用完成后的状态 / 轻提示文案。
pub fn apply_summary(applied: u32, fields: u32, covers: u32, failed: u32) -> String {
    match (covers, failed) {
        (0, 0) => crate::tr!("完成：写入 {} 本（{} 个字段）", applied, fields),
        (covers, 0) => crate::tr!(
            "完成：写入 {} 本（{} 个字段），封面 {} 张",
            applied,
            fields,
            covers
        ),
        (0, failed) => crate::tr!(
            "完成：写入 {} 本（{} 个字段），{} 本失败（见日志）",
            applied,
            fields,
            failed
        ),
        (covers, failed) => crate::tr!(
            "完成：写入 {} 本（{} 个字段），封面 {} 张，{} 本失败（见日志）",
            applied,
            fields,
            covers,
            failed
        ),
    }
}

/// `第 N 期`（期号为空时用期号 id 兜底，保证可比对）。
fn issue_number_text(issue: &IssueHit) -> String {
    if issue.issue_number.trim().is_empty() {
        format!("#{}", issue.id)
    } else {
        format!("#{}", issue.issue_number.trim())
    }
}

fn date_text(issue: &IssueHit) -> String {
    for raw in [&issue.store_date, &issue.cover_date] {
        if !raw.trim().is_empty() {
            return raw.trim().to_string();
        }
    }
    String::new()
}

/// 列表行里的第二行：日期 + 标题（标题为空时只留日期）。
fn issue_summary(issue: &IssueHit) -> String {
    let date = date_text(issue);
    match (date.is_empty(), issue.title.trim().is_empty()) {
        (true, true) => String::new(),
        (true, false) => issue.title.trim().to_string(),
        (false, true) => date,
        (false, false) => format!("{date} · {}", issue.title.trim()),
    }
}

/// 浮层里的期号按钮文案：`#3 · 2024-05-01（标题）`。
fn issue_label(issue: &IssueHit) -> String {
    let number = issue_number_text(issue);
    let summary = issue_summary(issue);
    if summary.is_empty() {
        number
    } else {
        format!("{number} · {summary}")
    }
}

/// 匹配表里的「当前」列：`系列 #期号`（都没有时给个占位）。
fn current_text(target: &ComicVineTarget) -> String {
    let series = target.series.trim();
    let number = target.number.trim();
    match (series.is_empty(), number.is_empty()) {
        (true, true) => crate::tr!("（无元数据）").to_string(),
        (true, false) => format!("#{number}"),
        (false, true) => series.to_string(),
        (false, false) => format!("{series} #{number}"),
    }
}
