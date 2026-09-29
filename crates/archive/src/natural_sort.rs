//! 自然排序（见 `docs/04` 第 4.1 节）。
//!
//! 规则：数字段按数值比较；字符串段先按大小写不敏感比较，再按原样比较；
//! 数值相等时，前导零较少者在前（`"1" < "001"`）。

use std::cmp::Ordering;

/// 自然序比较。
pub fn natural_cmp(left: &str, right: &str) -> Ordering {
    let mut left_tokens = Tokenizer::new(left);
    let mut right_tokens = Tokenizer::new(right);

    loop {
        match (left_tokens.next(), right_tokens.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a), Some(b)) => match compare_tokens(a, b) {
                Ordering::Equal => continue,
                other => return other,
            },
        }
    }
}

/// 按自然序排序任意集合，`key` 提供排序键。
pub fn natural_sort_by<T, F>(items: &mut [T], key: F)
where
    F: Fn(&T) -> String,
{
    items.sort_by(|a, b| natural_cmp(&key(a), &key(b)));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Digits(&'a str),
    Text(&'a str),
}

/// 把字符串切分为「数字段」与「非数字段」。
struct Tokenizer<'a> {
    rest: &'a str,
}

impl<'a> Tokenizer<'a> {
    fn new(input: &'a str) -> Self {
        Self { rest: input }
    }

    fn next(&mut self) -> Option<Token<'a>> {
        let bytes = self.rest.as_bytes();
        let first = *bytes.first()?;
        let is_digit = first.is_ascii_digit();
        let end = bytes
            .iter()
            .position(|byte| byte.is_ascii_digit() != is_digit)
            .unwrap_or(bytes.len());
        let (token, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(if is_digit {
            Token::Digits(token)
        } else {
            Token::Text(token)
        })
    }
}

fn compare_tokens(left: Token<'_>, right: Token<'_>) -> Ordering {
    match (left, right) {
        (Token::Digits(a), Token::Digits(b)) => compare_digits(a, b),
        (Token::Text(a), Token::Text(b)) => compare_text(a, b),
        // 数字段排在文本段之前，保证顺序稳定（例如 "1.jpg" < "cover.png"）
        (Token::Digits(_), Token::Text(_)) => Ordering::Less,
        (Token::Text(_), Token::Digits(_)) => Ordering::Greater,
    }
}

fn compare_digits(left: &str, right: &str) -> Ordering {
    let left_trimmed = left.trim_start_matches('0');
    let right_trimmed = right.trim_start_matches('0');

    left_trimmed
        .len()
        .cmp(&right_trimmed.len())
        .then_with(|| left_trimmed.cmp(right_trimmed))
        // 数值相等时：前导零少者在前（"1" < "001"）
        .then_with(|| left.len().cmp(&right.len()))
}

fn compare_text(left: &str, right: &str) -> Ordering {
    let lower_left = left.to_lowercase();
    let lower_right = right.to_lowercase();
    lower_left.cmp(&lower_right).then_with(|| left.cmp(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmp(left: &str, right: &str) -> Ordering {
        natural_cmp(left, right)
    }

    #[test]
    fn compares_single_digit_numbers() {
        assert_eq!(cmp("1", "2"), Ordering::Less);
        assert_eq!(cmp("2", "1"), Ordering::Greater);
        assert_eq!(cmp("1", "1"), Ordering::Equal);
    }

    #[test]
    fn numbers_compare_by_value_not_lexicographically() {
        assert_eq!(cmp("2", "10"), Ordering::Less, "2 应小于 10");
        assert_eq!(cmp("10", "11"), Ordering::Less);
        assert_eq!(cmp("100", "11"), Ordering::Greater);
    }

    #[test]
    fn leading_zeros_are_tie_broken_by_shorter_run() {
        assert_eq!(cmp("1", "001"), Ordering::Less, "数值相等时前导零少者在前");
        assert_eq!(cmp("001", "0001"), Ordering::Less);
    }

    #[test]
    fn compares_embedded_numbers() {
        assert_eq!(cmp("p1-1", "p1-2"), Ordering::Less);
        assert_eq!(cmp("p1-2", "p1-10"), Ordering::Less);
        assert_eq!(cmp("a1b2", "a1b10"), Ordering::Less);
        assert_eq!(cmp("v1.9", "v1.10"), Ordering::Less);
    }

    #[test]
    fn compares_plain_text_case_insensitively_then_exactly() {
        assert_eq!(cmp("apple", "banana"), Ordering::Less);
        assert_eq!(
            cmp("Page", "page"),
            Ordering::Less,
            "同字母不同大小写时大写在前"
        );
        assert_eq!(cmp("abc", "abd"), Ordering::Less);
    }

    #[test]
    fn empty_prefix_sorts_first() {
        assert_eq!(cmp("", "a"), Ordering::Less);
        assert_eq!(cmp("cover", "cover2"), Ordering::Less);
    }

    #[test]
    fn handles_cjk_names() {
        assert_eq!(cmp("第1话", "第2话"), Ordering::Less);
        assert_eq!(cmp("第2话", "第10话"), Ordering::Less);
        assert_eq!(cmp("ページ1", "ページ10"), Ordering::Less);
    }

    #[test]
    fn handles_very_large_numbers_without_overflow() {
        let big_a = "99999999999999999999999999";
        let big_b = "999999999999999999999999999";
        assert_eq!(cmp(big_a, big_b), Ordering::Less, "更长的数字串更大");
        assert_eq!(cmp(big_b, big_a), Ordering::Greater);
    }

    #[test]
    fn sorts_a_typical_page_list() {
        let mut pages = vec!["10.jpg", "9.jpg", "1.jpg", "2.jpg", "100.jpg"];
        pages.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(pages, vec!["1.jpg", "2.jpg", "9.jpg", "10.jpg", "100.jpg"]);
    }

    #[test]
    fn sorts_with_custom_key() {
        let mut items = vec!["b10", "b2", "b1"];
        natural_sort_by(&mut items, |s| (*s).to_string());
        assert_eq!(items, vec!["b1", "b2", "b10"]);
    }
}
