//! 文件名启发式：ComicInfo 缺失时用文件名预填 `series` / `number` / `volume`
//! （`docs/05` LIB-03 第 3 步、LIB-20 的「文件名解析」）。
//!
//! 只动**明确的编号 token**（`第03巻` / `第12話` / `v03` / `#7` / 结尾独立数字）：
//! 没有编号就什么都不填——避免把每个文件名都变成一个系列。
//! 括号组（作者 / 汉化组 / 展会）的清理规则也在这里（2026-10-10 从 `display_name` 合并回来：
//! 卡片标题 0.1.57 起用过同一套清洗，用户 2026-10-10 要求卡片改回显示文件名，清洗就只剩这里消费）。

/// 系列名最短长度：2 个汉字也算。
const MIN_SERIES_CHARS: usize = 2;

/// 册数标记（结尾括号组是这些内容时保留）。
const PART_MARKER_WORDS: [&str; 10] = [
    "前編", "後編", "前篇", "后篇", "上巻", "下巻", "上卷", "下卷", "本編", "番外",
];
/// 与「第」组合出现时也算册数标记（第 3 巻 / 第 5 話）。
const PART_MARKER_UNITS: [&str; 6] = ["巻", "卷", "話", "话", "册", "冊"];

/// 从文件名解析出的线索；空串 = 没把握，不写进库。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilenameHints {
    pub series: String,
    pub number: String,
    pub volume: String,
}

/// 文件名里第一个括号组给出的作者/组织提示。
///
/// `[组织 (作者)]` 可直接区分两者；`[作者]` / `[组织]` 只有单个名称，
/// 因此 `ambiguous = true`，调用方必须让用户确认它代表哪一类。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatorHint {
    /// 建议作者；单方括号时预填括号内容。
    pub author: String,
    /// `[组织 (作者)]` 中的组织；其它形态为空。
    pub organization: String,
    /// 第一个方括号组原文（不含括号）；空 = 没有可识别括号。
    pub raw: String,
    /// 单名称无法区分作者/组织。
    pub ambiguous: bool,
}

/// 解析文件名开头的第一个 `[...]` / `【...】` 组。
///
/// 只识别最前面的括号组，不改动现有 series/number/volume 解析。
pub fn parse_creator_hint(file_name: &str) -> CreatorHint {
    let stem = strip_extension(file_name);
    let stem = stem.trim_start();
    let Some((open, close)) = [('[', ']'), ('【', '】')]
        .into_iter()
        .find(|(open, _)| stem.starts_with(*open))
    else {
        return CreatorHint::default();
    };
    let rest = &stem[open.len_utf8()..];
    let Some(end) = rest.find(close) else {
        return CreatorHint::default();
    };
    let raw = rest[..end].trim().to_string();
    if raw.is_empty() {
        return CreatorHint::default();
    }
    if let Some(paren) = raw.rfind('(') {
        let author = raw[paren + 1..].trim_end_matches(')').trim().to_string();
        let organization = raw[..paren].trim().to_string();
        if !author.is_empty() && !organization.is_empty() {
            return CreatorHint {
                author,
                organization,
                raw,
                ambiguous: false,
            };
        }
    }
    CreatorHint {
        author: raw.clone(),
        organization: String::new(),
        raw,
        ambiguous: true,
    }
}

/// 解析「系列 + 册/话/期」线索；只在识别到编号 token 时返回 `series`。
pub fn parse_filename_metadata(file_name: &str) -> FilenameHints {
    let stem = collapse(&strip_extension(file_name).replace('_', " "));
    let Some(token) = find_number_token(&stem) else {
        return FilenameHints::default();
    };
    let core = collapse(&format!(
        "{} {}",
        stem[..token.start].trim(),
        stem[token.end..].trim()
    ));
    let Some(series) = clean_groups_with_min(&core, MIN_SERIES_CHARS) else {
        return FilenameHints::default();
    };
    let mut hints = FilenameHints {
        series,
        ..FilenameHints::default()
    };
    match token.kind {
        TokenKind::Number => hints.number = token.value,
        TokenKind::Volume => hints.volume = token.value,
    }
    hints
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Number,
    Volume,
}

