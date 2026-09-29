//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：统计与库信息对话框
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
use super::rows::*;
#[allow(unused_imports)]
use super::scan::*;
#[allow(unused_imports)]
use super::selection::*;
#[allow(unused_imports)]
use super::sidebar::*;
#[allow(unused_imports)]
use super::status::*;
#[allow(unused_imports)]
use super::taxonomy::*;
#[allow(unused_imports)]
use super::view::*;
use super::*;

impl App {
    /// 打开「统计与库信息」（GAP-P1-8）：SQL 聚合 + 目录体积在后台算，UI 线程填模型。
    pub(super) fn open_stats(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(root_path) = self
            .inner
            .library
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|info| info.root_path.clone()))
        else {
            return;
        };
        let weak = self.ui.clone();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_stats(true);
            ui.set_stats_totals(SharedString::from(crate::tr!("正在统计…")));
        }
        std::thread::spawn(move || {
            let stats = store.stats(util::now_unix());
            let metadata_dir = std::path::Path::new(&root_path).join(METADATA_DIR);
            // 数据库（含 WAL）与封面缓存的占用
            let db_bytes = stats_view::file_size(&metadata_dir.join("library.db"))
                + stats_view::file_size(&metadata_dir.join("library.db-wal"));
            let thumbs_bytes = stats_view::dir_size_bytes(&metadata_dir.join("cache"));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                let Ok(stats) = stats else {
                    ui.set_stats_totals(SharedString::from(crate::tr!("统计失败（见日志）")));
                    return;
                };
                ui.set_stats_totals(SharedString::from(format!(
                    "{} 部漫画 · {} 个目录 · 共 {} · {} 页",
                    stats.comics,
                    stats.folders,
                    util::format_bytes(stats.size_bytes),
                    stats.pages,
                )));
                ui.set_stats_reading(SharedString::from(crate::tr!(
                    "已读 {} · 在读 {} · 未读 {} · 收藏 {}",
                    stats.read,
                    stats.in_progress,
                    stats.unread,
                    stats.favorite,
                )));
                ui.set_stats_library_info(SharedString::from(format!(
                    "库目录：{} · 数据库 {} · 封面缓存 {}",
                    root_path,
                    util::format_bytes(db_bytes as i64),
                    util::format_bytes(thumbs_bytes as i64),
                )));
                ui.set_stats_sample_note(SharedString::from(if stats.sampled {
                    crate::tr!(
                        "近似统计：分布类数据按 1/{} 采样，总数与体积仍是精确值",
                        stats.sample_step.max(1),
                    )
                } else {
                    String::new()
                }));
                ui.set_stats_rating(ModelRc::new(VecModel::from(stats_view::bucket_rows(
                    &stats.by_rating,
                ))));
                ui.set_stats_publisher(ModelRc::new(VecModel::from(stats_view::bucket_rows(
                    &stats.by_publisher,
                ))));
                ui.set_stats_decade(ModelRc::new(VecModel::from(stats_view::bucket_rows(
                    &stats.by_decade,
                ))));
                ui.set_stats_recent(ModelRc::new(VecModel::from(stats_view::recent_day_rows(
                    &stats.recent_days,
                ))));
                let largest: Vec<StatsComicRow> = stats
                    .largest
                    .iter()
                    .map(|comic| StatsComicRow {
                        title: SharedString::from(comic.file_name.clone()),
                        detail: SharedString::from(crate::tr!(
                            "{} · {} 页",
                            util::format_bytes(comic.size_bytes),
                            comic
                                .page_count
                                .map(|pages| pages.to_string())
                                .unwrap_or_else(|| "?".to_string()),
                        )),
                    })
                    .collect();
                ui.set_stats_largest(ModelRc::new(VecModel::from(largest)));
            });
        });
    }
}
