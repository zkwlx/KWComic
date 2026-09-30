//! 把搜索 AST 编译成**参数化** SQL 片段（见 `docs/05` LIB-10 与 `docs/10` 第 8 节）。
//!
//! 约束：字段名走白名单映射（禁止拼接用户输入）；值一律走 `?N` 绑定；
//! `LIKE` 的 `%` / `_` / `\` 由用户输入时转义并显式声明 `ESCAPE '\'`。
//! 消费方：`query::LibraryStore::search`。

use rusqlite::types::Value;

use crate::search::fields::{FieldKind, FieldSpec};
use crate::search::lexer::{CompareOp, SearchSyntaxError};
use crate::search::parser::{Expr, ParsedQuery};
use unicode_normalization::UnicodeNormalization;

/// 一个文本值的**规范等价**形式（NFC / NFD，去重、保持顺序）。
///
/// 为什么两边都要：macOS 的 `readdir` 给的是 NFD（`ギャル` = `キ` + U+3099），
/// 输入法 / 键盘给的是 NFC，字节不同 → `LIKE` / `=` 都不匹配，日文标题「搜不到」
/// （用户 2026-10-01 反馈）。`COLLATE NOCASE` 只折叠 ASCII 大小写，对组合字符无能为力。
/// 存储侧是哪种规范形式就用哪种变体命中——同一段子串的规范形式只有这两种。
fn canonical_forms(value: &str) -> Vec<String> {
    let nfc: String = value.nfc().collect();
    let nfd: String = value.nfd().collect();
    if nfc == nfd {
        vec![nfc]
    } else {
        vec![nfc, nfd]
    }
}

/// 「某列命中该文本的任一规范形式」条件（`=` 与 `LIKE` 共用，见 [`canonical_forms`]）。
fn text_match(column: &str, patterns: &[String], equal: bool) -> String {
    let (operator, escape) = if equal {
        ("=", "")
    } else {
        ("LIKE", " ESCAPE '\\'")
    };
    let mut clauses: Vec<String> = Vec::with_capacity(patterns.len());
    for pattern in patterns {
        clauses.push(format!(
            "{column} {operator} {pattern}{escape} COLLATE NOCASE"
        ));
    }
    if clauses.len() == 1 {
        clauses.join("")
    } else {
        format!("({})", clauses.join(" OR "))
    }
}

/// 编译产物：WHERE 片段（可含 `AND`/`OR`）+ 按顺序绑定的参数。
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledSearch {
    pub where_sql: String,
    pub params: Vec<Value>,
    /// 整条查询就是一段裸文本时给出原文（供 FTS 相关度排序使用，见 `search::fts`）。
    pub free_text: Option<String>,
}

/// 编译查询；`start_index` 是第一个 `?N` 的序号（与调用方已有参数衔接）。
/// `now_unix` 由 IO 边界传入（`LibraryStore::search`），保证纯逻辑可测。
pub fn compile(
    query: &ParsedQuery,
    start_index: usize,
    now_unix: i64,
) -> Result<CompiledSearch, SearchSyntaxError> {
    match query {
        ParsedQuery::Empty => Ok(CompiledSearch {
            where_sql: "1 = 1".to_string(),
            params: Vec::new(),
            free_text: None,
        }),
        ParsedQuery::Filter(expr) => {
            let free_text = match expr {
                Expr::FreeText { value, .. } => Some(value.clone()),
                _ => None,
            };
            let mut compiler = Compiler {
                next_index: start_index,
                params: Vec::new(),
                now_unix,
            };
            let where_sql = compiler.expr(expr)?;
            Ok(CompiledSearch {
                where_sql,
                params: compiler.params,
                free_text,
            })
        }
    }
}

struct Compiler {
    next_index: usize,
    params: Vec<Value>,
    now_unix: i64,
}

impl Compiler {
    fn expr(&mut self, expr: &Expr) -> Result<String, SearchSyntaxError> {
        match expr {
            Expr::Or(left, right) => Ok(format!("({} OR {})", self.expr(left)?, self.expr(right)?)),
            Expr::And(left, right) => {
                Ok(format!("({} AND {})", self.expr(left)?, self.expr(right)?))
            }
            Expr::Not(inner) => Ok(format!("NOT ({})", self.expr(inner)?)),
            Expr::Condition {
                field,
                op,
                value,
                position,
            } => self.condition(field, *op, value, *position),
            Expr::FreeText { value, .. } => Ok(self.free_text(value)),
        }
    }

    fn condition(
        &mut self,
        field: &'static FieldSpec,
        op: CompareOp,
        value: &str,
        position: usize,
    ) -> Result<String, SearchSyntaxError> {
        match field.kind {
            FieldKind::Text => self.text_condition(field, op, value, position),
            FieldKind::Number => self.number_condition(field, op, value, position),
            FieldKind::Bool => self.bool_condition(field, op, value, position),
            FieldKind::Days => self.days_condition(field, op, value, position),
        }
    }

