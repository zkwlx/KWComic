//! 阅读器：右键菜单必须与顶部菜单一一对应（用户 2026-10-01 要求「顶部菜单的内容也放进右键菜单」）。
//!
//! Slint 的 `MenuBar` 与 `ContextMenuArea` 各自需要声明 `Menu` 树，没法引用同一份定义，
//! 所以两份清单在源码里必然重复。这个测试把两份 `MenuItem` 的标题集合抠出来比对：
//! 顶部菜单加了新条目、而右键菜单没跟上（或反过来），这里就会失败，提交信息里也会看到。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

/// 顶部菜单（`MenuBar`）与右键菜单（`ContextMenuArea`）各自所在的源码。
const MENU_BAR: &str = include_str!("../ui/reader.slint");
const CONTEXT_MENU: &str = include_str!("../ui/reader-context-menu.slint");

/// 抠出所有 `MenuItem` 的标题（去重；子菜单自身的标题不算——右键菜单是压平的一份列表）。
fn menu_titles(source: &str) -> BTreeSet<String> {
    let mut titles = BTreeSet::new();
    let mut in_item = false;
    for line in source.lines() {
        let line = line.trim();
        if line == "MenuItem {" {
            in_item = true;
            continue;
        }
        if line == "Menu {" || line == "MenuSeparator {}" {
            // 子菜单 / 分隔线：后面跟的 title 属于子菜单，不是菜单项
            in_item = false;
            continue;
        }
        if !in_item {
            continue;
        }
        let Some(rest) = line.strip_prefix("title: @tr(\"") else {
            continue;
        };
        let Some(title) = rest.split("\")").next() else {
            continue;
        };
        titles.insert(title.to_string());
        in_item = false;
    }
    titles
}

#[test]
fn context_menu_mirrors_the_menu_bar() {
    let top = menu_titles(MENU_BAR);
    let context = menu_titles(CONTEXT_MENU);
    assert!(
        top.len() >= 30,
        "顶部菜单应至少 30 条（抠取失效？实际 {top:?}）"
    );
    let missing: Vec<&String> = top.difference(&context).collect();
    let extra: Vec<&String> = context.difference(&top).collect();
    assert!(
        missing.is_empty(),
        "右键菜单缺少顶部菜单里的条目：{missing:?}\n（改顶部菜单时同步 crates/app/ui/reader-context-menu.slint）"
    );
    assert!(
        extra.is_empty(),
        "右键菜单多出顶部菜单没有的条目：{extra:?}"
    );
}
