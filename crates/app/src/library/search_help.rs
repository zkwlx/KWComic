//! 搜索语法帮助（`docs/05` LIB-10）：把 core 的字段白名单转成对话框行。
//!
//! 数据来源：`comic_library_core::SEARCH_FIELDS`（字段名 / 类型 / 分组 / 示例，47 条闭集）——
//! 不在界面层再抄一份，core 加字段时对话框自动跟上。
//! 消费方：`library::app` 把它写进 `AppWindow.search-help-rows`，对话框在
//! `ui/library-dialogs.slint` 里渲染，点「用这个例子」回填搜索框。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::SearchHelpRow;

/// 字段类型 → 展示文案（帮助表里显示在字段名后面）。
fn kind_label(kind: comic_library_core::SearchFieldKind) -> String {
    match kind {
        comic_library_core::SearchFieldKind::Text => crate::tr!("文本"),
        comic_library_core::SearchFieldKind::Number => crate::tr!("数值"),
        comic_library_core::SearchFieldKind::Bool => crate::tr!("布尔"),
        comic_library_core::SearchFieldKind::Days => crate::tr!("距今天数"),
    }
}

/// 帮助对话框的行模型（顺序与 core 的字段表一致：常规 → 创作 → 剧情 → 出版 → 阅读与文件）。
pub fn rows() -> Vec<SearchHelpRow> {
    comic_library_core::SEARCH_FIELDS
        .iter()
        .map(|field| SearchHelpRow {
            name: slint::SharedString::from(field.display),
            kind: slint::SharedString::from(kind_label(field.kind)),
            category: slint::SharedString::from(field.category),
            example: slint::SharedString::from(field.example),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_cover_core_fields_and_carry_examples() {
        let rows = rows();
        assert_eq!(rows.len(), comic_library_core::SEARCH_FIELDS.len());
        assert!(
            rows.iter()
                .all(|row| !row.name.is_empty() && !row.example.is_empty())
        );
        // 抽查几个用户最常用的字段确实在表里（防止 core 改名后帮助页悄悄失效）
        for name in [
            "title", "series", "rating", "read", "added", "filename", "folder",
        ] {
            assert!(
                rows.iter().any(|row| row.name.as_str() == name),
                "帮助表里应有 {name}"
            );
        }
    }
}
