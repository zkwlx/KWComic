//! 搜索查询的语法分析（递归下降，见 `docs/05` LIB-10 的语法定义）。
//!
//! 输入：`lexer::tokenize` 的记号流；输出：AST（`ParsedQuery`）。
//! 消费方：`search::sql`（编译成参数化 SQL）。

use crate::search::fields::{FieldSpec, find_field};
use crate::search::lexer::{CompareOp, SearchSyntaxError, Token, TokenKind, tokenize};

/// 语法树。
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    /// 字段条件（`rating>=4`、`series:Starfall`…）。
    Condition {
        field: &'static FieldSpec,
        op: CompareOp,
        value: String,
        position: usize,
    },
    /// 无字段名的裸文本 → 全字段搜索。
    FreeText {
        value: String,
        position: usize,
    },
}

/// 解析结果：空查询表示无过滤。
#[derive(Debug, Clone, PartialEq)]
pub enum ParsedQuery {
    Empty,
    Filter(Expr),
}

/// 解析查询串（空串 → `ParsedQuery::Empty`）。
pub fn parse(input: &str) -> Result<ParsedQuery, SearchSyntaxError> {
    if input.trim().is_empty() {
        return Ok(ParsedQuery::Empty);
    }
    let mut parser = Parser {
        tokens: tokenize(input)?,
        index: 0,
        input_length: input.chars().count(),
    };
    let expr = parser.parse_or()?;
    if let Some(token) = parser.peek() {
        return Err(SearchSyntaxError::new(
            token.position,
            format!("多余的内容：{}", describe_token(&token.kind)),
        ));
    }
    Ok(ParsedQuery::Filter(expr))
}

struct Parser {
    tokens: Vec<Token>,
    index: usize,
    input_length: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.index).cloned();
        if token.is_some() {
            self.index += 1;
        }
        token
    }

    /// 查询末尾的位置（用于“缺少取值”这类错误）。
    fn end_position(&self) -> usize {
        self.tokens
            .last()
            .map(|token| token.position + 1)
            .unwrap_or(self.input_length.max(1))
    }

    fn parse_or(&mut self) -> Result<Expr, SearchSyntaxError> {
        let mut left = self.parse_and()?;
        while matches!(self.peek().map(|token| &token.kind), Some(TokenKind::Or)) {
            self.next();
            if !self.starts_primary() {
                return Err(SearchSyntaxError::new(
                    self.end_position(),
                    "OR 后面缺少条件",
                ));
            }
            let right = self.parse_and()?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, SearchSyntaxError> {
        let mut left = self.parse_not()?;
        loop {
            match self.peek().map(|token| &token.kind) {
                // 显式 AND：必须跟着一个条件
                Some(TokenKind::And) => {
                    let position = self
                        .peek()
                        .map_or(self.end_position(), |token| token.position);
                    self.next();
                    if !self.starts_primary() {
                        return Err(SearchSyntaxError::new(position, "AND 后面缺少条件"));
                    }
                    let right = self.parse_not()?;
                    left = Expr::And(Box::new(left), Box::new(right));
                }
                // 空格等同 AND：下一个记号能开启条件就继续
                Some(_) if self.starts_primary() => {
                    let right = self.parse_not()?;
                    left = Expr::And(Box::new(left), Box::new(right));
                }
                _ => return Ok(left),
            }
        }
    }

    fn parse_not(&mut self) -> Result<Expr, SearchSyntaxError> {
        let negated = matches!(
            self.peek().map(|token| &token.kind),
            Some(TokenKind::Not) | Some(TokenKind::Minus)
        );
        if negated {
            let position = self
                .peek()
                .map_or(self.end_position(), |token| token.position);
            self.next();
            if !self.starts_primary() {
                return Err(SearchSyntaxError::new(position, "NOT 后面缺少条件"));
            }
            let inner = self.parse_not()?;
            return Ok(Expr::Not(Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Expr, SearchSyntaxError> {
        let Some(token) = self.next() else {
            return Err(SearchSyntaxError::new(self.end_position(), "缺少条件"));
        };
        match token.kind {
            TokenKind::LParen => self.parse_group(token.position),
            TokenKind::RParen => Err(SearchSyntaxError::new(token.position, "多余的右括号")),
            TokenKind::Word(word) => self.parse_word(word, token.position),
            TokenKind::Quoted(value) => Ok(Expr::FreeText {
                value,
                position: token.position,
            }),
            TokenKind::Op(op) => Err(SearchSyntaxError::new(
                token.position,
                format!("运算符 {} 前面缺少字段名", op.as_str()),
            )),
            other => Err(SearchSyntaxError::new(
                token.position,
                format!("{} 不能作为条件", describe_token(&other)),
            )),
        }
    }

    fn parse_group(&mut self, position: usize) -> Result<Expr, SearchSyntaxError> {
        if matches!(
            self.peek().map(|token| &token.kind),
            Some(TokenKind::RParen)
        ) {
            return Err(SearchSyntaxError::new(position, "括号内不能为空"));
        }
        let inner = self.parse_or()?;
        match self.peek().map(|token| &token.kind) {
            Some(TokenKind::RParen) => {
                self.next();
                Ok(inner)
            }
            _ => Err(SearchSyntaxError::new(self.end_position(), "括号未闭合")),
        }
    }

    fn parse_word(&mut self, word: String, position: usize) -> Result<Expr, SearchSyntaxError> {
        let Some(op) = self.peek_operator() else {
            return Ok(Expr::FreeText {
                value: word,
                position,
            });
        };
        self.next();
        let Some(field) = find_field(&word) else {
            return Err(SearchSyntaxError::new(
                position,
                format!("未知字段：{word}"),
            ));
        };
        if !field.supported {
            return Err(SearchSyntaxError::new(
                position,
                format!("字段 {} 尚未接入（计划 M5）", field.display),
            ));
        }
        let value = match self.next() {
            Some(Token {
                kind: TokenKind::Word(value) | TokenKind::Quoted(value),
                ..
            }) => value,
            Some(token) => {
                return Err(SearchSyntaxError::new(
                    token.position,
                    format!("{} 后面缺少取值", field.display),
                ));
            }
            None => {
                return Err(SearchSyntaxError::new(
                    self.end_position(),
                    format!("{} 后面缺少取值", field.display),
                ));
            }
        };
        Ok(Expr::Condition {
            field,
            op,
            value,
            position,
        })
    }

    fn peek_operator(&self) -> Option<CompareOp> {
        match self.peek().map(|token| &token.kind) {
            Some(TokenKind::Op(op)) => Some(*op),
            _ => None,
        }
    }

    /// 下一个记号能否开启一个条件（隐式 AND 与错误提示共用）。
    fn starts_primary(&self) -> bool {
        matches!(
            self.peek().map(|token| &token.kind),
            Some(TokenKind::Word(_))
                | Some(TokenKind::Quoted(_))
                | Some(TokenKind::LParen)
                | Some(TokenKind::Not)
                | Some(TokenKind::Minus)
        )
    }
}

fn describe_token(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Word(word) => format!("“{word}”"),
        TokenKind::Quoted(value) => format!("“{value}”"),
        TokenKind::Op(op) => format!("“{}”", op.as_str()),
        TokenKind::LParen => "“（”".to_string(),
        TokenKind::RParen => "“）”".to_string(),
        TokenKind::And => "AND".to_string(),
        TokenKind::Or => "OR".to_string(),
        TokenKind::Not => "NOT".to_string(),
        TokenKind::Minus => "“-”".to_string(),
    }
}
