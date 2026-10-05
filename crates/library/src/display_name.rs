//! 文件名 → 卡片 / 信息面板上显示的标题（**只在没有元数据标题时用**）。
//!
//! 数据来源：`comic.file_name`（`docs/03` §2.2）。
//! 消费方：`crates/app` 的网格卡片与信息面板（`rows.rs` / `refresh.rs`）。
//!
//! 下载来的漫画文件名常把"作者 / 社团 / 杂志 / 汉化组 / 版本"全塞在名字里，例如
//! `[はたけのお肉 (みな本)] 猫のペット (キラキラ☆プリキュアアラモード) [路过的骑士汉化组] (COMIC1☆13)`。
//! 直接当标题会普遍超过卡片两行、第二行结尾被截断成「…」——用户 2026-10-05 反馈的那个
//! 5300 部的库里 **86%** 的名字都超过两行（实测：两行放得下的只有 4%）。
//!
//! 规则（只动首尾，中间内容一律不动）：
//! - 去掉扩展名；
//! - 去掉**开头**与**结尾**连续的括号组（`[...]` / `(...)`，成对匹配、支持嵌套：
//!   `[はたけのお肉 (みな本)]` 整组一起去掉）；
//! - **例外**：结尾组只是"第 N 巻 / 前後編 / 上中下 / 完"这类**册数标记**时保留——
//!   删掉会让同一部作品的两册在网格里长得一模一样；
//! - 折叠空白（连续空白、全角空格都算）；
//! - 结果少于 [`MIN_DISPLAY_NAME_CHARS`] 个字符时退回"只去扩展名"的原名，
//!   避免 `[第1巻]` 这种"括号里就是名字"的被清成空串。
//!
//! 清洗只影响**展示**：磁盘文件名、`filename:` 搜索、信息面板里的「路径」都保持原样。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

/// 清洗后的标题至少要有这么多个字符，否则退回"只去扩展名"的原名。
const MIN_DISPLAY_NAME_CHARS: usize = 3;

/// 册数标记（结尾括号组是这些内容时保留）。
const PART_MARKER_WORDS: [&str; 10] = [
    "前編", "後編", "前篇", "后篇", "上巻", "下巻", "上卷", "下卷", "本編", "番外",
];
/// 与「第」组合出现时也算册数标记（第 3 巻 / 第 5 話）。
const PART_MARKER_UNITS: [&str; 6] = ["巻", "卷", "話", "话", "册", "冊"];

/// 见模块头注释。
pub fn display_name_from_file(file_name: &str) -> String {
    let stem = strip_extension(file_name);
    clean_groups(&stem).unwrap_or(stem)
}

/// 去掉首尾连续的括号组并折叠空白；结果过短或被括号组吃光时返回 `None`。
///
/// `display_name_from_file` 与文件名解析（`filename_metadata`）共用的一份规则。
pub fn clean_groups(raw: &str) -> Option<String> {
    clean_groups_with_min(raw, MIN_DISPLAY_NAME_CHARS)
}

/// 同 [`clean_groups`]，但自定义最短长度（文件名解析里 2 个汉字的系列名也认）。
pub(crate) fn clean_groups_with_min(raw: &str, min_chars: usize) -> Option<String> {
    let mut start = 0usize;
    let mut end = raw.len();
    while let Some(next) = skip_group_forward(raw, start) {
        start = next;
    }
    if start > end {
        return None;
    }
    while let Some((group_start, content)) = trailing_group(&raw[..end]) {
        if is_part_marker(&raw[content]) {
            break;
        }
        end = group_start;
    }
    if start >= end {
        // 首尾括号组把整串吃光了（例如 "[A] [B]"）：退回原名，别越界切片
        return None;
    }
    let cleaned = collapse_whitespace(&raw[start..end]);
    if cleaned.chars().count() < min_chars {
        None
    } else {
        Some(cleaned)
    }
}

/// 去掉文件扩展名（与 `crates/app` 的 `common::strip_extension` 同一口径）。
fn strip_extension(file_name: &str) -> String {
    match file_name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_string(),
        _ => file_name.to_string(),
    }
}

/// 从 `from`（跳过后面的前导空白）开始如果是一整个括号组，返回组结束后的字节位置。
fn skip_group_forward(text: &str, from: usize) -> Option<usize> {
    let rest = &text[from..];
    let trimmed = rest.trim_start();
    let offset = from + (rest.len() - trimmed.len());
    let open = trimmed.chars().next()?;
    let close = match open {
        '[' => ']',
        '(' => ')',
        _ => return None,
    };
    let mut depth = 0usize;
    for (index, ch) in trimmed.char_indices() {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(offset + index + ch.len_utf8());
            }
        }
    }
    None
}

