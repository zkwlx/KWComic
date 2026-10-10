//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：网格 / 列表模型构造
//! （行 / 卡片 / 副标题）与列表模式的键盘导航。
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

/// 系列详情页头部的封面墙显示前几卷（太多占地方，网格本身就是完整封面墙）。
const SERIES_COVER_WALL: usize = 6;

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
            card_from_row(
                row,
                cached_cover(inner, row.id, inner.card_cover_kind()),
                selected.contains(&row.id),
            )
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
    let stored = inner
        .results
        .lock()
        .map(|slot| slot.clone())
        .unwrap_or_default();
    push_series_header(ui, inner, &stored);
}

/// 系列详情页头部（`docs/17` #2）：选中侧栏「系列」某一条时推汇总 + 前几卷封面墙。
///
/// 汇总取缓存里的 `SeriesSummary`（`refresh_all_async` 刷新）；封面复用网格的卡片封面缓存
/// （同一把 `CoverKind::Card`），没解码好的先占位再请求——网格自己也会请求同一张，去重在
/// `pending_covers` 里做。
fn push_series_header(ui: &AppWindow, inner: &Arc<Inner>, rows: &[ComicRow]) {
    let Some(name) = inner.series_view.lock().ok().and_then(|slot| slot.clone()) else {
        ui.set_show_series_header(false);
        return;
    };
    let Some(summary) = inner
        .series
        .lock()
        .ok()
        .and_then(|list| list.iter().find(|item| item.name == name).cloned())
    else {
        ui.set_show_series_header(false);
        return;
    };
    let progress = if summary.volumes > 0 {
        summary.read as f32 / summary.volumes as f32
    } else {
        0.0
    };
    ui.set_series_header_name(SharedString::from(summary.name.clone()));
    ui.set_series_header_summary(SharedString::from(crate::tr!(
        "{} 卷 · 已读 {} 卷",
        summary.volumes,
        summary.read
    )));
    ui.set_series_header_progress(progress);
    ui.set_series_header_missing(SharedString::from(match summary.expected {
        Some(expected) if summary.missing > 0 => crate::tr!(
            "缺 {} 卷（ComicInfo 标注共 {} 卷）",
            summary.missing,
            expected
        ),
        Some(expected) => crate::tr!("标注共 {} 卷，全在", expected),
        None => String::new(),
    }));
    let covers: Vec<SeriesCoverItem> = rows
        .iter()
        .take(SERIES_COVER_WALL)
        .map(|row| {
            let cached = cached_cover(inner, row.id, inner.card_cover_kind());
            if cached.is_none() {
                request_card_cover(inner, row.id);
            }
            SeriesCoverItem {
                id: row.id as i32,
                status: i32::from(cached.is_some()),
                image: cached.unwrap_or_default(),
            }
        })
        .collect();
    ui.set_series_covers(ModelRc::new(VecModel::from(covers)));
    ui.set_show_series_header(true);
}

pub(super) fn card_from_row(row: &ComicRow, cover: Option<Image>, selected: bool) -> ComicCardData {
    // 未读（没真正翻过页）不显示进度：current_page 默认就是 1，直接算 current/page_count
    // 会让未读漫画也显示 1/N 的进度条、而且 N 不同长度还不一样（用户 2026-10-03 反馈）。
    let started = row.read || row.current_page > 1;
    let progress = if row.page_count > 0 {
        if started {
            (row.current_page as f32 / row.page_count as f32).clamp(0.0, 1.0)
        } else {
            0.0
        }
    } else if row.read {
        1.0
    } else {
        0.0
    };
    let has_cover = cover.is_some();
    ComicCardData {
        id: row.id as i32,
        title: SharedString::from(display_title(row)),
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
        selected,
    }
}

/// 卡片与「从 Comic Vine 获取…」向导共用的标题。
///
/// 没有元数据标题时用**文件名**兜底（只去掉扩展名，不改内容）。
/// 2026-10-10（用户要求）：0.1.57 起这里会洗掉文件名首尾的括号组（作者 / 汉化组 / 版本），
/// 用户反馈「漫画格里的名字都被改了」——卡片恢复显示文件名原样；
/// 括号清洗只保留给文件名解析（`comic_library_core::filename_metadata` 的 series / number）。
pub(super) fn display_title(row: &ComicRow) -> String {
    if row.title.trim().is_empty() {
        util::strip_extension(&row.file_name)
    } else {
        row.title.clone()
    }
}

