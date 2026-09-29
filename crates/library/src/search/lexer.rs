//! 搜索查询的词法分析（见 `docs/05` LIB-10 的语法定义）。
//!
//! 输入：用户输入的查询串；输出：带字符位置（1 起，按字符计）的记号流。
//! 消费方：`search::parser`。

/// 比较运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOp {
    /// `:` 包含（大小写不敏感子串）
    Contains,
    /// `=` 完全相等
    Equal,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
}

impl CompareOp {
    pub fn as_str(self) -> &'static str {
        match self {
            CompareOp::Contains => ":",
            CompareOp::Equal => "=",
            CompareOp::Greater => ">",
            CompareOp::GreaterEqual => ">=",
            CompareOp::Less => "<",
            CompareOp::LessEqual => "<=",
        }
    }
}

/// 记号（附带 1 起的字符位置，供错误提示定位）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    /// 裸词或字段名
    Word(String),
    /// `"引号"` 内的字符串（已去掉引号）
    Quoted(String),
    Op(CompareOp),
    LParen,
    RParen,
    And,
    Or,
    Not,
    /// `-` 取反（只出现在记号开头）
    Minus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub position: usize,
}

/// 语法错误：位置（1 起的字符序号）+ 面向用户的说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSyntaxError {
    pub position: usize,
    pub message: String,
}

impl SearchSyntaxError {
    pub fn new(position: usize, message: impl Into<String>) -> Self {
        Self {
            position,
            message: message.into(),
        }
    }

    /// 给前端展示的完整说明（含位置）。
    pub fn detail(&self) -> String {
        format!("第 {} 个字符：{}", self.position, self.message)
    }
}

/// 查询长度上限（见 LIB-10 边界与错误）。
pub const MAX_QUERY_CHARS: usize = 1_000;

/// 把查询串切成记号；空白分隔，运算符与括号独立成记号。
pub fn tokenize(input: &str) -> Result<Vec<Token>, SearchSyntaxError> {
    let chars: Vec<char> = input.chars().collect();
    if chars.len() > MAX_QUERY_CHARS {
        return Err(SearchSyntaxError::new(
            MAX_QUERY_CHARS + 1,
            format!("查询过长（上限 {MAX_QUERY_CHARS} 个字符）"),
        ));
    }

    let mut tokens = Vec::new();
    let mut index = 0usize;
    // 上一个记号是否允许把 `-` 当作取反（记号开头）
    let mut at_token_start = true;
    while index < chars.len() {
        let current = chars[index];
        if current.is_whitespace() {
            at_token_start = true;
            index += 1;
            continue;
        }
        let position = index + 1;
        match current {
            '(' => {
                tokens.push(Token {
                    kind: TokenKind::LParen,
                    position,
                });
                index += 1;
                at_token_start = true;
                continue;
            }
            ')' => {
                tokens.push(Token {
                    kind: TokenKind::RParen,
                    position,
                });
                index += 1;
                at_token_start = true;
                continue;
            }
            '"' => {
                let (value, next) = read_quoted(&chars, index)?;
                tokens.push(Token {
                    kind: TokenKind::Quoted(value),
                    position,
                });
                index = next;
                at_token_start = false;
                continue;
            }
            ':' | '=' | '>' | '<' => {
                let (op, next) = read_operator(&chars, index);
                tokens.push(Token {
                    kind: TokenKind::Op(op),
                    position,
                });
                index = next;
                at_token_start = true;
                continue;
            }
            '-' if at_token_start => {
                tokens.push(Token {
                    kind: TokenKind::Minus,
                    position,
                });
                index += 1;
                at_token_start = true;
                continue;
            }
            _ => {}
        }

        let mut word = String::new();
        while index < chars.len() {
            let ch = chars[index];
            if ch.is_whitespace() || matches!(ch, '(' | ')' | '"' | ':' | '=' | '>' | '<') {
                break;
            }
            word.push(ch);
            index += 1;
        }
        if word.is_empty() {
            return Err(SearchSyntaxError::new(position, "无法识别的字符"));
        }
        let kind = match word.to_ascii_uppercase().as_str() {
            "AND" => TokenKind::And,
            "OR" => TokenKind::Or,
            "NOT" => TokenKind::Not,
            _ => TokenKind::Word(word),
        };
        tokens.push(Token { kind, position });
        at_token_start = false;
    }
    Ok(tokens)
}

