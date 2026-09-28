//! 每库偏好（`docs/05` LIB-11）：排序键与方向的持久化映射。
//!
//! 数据来源：`library_settings` 表的 `sortKey` / `sortDirection`（键名与 Tauri 版一致，
//! 见 `rust/apps/library/src/lib.rs` 的 `library_sort_preference`）。
//! 被谁消费：书库打开库时恢复排序、排序变化时写回。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_library_core::{SortDirection, SortKey};

/// 排序键 → 存储用的名字（与 Tauri 版 `library_set_sort_preference` 完全相同）。
pub fn sort_key_name(key: SortKey) -> &'static str {
    match key {
        SortKey::FileName => "fileName",
        SortKey::Title => "title",
        SortKey::Series => "series",
        SortKey::Number => "number",
        SortKey::Volume => "volume",
        SortKey::Publisher => "publisher",
        SortKey::Year => "year",
        SortKey::Rating => "rating",
        SortKey::PageCount => "pageCount",
        SortKey::Size => "size",
        SortKey::Added => "added",
        SortKey::LastOpened => "lastOpened",
    }
}

/// 存储里的名字 → 排序键（未知值回退到文件名，与 Tauri 版一致）。
pub fn sort_key_from_name(name: &str) -> SortKey {
    match name {
        "title" => SortKey::Title,
        "series" => SortKey::Series,
        "number" => SortKey::Number,
        "volume" => SortKey::Volume,
        "publisher" => SortKey::Publisher,
        "year" => SortKey::Year,
        "rating" => SortKey::Rating,
        "pageCount" => SortKey::PageCount,
        "size" => SortKey::Size,
        "added" => SortKey::Added,
        "lastOpened" => SortKey::LastOpened,
        _ => SortKey::FileName,
    }
}

pub fn sort_direction_name(direction: SortDirection) -> &'static str {
    match direction {
        SortDirection::Asc => "asc",
        SortDirection::Desc => "desc",
    }
}

pub fn sort_direction_from_name(name: &str) -> SortDirection {
    match name {
        "desc" => SortDirection::Desc,
        _ => SortDirection::Asc,
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    const ALL_KEYS: [SortKey; 12] = [
        SortKey::FileName,
        SortKey::Title,
        SortKey::Series,
        SortKey::Number,
        SortKey::Volume,
        SortKey::Publisher,
        SortKey::Year,
        SortKey::Rating,
        SortKey::PageCount,
        SortKey::Size,
        SortKey::Added,
        SortKey::LastOpened,
    ];

    #[test]
    fn sort_keys_round_trip() {
        for key in ALL_KEYS {
            assert_eq!(sort_key_from_name(sort_key_name(key)), key);
        }
        assert_eq!(sort_key_from_name("未知"), SortKey::FileName, "未知值回退");
    }

    #[test]
    fn directions_round_trip() {
        assert_eq!(sort_direction_from_name("desc"), SortDirection::Desc);
        assert_eq!(sort_direction_from_name("asc"), SortDirection::Asc);
        assert_eq!(sort_direction_from_name("bogus"), SortDirection::Asc);
    }
}
