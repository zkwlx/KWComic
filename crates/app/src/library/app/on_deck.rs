//! 「继续阅读」横幅（LIB-17 / On Deck）：网格上方展示最近在读的 3 部，点击直接续读。
//!
//! 数据来源：`LibraryStore::continue_reading(3)`（已打开未读完，按最近打开倒序）。
//! 消费方：`ui/library-body.slint` 的横幅；可关闭——状态存库内设置 `continueReadingHidden`
//! （每库独立，「显示 → 继续阅读横幅」菜单可以再打开）。

use super::refresh::*;
use super::*;

/// 横幅最多展示几部（`docs/05` LIB-17：最近 3 部）。
pub(super) const ON_DECK_LIMIT: u32 = 3;
/// 关闭状态在库内设置里的键（每库独立）。
const ON_DECK_HIDDEN_KEY: &str = "continueReadingHidden";

impl App {
    /// 点横幅里的一本：交给阅读器续读（阅读器按记录的页码打开）。
    pub(super) fn continue_reading(self: &Rc<Self>, comic_id: i64) {
        self.open_comic(comic_id as i32);
    }

    /// 关掉横幅（× 按钮）或由菜单手动关：写库内设置并清空模型。
    pub(super) fn hide_on_deck(self: &Rc<Self>) {
        self.set_on_deck_hidden(true);
    }

    /// 「显示 → 继续阅读横幅」：按当前状态切换。
    pub(super) fn toggle_on_deck(self: &Rc<Self>) {
        let visible = self
            .ui
            .upgrade()
            .map(|ui| ui.get_on_deck_visible())
            .unwrap_or(true);
        if visible {
            self.hide_on_deck();
            return;
        }
        self.set_on_deck_hidden(false);
        refresh_on_deck(Arc::clone(&self.inner), self.ui.clone());
    }

    fn set_on_deck_hidden(self: &Rc<Self>, hidden: bool) {
        if let Some(store) = self.inner.store()
            && let Err(error) =
                store.set_setting(ON_DECK_HIDDEN_KEY, if hidden { "1" } else { "0" })
        {
            tracing::warn!(%error, "保存「继续阅读横幅」状态失败");
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_on_deck_visible(!hidden);
        if hidden {
            if let Ok(mut ids) = self.inner.on_deck.lock() {
                ids.clear();
            }
            ui.set_on_deck(ModelRc::default());
        }
    }
}

/// 重新查询并推送横幅；打开库 / 扫描 / 进度写回后调用（`refresh_all_async`）。
pub(super) fn refresh_on_deck(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    let Some(store) = inner.store() else {
        return;
    };
    let hidden = store.setting(ON_DECK_HIDDEN_KEY).ok().flatten().as_deref() == Some("1");
    let inner_bg = Arc::clone(&inner);
    std::thread::spawn(move || {
        let rows = if hidden {
            Vec::new()
        } else {
            store.continue_reading(ON_DECK_LIMIT).unwrap_or_default()
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            ui.set_on_deck_visible(!hidden);
            push_on_deck(&inner_bg, &ui, rows);
        });
    });
}

/// 把查询结果写进模型，并为每一条请求横幅档封面（到货后 `apply_cover` 就地表替换）。
fn push_on_deck(inner: &Arc<Inner>, ui: &AppWindow, rows: Vec<ComicRow>) {
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    if let Ok(mut slot) = inner.on_deck.lock() {
        *slot = ids;
    }
    let data: Vec<OnDeckRow> = rows.iter().map(|row| on_deck_row(inner, row)).collect();
    ui.set_on_deck(ModelRc::new(VecModel::from(data)));
    for row in &rows {
        request_cover_now(inner, row.id, CoverKind::Banner);
    }
}

fn on_deck_row(inner: &Arc<Inner>, row: &ComicRow) -> OnDeckRow {
    let cover = cached_cover(inner, row.id, CoverKind::Banner);
    let has_cover = cover.is_some();
    OnDeckRow {
        id: row.id as i32,
        title: SharedString::from(super::rows::display_title(row)),
        progress: progress_of(row),
        progress_text: SharedString::from(crate::tr!(
            "第 {} / {} 页",
            row.current_page,
            row.page_count
        )),
        cover: cover.unwrap_or_default(),
        has_cover,
    }
}

/// 进度条长度：`current_page / page_count`（页数未知时按 0 处理）。
fn progress_of(row: &ComicRow) -> f32 {
    if row.page_count == 0 {
        return 0.0;
    }
    (row.current_page as f32 / row.page_count as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_clamps_and_handles_unknown_page_count() {
        let mut row = comic_row();
        row.page_count = 0;
        assert_eq!(progress_of(&row), 0.0);
        row.page_count = 100;
        row.current_page = 50;
        assert!((progress_of(&row) - 0.5).abs() < 1e-6);
        row.current_page = 200;
        assert_eq!(progress_of(&row), 1.0);
    }

    fn comic_row() -> ComicRow {
        ComicRow {
            id: 1,
            file_name: "a.cbz".to_string(),
            path: "a.cbz".to_string(),
            page_count: 10,
            cover_file: None,
            title: String::new(),
            series: String::new(),
            number: String::new(),
            writer: String::new(),
            publisher: String::new(),
            year: None,
            read: false,
            has_been_opened: false,
            current_page: 1,
            rating: 0.0,
            cover_page: 1,
            cover_stamp: 0,
            favorite: false,
            size_bytes: 0,
            added_at: 0,
        }
    }
}