/// 结尾如果是一整个括号组，返回（组开始的字节位置，组内容的字节区间）。
///
/// 整串就是一个组时返回 `None`：那种情况交给"结果太短就退回原名"的兜底处理，
/// 不要在这里把 `end` 缩到 0、把 `start` 甩在后面（2026-10-05 实测越界 panic）。
fn trailing_group(text: &str) -> Option<(usize, std::ops::Range<usize>)> {
    let trimmed = text.trim_end();
    let close = trimmed.chars().last()?;
    let open = match close {
        ']' => '[',
        ')' => '(',
        _ => return None,
    };
    let mut depth = 0usize;
    for (index, ch) in trimmed.char_indices().rev() {
        if ch == close {
            depth += 1;
        } else if ch == open {
            depth -= 1;
            if depth == 0 {
                if index == 0 {
                    return None;
                }
                let content_end = trimmed.len() - close.len_utf8();
                return Some((index, index + open.len_utf8()..content_end));
            }
        }
    }
    None
}

/// 结尾括号组是不是"册数标记"（第 N 巻 / 前後編 / 上中下 / 完）——这类要保留。
fn is_part_marker(content: &str) -> bool {
    let text = content.trim();
    if PART_MARKER_WORDS.iter().any(|word| text.contains(word)) {
        return true;
    }
    if text.contains('第') && PART_MARKER_UNITS.iter().any(|unit| text.contains(unit)) {
        return true;
    }
    matches!(text, "上" | "中" | "下" | "前" | "後" | "后" | "完")
}

/// 连续空白（含全角空格）折叠成一个半角空格，并去掉首尾空白。
fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 标题清洗的回归样本（真实文件名来自用户 2026-10-05 反馈的那个 5300+ 部的库）。
#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::display_name_from_file;

    #[test]
    fn strips_leading_and_trailing_tag_groups() {
        assert_eq!(
            display_name_from_file(
                "[はたけのお肉 (みな本)] 猫のペット (キラキラ☆プリキュアアラモード) [路过的骑士汉化组] (COMIC1☆13).zip"
            ),
            "猫のペット",
            "首尾括号组（含嵌套）一起去掉；完整原名在信息面板的路径里"
        );
        assert_eq!(
            display_name_from_file(
                "[みな本] 訪問姦誘 共生 (コミック エグゼ 49) [iAtt机翻汉化] [DL版].zip"
            ),
            "訪問姦誘 共生"
        );
        assert_eq!(
            display_name_from_file("[みな本] ききおな [中国翻訳].zip"),
            "ききおな"
        );
    }

    #[test]
    fn keeps_plain_names_and_part_markers() {
        assert_eq!(display_name_from_file("Batman 第01卷.cbz"), "Batman 第01卷");
        assert_eq!(
            display_name_from_file("作品名 (杂志 2020).zip"),
            "作品名",
            "结尾的括号组（杂志 / 年份）属于元数据，去掉"
        );
        assert_eq!(
            display_name_from_file("作品名 (前編).zip"),
            "作品名 (前編)",
            "册数标记例外：删掉会让上 / 下两册在网格里长得一模一样"
        );
        assert_eq!(
            display_name_from_file("作品名 (第3巻).zip"),
            "作品名 (第3巻)"
        );
        assert_eq!(display_name_from_file("样书 000.cbz"), "样书 000");
    }

    #[test]
    fn falls_back_when_cleaning_leaves_too_little() {
        assert_eq!(
            display_name_from_file("[第1巻].cbz"),
            "[第1巻]",
            "括号里就是名字：清空后要退回原名"
        );
        assert_eq!(display_name_from_file("[A] [B].cbz"), "[A] [B]");
    }

    #[test]
    fn collapses_whitespace_and_handles_unbalanced_groups() {
        assert_eq!(
            display_name_from_file("[汉化]   作品名　第二巻.zip"),
            "作品名 第二巻",
            "半角空白与全角空格都折叠成一个空格"
        );
        assert_eq!(
            display_name_from_file("[没闭合 作品名.zip"),
            "[没闭合 作品名",
            "括号不闭合时不动它"
        );
    }
}