/// 读取 `"..."`（支持 `\"` 转义），返回内容与下一个下标。
fn read_quoted(chars: &[char], start: usize) -> Result<(String, usize), SearchSyntaxError> {
    let mut value = String::new();
    let mut index = start + 1;
    while index < chars.len() {
        match chars[index] {
            '\\' if index + 1 < chars.len() => {
                value.push(chars[index + 1]);
                index += 2;
            }
            '"' => return Ok((value, index + 1)),
            ch => {
                value.push(ch);
                index += 1;
            }
        }
    }
    Err(SearchSyntaxError::new(start + 1, "引号未闭合"))
}

/// 读取比较运算符（两字符优先），返回运算符与下一个下标。
fn read_operator(chars: &[char], start: usize) -> (CompareOp, usize) {
    let equals_follows = chars.get(start + 1) == Some(&'=');
    match chars[start] {
        '>' if equals_follows => (CompareOp::GreaterEqual, start + 2),
        '<' if equals_follows => (CompareOp::LessEqual, start + 2),
        '>' => (CompareOp::Greater, start + 1),
        '<' => (CompareOp::Less, start + 1),
        '=' => (CompareOp::Equal, start + 1),
        // 调用点只在 `:=><` 上进入本函数，其余情况按“包含”处理
        _ => (CompareOp::Contains, start + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(input: &str) -> Vec<TokenKind> {
        tokenize(input)
            .expect("分词失败")
            .into_iter()
            .map(|token| token.kind)
            .collect()
    }

    #[test]
    fn tokenizes_field_condition() {
        assert_eq!(
            kinds("rating>=4"),
            vec![
                TokenKind::Word("rating".to_string()),
                TokenKind::Op(CompareOp::GreaterEqual),
                TokenKind::Word("4".to_string()),
            ]
        );
    }

    #[test]
    fn tokenizes_keywords_case_insensitively() {
        assert_eq!(
            kinds("read:false and not hasBeenOpened:true"),
            vec![
                TokenKind::Word("read".to_string()),
                TokenKind::Op(CompareOp::Contains),
                TokenKind::Word("false".to_string()),
                TokenKind::And,
                TokenKind::Not,
                TokenKind::Word("hasBeenOpened".to_string()),
                TokenKind::Op(CompareOp::Contains),
                TokenKind::Word("true".to_string()),
            ]
        );
    }

    #[test]
    fn tokenizes_quoted_values_and_parens() {
        assert_eq!(
            kinds("(series:\"Star fall\" OR series:Starfall)"),
            vec![
                TokenKind::LParen,
                TokenKind::Word("series".to_string()),
                TokenKind::Op(CompareOp::Contains),
                TokenKind::Quoted("Star fall".to_string()),
                TokenKind::Or,
                TokenKind::Word("series".to_string()),
                TokenKind::Op(CompareOp::Contains),
                TokenKind::Word("Starfall".to_string()),
                TokenKind::RParen,
            ]
        );
    }

    #[test]
    fn keeps_hyphen_inside_words_but_reads_leading_minus_as_not() {
        assert_eq!(
            kinds("-tag:done spider-man"),
            vec![
                TokenKind::Minus,
                TokenKind::Word("tag".to_string()),
                TokenKind::Op(CompareOp::Contains),
                TokenKind::Word("done".to_string()),
                TokenKind::Word("spider-man".to_string()),
            ]
        );
    }

    #[test]
    fn escapes_quotes_inside_quoted_values() {
        assert_eq!(
            kinds("title:\"a \\\" b\""),
            vec![
                TokenKind::Word("title".to_string()),
                TokenKind::Op(CompareOp::Contains),
                TokenKind::Quoted("a \" b".to_string()),
            ]
        );
    }

    #[test]
    fn reports_unterminated_quote_position() {
        let error = tokenize("series:\"abc").expect_err("应报错");
        assert_eq!(error.position, 8);
        assert!(error.message.contains("引号未闭合"), "{error:?}");
    }

    #[test]
    fn rejects_overlong_queries() {
        let error = tokenize(&"x".repeat(MAX_QUERY_CHARS + 1)).expect_err("应报错");
        assert!(error.message.contains("上限"), "{error:?}");
    }
}
