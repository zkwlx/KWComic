//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：网格模型构造（行 / 卡片 / 副标题）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::lifecycle::*;
#[allow(unused_imports)]
use super::metadata::*;
#[allow(unused_imports)]
use super::refresh::*;
#[allow(unused_imports)]
use super::scan::*;
#[allow(unused_imports)]
use super::selection::*;
#[allow(unused_imports)]
use super::sidebar::*;
#[allow(unused_imports)]
use super::stats::*;
#[allow(unused_imports)]
use super::status::*;
#[allow(unused_imports)]
use super::taxonomy::*;
#[allow(unused_imports)]
use super::view::*;
use super::*;

/// 把查询结果写进 Slint 模型（必须在 UI 线程调用）。
pub(super) fn push_rows(ui: &AppWindow, inner: &Arc<Inner>, rows: Vec<ComicRow>) {
    // 当前是否为某个阅读列表视图（LIB-16）：决定「按当前顺序保存列表顺序」按钮的显隐
    if let Ok(query) = inner.query.lock() {
        ui.set_current_list_id(query.list_id.map_or(-1, |id| id as i32));
        ui.set_current_list_name(slint::SharedString::from(if query.list_id.is_some() {
            query.view_title.clone()
        } else {
            String::new()
        }));
    }
    let mut index = HashMap::with_capacity(rows.len());
    let selected = inner
        .selected_ids
        .lock()
        .map(|set| set.clone())
        .unwrap_or_default();
    let cards: Vec<ComicCardData> = rows
        .iter()
        .enumerate()
        .map(|(position, row)| {
            index.insert(row.id, position);
            card_from_row(row, cached_cover(inner, row.id), selected.contains(&row.id))
        })
        .collect();
    let total = cards.len() as i32;
    if let Ok(mut slot) = inner.card_index.lock() {
        *slot = index;
    }
    if let Ok(mut slot) = inner.results.lock() {
        *slot = rows;
    }
    ui.set_total_count(total);
    ui.set_comics(ModelRc::new(VecModel::from(cards)));
    rebuild_rows(ui);
}

pub(super) fn card_from_row(row: &ComicRow, cover: Option<Image>, selected: bool) -> ComicCardData {
    let progress = if row.page_count > 0 {
        (row.current_page as f32 / row.page_count as f32).clamp(0.0, 1.0)
    } else if row.read {
        1.0
    } else {
        0.0
    };
    let has_cover = cover.is_some();
    ComicCardData {
        id: row.id as i32,
        title: SharedString::from(if row.title.trim().is_empty() {
            util::strip_extension(&row.file_name)
        } else {
            row.title.clone()
        }),
        subtitle: SharedString::from(subtitle_of(row)),
        cover: cover.unwrap_or_default(),
        has_cover,
        page_count: row.page_count as i32,
        current_page: row.current_page as i32,
        progress,
        read: row.read,
        favorite: row.favorite,
        rating: row.rating as f32,
        size_text: SharedString::from(util::format_bytes(row.size_bytes)),
        missing: row.missing,
        selected,
    }
}

/// 卡片副标题（标题下面那一行）：`页数 · 文件大小 · 阅读进度 · 评分`。
///
/// 2026-09-30（用户反馈）：这些信息原来一份在悬停半透明浮层、一份散在别处，既重复又把封面糊住；
/// 现在统一成标题下面的一行。系列/期号不再进副标题——标题通常已含，信息面板里有完整元数据。
pub(super) fn subtitle_of(row: &ComicRow) -> String {
    let mut parts: Vec<String> = Vec::new();
    if row.page_count > 0 {
        parts.push(crate::tr!("{} 页", row.page_count));
    }
    parts.push(util::format_bytes(row.size_bytes));
    if row.read {
        parts.push(crate::tr!("已读完").to_string());
    } else if row.page_count > 1 && row.current_page > 1 {
        let percent = ((row.current_page as f32 / row.page_count as f32) * 100.0).round() as i32;
        parts.push(crate::tr!("已读 {}%", percent));
    } else {
        parts.push(crate::tr!("未读").to_string());
    }
    if row.rating > 0.01 {
        let stars = if row.rating.fract().abs() < 0.05 {
            format!("{:.0}", row.rating)
        } else {
            format!("{:.1}", row.rating)
        };
        parts.push(crate::tr!("★ {}", stars));
    }
    parts.join(" · ")
}

/// ListView 的行模型：`[0, 1, …, 行数-1]`。
pub(super) fn rebuild_rows(ui: &AppWindow) {
    let comics = ui.get_comics().row_count();
    let columns = ui.get_columns().max(1) as usize;
    let rows = comics.div_ceil(columns);
    let model: Vec<i32> = (0..rows as i32).collect();
    ui.set_rows(ModelRc::new(VecModel::from(model)));
}
