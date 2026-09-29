//! 搜索语法引擎（见 `docs/05` LIB-10）：词法 → AST → 参数化 SQL。
//!
//! 数据来源：用户输入的查询串；消费方：`query::LibraryStore::search` 与语法帮助对话框。
//! 纯逻辑层：不读时钟、不碰数据库（`now_unix` 由调用方从 IO 边界传入）。

pub mod fields;
pub mod fts;
pub mod lexer;
pub mod parser;
pub mod sql;

#[cfg(test)]
mod tests;

pub use fields::{FIELDS, FieldKind, FieldSpec, find_field};
pub use lexer::{MAX_QUERY_CHARS, SearchSyntaxError};
pub use parser::{ParsedQuery, parse};
pub use sql::{CompiledSearch, compile};

/// 把查询串编译成 SQL 片段（空查询 → `1 = 1`，无参数）。
pub fn compile_query(
    keyword: &str,
    start_index: usize,
    now_unix: i64,
) -> Result<CompiledSearch, SearchSyntaxError> {
    let parsed = parse(keyword)?;
    compile(&parsed, start_index, now_unix)
}