/// 卡片副标题（标题下面那一行）：`页数 · 阅读进度 · 评分`。
///
/// 2026-09-30（用户反馈）：这些信息原来一份在悬停半透明浮层、一份散在别处，既重复又把封面糊住；
/// 现在统一成标题下面的一行。系列/期号不再进副标题——标题通常已含，信息面板里有完整元数据。
///
/// 2026-10-03（用户反馈「有的漫画名字下方有很多点」）：**体积不再进副标题**——加上进度与评分后
/// 这一行会被挤到省略号，剩下的「·」分隔符连成一串点；体积在信息面板里，卡片只留最能区分
/// 漫画的页数 / 进度 / 评分。
pub(super) fn subtitle_of(row: &ComicRow) -> String {
    let mut parts: Vec<String> = Vec::new();
    if row.page_count > 0 {
        parts.push(crate::tr!("{} 页", row.page_count));
    }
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

/// 列表模式键盘导航（用户 2026-10-04）：↑↓ / Home / End 移动选中，Return 打开。
///
/// 与侧栏目录树同一套口径：选区只在 Rust 侧改（单一写入方），这里按当前查询结果的顺序
/// 找下一项，再走 `apply_selection`。键盘移动是「聚焦」语义——多选模式下也整段替换选择，
/// 不逐项切换（否则每按一次 ↑↓ 都会把上一项取消掉）。
pub(super) fn list_key_nav(app: &Rc<App>, action: &str) {
    let Some(ui) = app.ui.upgrade() else {
        return;
    };
    if action == "open" {
        let selected = ui.get_selected_id();
        if selected >= 0 {
            app.open_comic(selected);
        }
        return;
    }
    let ids: Vec<i64> = app
        .inner
        .results
        .lock()
        .map(|rows| rows.iter().map(|row| row.id).collect())
        .unwrap_or_default();
    if ids.is_empty() {
        return;
    }
    let current = ids
        .iter()
        .position(|id| *id == i64::from(ui.get_selected_id()));
    let target = match action {
        "up" => current.map_or(0, |index| index.saturating_sub(1)),
        "down" => current.map_or(0, |index| (index + 1).min(ids.len() - 1)),
        "home" => 0,
        "end" => ids.len() - 1,
        other => {
            tracing::debug!(action = other, "未知的列表键盘动作");
            return;
        }
    };
    if let Ok(mut slot) = app.inner.selection_anchor.lock() {
        *slot = Some(target);
    }
    let primary = ids[target];
    app.apply_selection(HashSet::from([primary]), Some(primary));
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn row(current_page: u32, page_count: u32, read: bool) -> ComicRow {
        ComicRow {
            id: 7,
            file_name: "sample.cbz".to_string(),
            path: "/tmp/sample.cbz".to_string(),
            page_count,
            cover_file: None,
            title: "样例".to_string(),
            series: String::new(),
            number: String::new(),
            writer: String::new(),
            publisher: String::new(),
            year: None,
            read,
            current_page,
            rating: 0.0,
            cover_page: 1,
            cover_stamp: 0,
            favorite: false,
            size_bytes: 1024,
            added_at: 0,
        }
    }

    #[test]
    fn unread_card_has_no_progress() {
        // 未读漫画的 current_page 也是 1：不能再按 1/N 画进度条（用户 2026-10-03 反馈）
        let card = card_from_row(&row(1, 40, false), None, false);
        assert_eq!(card.progress, 0.0);
        let card = card_from_row(&row(1, 1, false), None, false);
        assert_eq!(card.progress, 0.0);
    }

    /// 卡片标题兜底（用户 2026-10-10 要求改回）：没有元数据标题时显示**文件名原样**
    /// （只去扩展名），不再做括号清洗；有元数据标题仍优先。
    #[test]
    fn card_title_falls_back_to_the_raw_file_name() {
        let mut sample = row(1, 40, false);
        sample.title = String::new();
        sample.file_name = "[社团] 作品名 [汉化组] (2020).cbz".to_string();
        assert_eq!(
            display_title(&sample),
            "[社团] 作品名 [汉化组] (2020)",
            "兜底应是文件名（只去扩展名）"
        );
        sample.title = "元数据标题".to_string();
        assert_eq!(display_title(&sample), "元数据标题", "有元数据标题仍优先");
    }

    #[test]
    fn started_card_keeps_page_ratio() {
        let card = card_from_row(&row(10, 40, false), None, false);
        assert!(
            (card.progress - 0.25).abs() < 1e-6,
            "progress = {}",
            card.progress
        );
    }

    #[test]
    fn finished_card_is_full() {
        let card = card_from_row(&row(40, 40, true), None, false);
        assert!((card.progress - 1.0).abs() < 1e-6);
    }
}