/// 命中的编号 token（字节区间 + 语义 + 归一化后的数字）。
struct NumberToken {
    start: usize,
    end: usize,
    kind: TokenKind,
    value: String,
}

/// 依次尝试四种模式：`第N巻/話` → `vN` / `Vol.N` → `#N` → 结尾独立数字。
fn find_number_token(stem: &str) -> Option<NumberToken> {
    find_di_tokens(stem)
        .or_else(|| find_volume_tokens(stem))
        .or_else(|| find_hash_number(stem))
        .or_else(|| find_trailing_number(stem))
}

/// `第 03 巻` / `第12話` / `第5期` / `第3冊`（全角数字也认）。
fn find_di_tokens(stem: &str) -> Option<NumberToken> {
    for (start, ch) in stem.char_indices() {
        if ch != '第' {
            continue;
        }
        let rest = &stem[start + ch.len_utf8()..];
        let Some(digits_len) = leading_digits_len(rest) else {
            continue;
        };
        let digits = &rest[..digits_len];
        let after = rest[digits_len..].trim_start();
        let Some(unit) = after.chars().next() else {
            continue;
        };
        let kind = match unit {
            '巻' | '卷' | '册' | '冊' => TokenKind::Volume,
            '話' | '话' | '期' | '回' => TokenKind::Number,
            _ => continue,
        };
        // rest 里：数字占 [0, digits_len)，之后是被 trim 掉的空白，然后是单位字符
        let skipped = rest.len() - digits_len - after.len();
        let end = start + ch.len_utf8() + digits_len + skipped + unit.len_utf8();
        return Some(NumberToken {
            start,
            end,
            kind,
            value: normalize_digits(digits),
        });
    }
    None
}

/// `v03` / `V3` / `vol.2` / `Volume 3`。
fn find_volume_tokens(stem: &str) -> Option<NumberToken> {
    let lower = stem.to_ascii_lowercase();
    for (start, _) in stem.char_indices() {
        let rest = &lower[start..];
        let consumed = if rest.starts_with("volume") {
            "volume".len()
        } else if rest.starts_with("vol") {
            "vol".len()
        } else if rest.starts_with('v')
            && stem[start..].chars().nth(1).is_some_and(|next| {
                next.is_ascii_digit() || next == '.' || next == ' ' || is_fullwidth_digit(next)
            })
        {
            "v".len()
        } else {
            continue;
        };
        // 前缀必须是词首（行首 / 空白 / 括号 / `-`）
        if !is_word_boundary(stem, start) {
            continue;
        }
        let tail = &stem[start + consumed..];
        let tail = tail.trim_start_matches(['.', ' ']);
        let Some(digits_len) = leading_digits_len(tail) else {
            continue;
        };
        let end = stem.len() - tail.len() + digits_len;
        return Some(NumberToken {
            start,
            end,
            kind: TokenKind::Volume,
            value: normalize_digits(&tail[..digits_len]),
        });
    }
    None
}

/// `#7` / `#012`。
fn find_hash_number(stem: &str) -> Option<NumberToken> {
    for (start, ch) in stem.char_indices() {
        if ch != '#' {
            continue;
        }
        let tail = &stem[start + 1..];
        let digits_len = leading_digits_len(tail)?;
        return Some(NumberToken {
            start,
            end: start + 1 + digits_len,
            kind: TokenKind::Number,
            value: normalize_digits(&tail[..digits_len]),
        });
    }
    None
}