    fn text_condition(
        &mut self,
        field: &'static FieldSpec,
        op: CompareOp,
        value: &str,
        position: usize,
    ) -> Result<String, SearchSyntaxError> {
        // `list:<kind>` 指向系统默认列表（LIB-17），不走用户阅读列表的名字匹配；
        // 必须在绑定参数之前返回，否则占位符编号会错位
        if field.name == "list" {
            if let Some(clause) = default_list_clause(value) {
                return Ok(clause);
            }
        }
        // 规范等价（NFC / NFD）各绑一个参数：命中任一形式就算命中（见 `canonical_forms`）
        let equal = op == CompareOp::Equal;
        let mut patterns: Vec<String> = Vec::new();
        for form in canonical_forms(value) {
            let bound = if equal { form } else { like_pattern(&form) };
            patterns.push(self.bind(Value::Text(bound)));
        }
        // 标签/列表按名称匹配关联表（见 LIB-10 的特殊字段）
        if field.name == "label" {
            let name_match = text_match("l.name", &patterns, equal);
            return Ok(format!(
                "EXISTS (SELECT 1 FROM comic_label cl JOIN label l ON l.id = cl.label_id
                         WHERE cl.comic_id = c.id AND {name_match})"
            ));
        }
        if field.name == "list" {
            let name_match = text_match("r.name", &patterns, equal);
            return Ok(format!(
                "EXISTS (SELECT 1 FROM comic_reading_list cr JOIN reading_list r ON r.id = cr.reading_list_id
                         WHERE cr.comic_id = c.id AND {name_match})"
            ));
        }
        let Some(column) = text_column(field.name) else {
            return Err(SearchSyntaxError::new(
                position,
                format!("字段 {} 尚未接入（计划 M5）", field.display),
            ));
        };
        Ok(text_match(column, &patterns, equal))
    }

    fn number_condition(
        &mut self,
        field: &'static FieldSpec,
        op: CompareOp,
        value: &str,
        position: usize,
    ) -> Result<String, SearchSyntaxError> {
        let Some(column) = number_column(field.name) else {
            return Err(SearchSyntaxError::new(
                position,
                format!("字段 {} 尚未接入（计划 M5）", field.display),
            ));
        };
        let Some(number) = parse_number(value) else {
            return Err(SearchSyntaxError::new(
                position,
                format!("{} 需要数字", field.display),
            ));
        };
        let placeholder = self.bind(number);
        // 数值字段的 `:` 按“等于”处理（`count:12` 与 `count=12` 等价）
        let operator = if op == CompareOp::Contains {
            "="
        } else {
            op.as_str()
        };
        Ok(format!("{column} {operator} {placeholder}"))
    }

    fn bool_condition(
        &mut self,
        field: &'static FieldSpec,
        op: CompareOp,
        value: &str,
        position: usize,
    ) -> Result<String, SearchSyntaxError> {
        if !matches!(op, CompareOp::Contains | CompareOp::Equal) {
            return Err(SearchSyntaxError::new(
                position,
                format!("{} 只支持 true/false", field.display),
            ));
        }
        let Some(flag) = parse_bool(value) else {
            return Err(SearchSyntaxError::new(
                position,
                format!("{} 需要 true/false", field.display),
            ));
        };
        let Some(column) = bool_column(field.name) else {
            return Err(SearchSyntaxError::new(
                position,
                format!("字段 {} 尚未接入（计划 M5）", field.display),
            ));
        };
        let placeholder = self.bind(Value::Integer(flag));
        Ok(format!("{column} = {placeholder}"))
    }

    /// 日期字段语义为“距今天数”（见 LIB-10 语义规则 3）：
    /// `added<7` = 最近 7 天；`added>30` = 30 天前及更早；`added=7` = 第 7 天那一天。
    fn days_condition(
        &mut self,
        field: &'static FieldSpec,
        op: CompareOp,
        value: &str,
        position: usize,
    ) -> Result<String, SearchSyntaxError> {
        let Some(column) = days_column(field.name) else {
            return Err(SearchSyntaxError::new(
                position,
                format!("字段 {} 尚未接入（计划 M5）", field.display),
            ));
        };
        let Some(days) = parse_number(value).and_then(number_as_days) else {
            return Err(SearchSyntaxError::new(
                position,
                format!("{} 需要天数（数字）", field.display),
            ));
        };
        let day = 86_400_i64;
        match op {
            CompareOp::Contains | CompareOp::Equal => {
                let upper = self.now_unix - days * day;
                let lower = upper - day;
                Ok(format!("({column} >= {lower} AND {column} < {upper})"))
            }
            CompareOp::Less | CompareOp::LessEqual => {
                Ok(format!("{column} >= {}", self.now_unix - days * day))
            }
            CompareOp::Greater | CompareOp::GreaterEqual => {
                Ok(format!("{column} < {}", self.now_unix - days * day))
            }
        }
    }

    /// 裸文本：全字段 `LIKE`（含 CJK 时同样走 `LIKE`，见 docs/03 第 2.5 节；
    /// FTS 排序优化待性能项接入）。
    fn free_text(&mut self, value: &str) -> String {
        // 规范等价（NFC / NFD）各出一份模式，见 `canonical_forms`
        let mut patterns: Vec<String> = Vec::new();
        for form in canonical_forms(value) {
            patterns.push(self.bind(Value::Text(like_pattern(&form))));
        }
        let columns = [
            "c.file_name",
            // 库内相对路径 = 作者/系列/日期这些目录名 + 文件名（用户 2026-10-01 反馈：
            // 很多漫画按目录名找，例如「社保日期」「2026-9-4」，只搜文件名会「搜不到」）
            "c.path",
            "ci.title",
            "ci.series",
            "ci.writer",
            "ci.penciller",
            "ci.inker",
            "ci.colorist",
            "ci.letterer",
            "ci.cover_artist",
            "ci.editor",
            "ci.publisher",
            "ci.genre",
            "ci.summary",
            "ci.notes",
        ];
        let mut clauses: Vec<String> = Vec::with_capacity(columns.len() * patterns.len());
        for column in columns {
            for placeholder in &patterns {
                clauses.push(format!(
                    "{column} LIKE {placeholder} ESCAPE '\\' COLLATE NOCASE"
                ));
            }
        }
        format!("({})", clauses.join(" OR "))
    }

    fn bind(&mut self, value: Value) -> String {
        let placeholder = format!("?{}", self.next_index);
        self.next_index += 1;
        self.params.push(value);
        placeholder
    }
}

