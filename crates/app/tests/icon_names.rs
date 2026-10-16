//! 图标名必须都在统一图标集里（`crates/app/ui/icons.slint` 的 `Icons.of`）。
//!
//! `ToolButton` / `MenuItem` 的 `icon` 属性是字符串名（空串 = 不留图标位），写错名字不会编译报错、
//! 只会静默变成空白——这个测试把 `.slint` 里出现的名字与 `Icons.of` 登记的名字比对，
//! 少登记一个就失败（2026-10-01 统一图标集时加的门禁）。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

/// 图标集定义 + 全部界面源码（编译期嵌进测试二进制，跑测试不需要工作目录）。
const ICONS_SLINT: &str = include_str!("../ui/icons.slint");
const UI_SOURCES: &[(&str, &str)] = &[
    ("app.slint", include_str!("../ui/app.slint")),
    ("app-dialogs.slint", include_str!("../ui/app-dialogs.slint")),
    ("card.slint", include_str!("../ui/card.slint")),
    (
        "folder-dialogs.slint",
        include_str!("../ui/folder-dialogs.slint"),
    ),
    ("inspector.slint", include_str!("../ui/inspector.slint")),
    (
        "library-body.slint",
        include_str!("../ui/library-body.slint"),
    ),
    (
        "library-dialogs.slint",
        include_str!("../ui/library-dialogs.slint"),
    ),
    (
        "library-lifecycle-dialogs.slint",
        include_str!("../ui/library-lifecycle-dialogs.slint"),
    ),
    (
        "library-toolbar.slint",
        include_str!("../ui/library-toolbar.slint"),
    ),
    ("menu.slint", include_str!("../ui/menu.slint")),
    (
        "duplicates-window.slint",
        include_str!("../ui/duplicates-window.slint"),
    ),
    (
        "library-delete-confirm.slint",
        include_str!("../ui/library-delete-confirm.slint"),
    ),
    (
        "maintenance-dialogs.slint",
        include_str!("../ui/maintenance-dialogs.slint"),
    ),
    (
        "tidy-dialogs.slint",
        include_str!("../ui/tidy-dialogs.slint"),
    ),
    ("reader.slint", include_str!("../ui/reader.slint")),
    (
        "reader-adjust-panel.slint",
        include_str!("../ui/reader-adjust-panel.slint"),
    ),
    (
        "reader-bookmarks-dialog.slint",
        include_str!("../ui/reader-bookmarks-dialog.slint"),
    ),
    (
        "reader-bottom-bar.slint",
        include_str!("../ui/reader-bottom-bar.slint"),
    ),
    (
        "reader-empty-state.slint",
        include_str!("../ui/reader-empty-state.slint"),
    ),
    (
        "reader-export-dialog.slint",
        include_str!("../ui/reader-export-dialog.slint"),
    ),
    ("reader-help.slint", include_str!("../ui/reader-help.slint")),
    (
        "reader-thumbnails.slint",
        include_str!("../ui/reader-thumbnails.slint"),
    ),
    (
        "reader-tile-board.slint",
        include_str!("../ui/reader-tile-board.slint"),
    ),
    (
        "reader-toolbar.slint",
        include_str!("../ui/reader-toolbar.slint"),
    ),
    ("sidebar.slint", include_str!("../ui/sidebar.slint")),
    ("widgets.slint", include_str!("../ui/widgets.slint")),
];

/// `Icons.of` 里登记的名字（`if (name == "x")` 分支）。
fn registered_names() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in ICONS_SLINT.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("if (name == \"") else {
            continue;
        };
        let Some(name) = rest.split('"').next() else {
            continue;
        };
        if !name.is_empty() {
            names.insert(name.to_string());
        }
    }
    names
}

/// 源码里出现的图标名：`icon: "x"` 与 `icon: <cond> ? "x" : ""` 这类三元表达式。
fn used_names(source: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in source.lines() {
        let line = line.trim();
        if line.starts_with("//") || !line.starts_with("icon:") {
            continue;
        }
        // 抠出这一行里所有 "..." 字面量（三元 / 常量都覆盖）
        let mut rest = line;
        while let Some(start) = rest.find('"') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('"') else { break };
            let name = &after[..end];
            if !name.is_empty() {
                names.insert(name.to_string());
            }
            rest = &after[end + 1..];
        }
    }
    names
}

#[test]
fn every_icon_name_is_registered() {
    let registered = registered_names();
    assert!(
        registered.len() >= 60,
        "图标集应至少有 60 个名字（抠取失效？实际 {}）",
        registered.len()
    );
    let mut unknown: BTreeSet<String> = BTreeSet::new();
    for (file, source) in UI_SOURCES {
        for name in used_names(source) {
            if !registered.contains(&name) {
                unknown.insert(format!("{file}: {name}"));
            }
        }
    }
    assert!(
        unknown.is_empty(),
        "这些 icon 名字没有登记在 icons.slint 的 Icons.of 里：{unknown:?}"
    );
}
