//! 智能列表对话框的展示层：core 的 `SmartList` → `ui/types.slint` 的行结构。
//!
//! 数据来源：`crates/app/src/library/app/smart_lists.rs` 的缓存（库内设置 `smartLists`）。
//! 被谁消费：`ui/smartlist-dialogs.slint`。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_library_core::SmartList;

use crate::SmartListRow;

/// 智能列表 → 对话框行（名称 + 查询原文）。
pub fn rows(lists: &[SmartList]) -> Vec<SmartListRow> {
    lists
        .iter()
        .map(|list| SmartListRow {
            name: list.name.clone().into(),
            query: list.query.clone().into(),
        })
        .collect()
}
