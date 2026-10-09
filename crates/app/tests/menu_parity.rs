//! 阅读器右键菜单（`reader-context-menu.slint`）与顶部菜单的关系。
//!
//! 历史：2026-10-01 用户要求「顶部菜单的内容也放进右键菜单」，于是做成与顶部菜单
//! **一一对应**的 34 项平铺清单，由这个测试守一致性。
//! 2026-10-04 用户反馈「太长了，有的没用、有的没必要放这里」（全屏下右键是找入口的
//! 主要方式，34 项要翻半天）——口径改成**精选子集**：
//!
//! 1. 右键项必须与顶部菜单**同名**（标题逐字一致，避免两处漂移/自造条目）；
//! 2. 数量有上限（[`CONTEXT_MAX_ITEMS`]）：防止下次又顺手加回去；
//! 3. 关键项必须在（[`CONTEXT_REQUIRED`]）：导航、目录、适配、旋转、书签、保存、放大镜。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

/// 顶部菜单（`MenuBar`）与右键菜单（`ContextMenuArea`）各自所在的源码。
const MENU_BAR: &str = include_str!("../ui/reader.slint");
const CONTEXT_MENU: &str = include_str!("../ui/reader-context-menu.slint");

/// 右键菜单上限（按源码里的**静态**条数算，含只在全屏时出现的那两项）：远超这个数
/// 就说明又在往里面塞功能了。当前：常驻 13 项 + 全屏专属 2 项（全屏 / 显示/隐藏工具栏）= 15
/// （2026-10-09 加「标记本页为跨页」——当前页动作符合收录口径，上限从 14 提到 15；
/// 再加东西要先合并 / 移出旧项）。
const CONTEXT_MAX_ITEMS: usize = 15;

/// 必须保留的项（标题与顶部菜单逐字一致）。
const CONTEXT_REQUIRED: [&str; 11] = [
    "上一部漫画",
    "下一部漫画",
    "跳转到页…",
    "缩略图流",
    "目录",
    "适配整页",
    "适配宽度",
    "旋转本页（R / ⇧R）",
    "放大镜",
    "书签对话框…",
    "保存当前页…",
];

/// 抠出所有 `MenuItem` 的标题（去重；子菜单自身的标题不算）。
fn menu_titles(source: &str) -> BTreeSet<String> {
    let mut titles = BTreeSet::new();
    let mut in_item = false;
    for line in source.lines() {
        let line = line.trim();
        // 条件实例化写成 `if (cond): MenuItem {`，所以按后缀判断（2026-10-04：全屏出口那一项）
        if line.ends_with("MenuItem {") {
            in_item = true;
            continue;
        }
        if line.ends_with("Menu {") || line.contains("MenuSeparator {}") {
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
fn context_menu_is_a_curated_subset_of_the_menu_bar() {
    let top = menu_titles(MENU_BAR);
    let context = menu_titles(CONTEXT_MENU);
    assert!(
        top.len() >= 30,
        "顶部菜单应至少 30 条（抠取失效？实际 {top:?}）"
    );

    // 1. 不许自造 / 拼错标题：右键项必须是顶部菜单里存在的标题
    let invented: Vec<&String> = context.difference(&top).collect();
    assert!(
        invented.is_empty(),
        "右键菜单出现了顶部菜单没有的条目：{invented:?}\n（标题要与顶部菜单逐字一致）"
    );

    // 2. 不许再膨胀（2026-10-04 用户反馈「太长了」）
    assert!(
        context.len() <= CONTEXT_MAX_ITEMS,
        "右键菜单 {} 项，超过上限 {CONTEXT_MAX_ITEMS}：{} —— 与页面上下文无关的动作请留在顶部菜单 / 工具栏",
        context.len(),
        context.iter().cloned().collect::<Vec<_>>().join(" / ")
    );

    // 3. 关键项必须在
    let missing: Vec<&str> = CONTEXT_REQUIRED
        .iter()
        .copied()
        .filter(|title| !context.contains(*title))
        .collect();
    assert!(missing.is_empty(), "右键菜单缺少关键项：{missing:?}");
}