/// 结尾的独立数字：`系列 03` / `系列 - 3` / `系列 (03)`（4 位数里 1900–2099 视为年份，跳过）。
fn find_trailing_number(stem: &str) -> Option<NumberToken> {
    let trimmed = stem.trim_end().trim_end_matches([')', ']']);
    let trimmed = trimmed.trim_end();
    let start = trimmed
        .char_indices()
        .rev()
        .take_while(|(_, ch)| is_digit(*ch))
        .last()
        .map(|(index, _)| index)?;
    let digits = &trimmed[start..];
    // 注意用**未 trim** 的前缀判断分隔符：`系列 001` 的那个空格就是分隔符
    let before = &trimmed[..start];
    if !before.is_empty() {
        let last = before.chars().last()?;
        if !matches!(last, ' ' | '-' | '_' | '(' | '[' | '#' | '第') {
            return None;
        }
        if last == '第' {
            return None; // 「第12」后面没单位：交给别的模式，别猜
        }
    }
    // 4 位的 19xx / 20xx 多半是年份（`系列 (2020)`），不当期号
    let value = normalize_digits(digits);
    if value.len() >= 4 && (value.starts_with("19") || value.starts_with("20")) {
        return None;
    }
    // `000` / `00` 这类补零多半是页序 / 扫描序号，不是期号（显式的 `第0話` / `#0` 仍认）
    if value == "0" {
        return None;
    }
    Some(NumberToken {
        start,
        end: trimmed.len(),
        kind: TokenKind::Number,
        value,
    })
}

/// 词首判定：行首 / 空白 / 括号 / `-` / `[`。
fn is_word_boundary(stem: &str, start: usize) -> bool {
    match stem[..start].chars().last() {
        None => true,
        Some(ch) => matches!(ch, ' ' | '(' | '[' | '-' | '_'),
    }
}

/// 开头的数字长度（字节；ASCII 与全角数字；允许中间没有空格）。
fn leading_digits_len(text: &str) -> Option<usize> {
    let mut len = 0usize;
    for ch in text.chars() {
        if is_digit(ch) {
            len += ch.len_utf8();
        } else {
            break;
        }
    }
    (len > 0).then_some(len)
}

fn is_digit(ch: char) -> bool {
    ch.is_ascii_digit() || is_fullwidth_digit(ch)
}

fn is_fullwidth_digit(ch: char) -> bool {
    ('０'..='９').contains(&ch)
}

