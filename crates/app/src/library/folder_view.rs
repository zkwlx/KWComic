//! 库内目录操作（LIB-33）与拖入导入（LIB-08）的展示层：把 core 的结果翻成界面文案。
//!
//! 数据来源：`comic_library_core::{ImportResult, FolderNode}`。
//! 消费方：`library/app/folders.rs`（toast / 确认框 / 对话框标题）。
//! 纯函数：不碰文件系统与设置，便于单测。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_library_core::ImportResult;

/// 拖入导入的结果文案（LIB-08）：成功数与跳过数分开说，跳过明细留给日志。
pub fn import_summary_text(result: &ImportResult) -> String {
    match (result.imported, result.skipped.len()) {
        (0, 0) => crate::tr!("没有可导入的文件").to_string(),
        (0, skipped) => crate::tr!(
            "没有导入任何文件（跳过 {} 个不支持或读取失败的项）",
            skipped
        ),
        (imported, 0) => crate::tr!("已导入 {} 个文件，正在更新库…", imported),
        (imported, skipped) => {
            crate::tr!(
                "已导入 {} 个文件 · 跳过 {} 个，正在更新库…",
                imported,
                skipped,
            )
        }
    }
}

/// 目录编辑对话框的标题：新建（在某个父目录下）或重命名。
pub fn folder_edit_title(rename: bool, parent_name: Option<&str>) -> String {
    if rename {
        return crate::tr!("重命名目录").to_string();
    }
    match parent_name {
        Some(name) if !name.is_empty() => crate::tr!("在「{}」下新建目录", name),
        _ => crate::tr!("在库根新建目录").to_string(),
    }
}

/// 删除目录的二次确认文案（LIB-33）：整棵树移入废纸篓，库记录一并移除。
pub fn folder_delete_confirm_text(name: &str, comics: u32) -> String {
    crate::tr!(
        "删除目录「{}」？目录与子目录会移入废纸篓，库记录一并移除（{} 部漫画）；\
         文件可从废纸篓恢复，重新扫描可再次入库。",
        name,
        comics,
    )
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{folder_delete_confirm_text, folder_edit_title, import_summary_text};
    use comic_library_core::ImportResult;

    #[test]
    fn import_summary_covers_all_four_outcomes() {
        assert_eq!(
            import_summary_text(&ImportResult::default()),
            "没有可导入的文件"
        );
        assert_eq!(
            import_summary_text(&ImportResult {
                imported: 0,
                skipped: vec!["a.txt（不是支持的漫画格式）".to_string()],
            }),
            "没有导入任何文件（跳过 1 个不支持或读取失败的项）"
        );
        assert_eq!(
            import_summary_text(&ImportResult {
                imported: 3,
                skipped: Vec::new(),
            }),
            "已导入 3 个文件，正在更新库…"
        );
        assert_eq!(
            import_summary_text(&ImportResult {
                imported: 2,
                skipped: vec!["b.txt（不是支持的漫画格式）".to_string()],
            }),
            "已导入 2 个文件 · 跳过 1 个，正在更新库…"
        );
    }

    #[test]
    fn folder_edit_title_names_the_parent() {
        assert_eq!(folder_edit_title(true, Some("连载")), "重命名目录");
        assert_eq!(
            folder_edit_title(false, Some("连载")),
            "在「连载」下新建目录"
        );
        assert_eq!(folder_edit_title(false, None), "在库根新建目录");
        assert_eq!(folder_edit_title(false, Some("")), "在库根新建目录");
    }

    #[test]
    fn folder_delete_confirm_mentions_comic_count_and_trash() {
        let text = folder_delete_confirm_text("连载", 12);
        assert!(text.contains("连载"), "{text}");
        assert!(text.contains("12"), "{text}");
        assert!(text.contains("废纸篓"), "{text}");
    }
}