/// 文本字段 → 列（白名单，禁止拼接用户输入）。
fn text_column(name: &str) -> Option<&'static str> {
    match name {
        "title" => Some("ci.title"),
        "series" => Some("ci.series"),
        "number" => Some("ci.number"),
        "volume" => Some("ci.volume"),
        "writer" => Some("ci.writer"),
        "penciller" => Some("ci.penciller"),
        "inker" => Some("ci.inker"),
        "colorist" => Some("ci.colorist"),
        "letterer" => Some("ci.letterer"),
        "coverartist" => Some("ci.cover_artist"),
        "editor" => Some("ci.editor"),
        "alternateseries" => Some("ci.alternate_series"),
        "alternatenumber" => Some("ci.alternate_number"),
        "publisher" => Some("ci.publisher"),
        "genre" => Some("ci.genre"),
        "synopsis" => Some("ci.summary"),
        "filename" => Some("c.file_name"),
        // 目录字段按相对路径匹配（当前目录/子目录都能命中）
        "folder" => Some("c.path"),
        _ => None,
    }
}

fn number_column(name: &str) -> Option<&'static str> {
    match name {
        "rating" => Some("ci.rating"),
        "numpages" => Some("COALESCE(ci.num_pages, 0)"),
        "count" => Some("COALESCE(ci.count, 0)"),
        "alternatecount" => Some("COALESCE(ci.alternate_count, 0)"),
        _ => None,
    }
}

fn bool_column(name: &str) -> Option<&'static str> {
    match name {
        "read" => Some("ci.read"),
        "hasbeenopened" => Some("ci.has_been_opened"),
        _ => None,
    }
}

fn days_column(name: &str) -> Option<&'static str> {
    match name {
        "added" => Some("c.added"),
        "lasttimeopened" => Some("ci.last_time_opened"),
        _ => None,
    }
}

/// `LIKE` 模式：转义 `\`、`%`、`_` 后包上 `%`。
fn like_pattern(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 2);
    escaped.push('%');
    for ch in value.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('%');
    escaped
}

/// 数值统一绑成 INTEGER（整数）或 REAL（小数），便于 SQLite 比较。
fn parse_number(value: &str) -> Option<Value> {
    if let Ok(integer) = value.parse::<i64>() {
        return Some(Value::Integer(integer));
    }
    value.parse::<f64>().ok().map(Value::Real)
}

/// 天数必须是整数值（小数天数没有语义）。
fn number_as_days(value: Value) -> Option<i64> {
    match value {
        Value::Integer(days) => Some(days),
        Value::Real(days) if days.fract() == 0.0 => Some(days as i64),
        _ => None,
    }
}

/// 系统默认列表（LIB-17）→ WHERE 片段；不是系统列表时返回 `None`（交给用户阅读列表匹配）。
fn default_list_clause(value: &str) -> Option<String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "favorites" => Some(
            "EXISTS (SELECT 1 FROM comic_default_list cdl
                      WHERE cdl.comic_id = c.id AND cdl.default_list_id = 1)"
                .to_string(),
        ),
        "continue_reading" | "in_progress" => {
            Some("(ci.has_been_opened = 1 AND ci.read = 0)".to_string())
        }
        "unread" => Some("(ci.has_been_opened = 0)".to_string()),
        "recent" => Some("(c.added >= strftime('%s','now') - 7*86400)".to_string()),
        _ => None,
    }
}

fn parse_bool(value: &str) -> Option<i64> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Some(1),
        "false" | "no" | "0" => Some(0),
        _ => None,
    }
}