/// 数字归一化：全角转半角、去前导零（保留一个 `0`）。
fn normalize_digits(digits: &str) -> String {
    let ascii: String = digits
        .chars()
        .map(|ch| {
            if is_fullwidth_digit(ch) {
                char::from_u32('0' as u32 + (ch as u32 - '０' as u32)).unwrap_or(ch)
            } else {
                ch
            }
        })
        .collect();
    let trimmed = ascii.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn strip_extension(file_name: &str) -> String {
    match file_name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_string(),
        _ => file_name.to_string(),
    }
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 去掉首尾连续的括号组并折叠空白；结果过短或被括号组吃光时返回 `None`
/// （调用方自行退回原串）。`min_chars` 按字符数算。
///
/// 规则（只动首尾，中间内容一律不动）：`[...]` / `(...)` 成对匹配、支持嵌套；
/// 结尾组只是「第 N 巻 / 前後編 / 上中下 / 完」这类**册数标记**时保留
/// （删掉会让同一部作品的两册撞脸）。
fn clean_groups_with_min(raw: &str, min_chars: usize) -> Option<String> {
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
    let cleaned = collapse(&raw[start..end]);
    if cleaned.chars().count() < min_chars {
        None
    } else {
        Some(cleaned)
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

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn parses_di_volume_and_strips_author_groups() {
        let hints =
            parse_filename_metadata("[はたけのお肉 (みな本)] 猫のペット 第03巻 (COMIC1☆13).cbz");
        assert_eq!(hints.series, "猫のペット");
        assert_eq!(hints.volume, "3");
        assert_eq!(hints.number, "");
    }

    #[test]
    fn parses_di_chapter_as_number() {
        let hints = parse_filename_metadata("[汉化组] 夜航西飞 第12话.cbz");
        assert_eq!(hints.series, "夜航西飞");
        assert_eq!(hints.number, "12");
        assert_eq!(hints.volume, "");
    }

    #[test]
    fn parses_v_and_volume_prefixes() {
        assert_eq!(
            parse_filename_metadata("Starfall v03.cbz").volume,
            "3",
            "v03"
        );
        assert_eq!(
            parse_filename_metadata("Starfall Vol.2 (2020).cbz").volume,
            "2",
            "Vol.2"
        );
        assert_eq!(
            parse_filename_metadata("Starfall volume 4.cbz").volume,
            "4",
            "volume 4"
        );
    }

    #[test]
    fn parses_hash_and_trailing_numbers() {
        assert_eq!(
            parse_filename_metadata("City Lights #7.cbz").number,
            "7",
            "#7"
        );
        assert_eq!(
            parse_filename_metadata("City Lights - 03.cbz").number,
            "3",
            "结尾数字"
        );
        assert_eq!(
            parse_filename_metadata("City Lights (03).cbz").number,
            "3",
            "括号数字"
        );
        assert_eq!(
            parse_filename_metadata("夜航西飞 001.cbz").number,
            "1",
            "空格分隔的结尾补零数字"
        );
        assert_eq!(
            parse_filename_metadata("夜航西飞 001.cbz").series,
            "夜航西飞",
            "系列名不含尾随数字"
        );
    }

    #[test]
    fn parses_fullwidth_digits() {
        let hints = parse_filename_metadata("猫のペット 第０３巻.cbz");
        assert_eq!(hints.volume, "3");
    }

    #[test]
    fn skips_years_and_names_without_numbers() {
        // 年份不当期号；没有编号就不填 series
        assert_eq!(
            parse_filename_metadata("Starfall (2020).cbz"),
            FilenameHints::default()
        );
        assert_eq!(
            parse_filename_metadata("未命名文件夹.cbz"),
            FilenameHints::default()
        );
    }

    #[test]
    fn pure_number_file_has_no_series() {
        assert_eq!(
            parse_filename_metadata("00042.cbz"),
            FilenameHints::default()
        );
    }

    #[test]
    fn zero_padding_tokens_are_not_issue_numbers() {
        // 结尾的 000/00 是页序或扫描序号，不是期号（显式的 `第0話` 另说）
        assert_eq!(
            parse_filename_metadata("样书 000.cbz"),
            FilenameHints::default()
        );
        assert_eq!(parse_filename_metadata("样书 第0話.cbz").number, "0");
    }

    /// 括号组清洗（2026-10-10 从 `display_name` 合并过来；卡片标题已改回显示文件名，
    /// 现在只有这里的系列解析还在用）：首尾括号组（含嵌套）去掉、册数标记保留、
    /// 清空 / 过短退回 `None`。
    #[test]
    fn group_cleaning_strips_tags_and_keeps_part_markers() {
        let cases = [
            (
                "[はたけのお肉 (みな本)] 猫のペット (キラキラ☆プリキュアアラモード) [路过的骑士汉化组] (COMIC1☆13)",
                Some("猫のペット"),
            ),
            (
                "[みな本] 訪問姦誘 共生 (コミック エグゼ 49) [iAtt机翻汉化] [DL版]",
                Some("訪問姦誘 共生"),
            ),
            ("[みな本] ききおな [中国翻訳]", Some("ききおな")),
            ("作品名 (杂志 2020)", Some("作品名")),
            ("作品名 (前編)", Some("作品名 (前編)")),
            ("作品名 (第3巻)", Some("作品名 (第3巻)")),
            ("[第1巻]", None),
            ("[A] [B]", None),
            ("[汉化]   作品名　第二巻", Some("作品名 第二巻")),
            ("[没闭合 作品名", Some("[没闭合 作品名")),
        ];
        for (raw, expected) in cases {
            assert_eq!(
                clean_groups_with_min(raw, 3).as_deref(),
                expected,
                "raw = {raw}"
            );
        }
    }

    #[test]
    fn parses_creator_hints_from_first_bracket_group() {
        let both = parse_creator_hint("[クリムゾン (赤木リオ)] 作品.zip");
        assert_eq!(both.author, "赤木リオ");
        assert_eq!(both.organization, "クリムゾン");
        assert!(!both.ambiguous);

        let single = parse_creator_hint("[赤木リオ] 作品.zip");
        assert_eq!(single.author, "赤木リオ");
        assert!(single.organization.is_empty());
        assert!(single.ambiguous, "单方括号无法区分作者与组织");

        let fullwidth = parse_creator_hint("【サークル名 (作者名)】作品.zip");
        assert_eq!(fullwidth.author, "作者名");
        assert_eq!(fullwidth.organization, "サークル名");

        let none = parse_creator_hint("没有括号的作品.zip");
        assert!(none.raw.is_empty());
    }
}
