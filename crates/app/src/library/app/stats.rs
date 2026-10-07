//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：统计与库信息对话框
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

use crate::{StatsBucketRow, StatsComicRow, StatsInfoRowData, StatsKpiRow, StatsRankRow};

impl App {
    /// 打开「统计与库信息」（GAP-P1-8）：SQL 聚合 + 目录体积在后台算，UI 线程填模型。
    ///
    /// 2026-10-01 重做统计页：从「三行一句话字符串」改成结构化模型（KPI 卡片 / 分段条 /
    /// 柱状图 / 榜单 / 库占用），展示层换算集中在 `stats_view`，这里只负责取数与回投。
    pub(super) fn open_stats(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some((root_path, library_name)) = self.inner.library.lock().ok().and_then(|slot| {
            slot.as_ref()
                .map(|info| (info.root_path.clone(), info.name.clone()))
        }) else {
            return;
        };
        let weak = self.ui.clone();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_stats(true);
            // 骨架：先摆好标题与空模型，统计回来前不显示上一轮的旧数据
            ui.set_stats_title(SharedString::from(library_name));
            ui.set_stats_subtitle(SharedString::from(root_path.clone()));
            ui.set_stats_updated_text(SharedString::from(crate::tr!("正在统计…")));
            ui.set_stats_kpis(ModelRc::new(VecModel::from(Vec::<StatsKpiRow>::new())));
            ui.set_stats_reading(ModelRc::new(VecModel::from(Vec::<StatsBucketRow>::new())));
            ui.set_stats_rating_chart(ModelRc::new(VecModel::from(Vec::<StatsBucketRow>::new())));
            ui.set_stats_publisher(ModelRc::new(VecModel::from(Vec::<StatsBucketRow>::new())));
            ui.set_stats_decade(ModelRc::new(VecModel::from(Vec::<StatsBucketRow>::new())));
            ui.set_stats_recent(ModelRc::new(VecModel::from(Vec::<StatsBucketRow>::new())));
            ui.set_stats_largest(ModelRc::new(VecModel::from(Vec::<StatsComicRow>::new())));
            ui.set_stats_storage(ModelRc::new(VecModel::from(Vec::<StatsInfoRowData>::new())));
            ui.set_stats_rank_time(ModelRc::new(VecModel::from(Vec::<StatsRankRow>::new())));
            ui.set_stats_rank_opens(ModelRc::new(VecModel::from(Vec::<StatsRankRow>::new())));
            ui.set_stats_reading_total_text(SharedString::default());
            ui.set_stats_series_a(ModelRc::new(VecModel::from(Vec::<StatsBucketRow>::new())));
            ui.set_stats_series_b(ModelRc::new(VecModel::from(Vec::<StatsBucketRow>::new())));
            ui.set_stats_completion_text(SharedString::default());
            ui.set_stats_sample_note(SharedString::default());
            ui.set_stats_read_share(0.0);
            ui.set_stats_progress_share(0.0);
        }
        std::thread::spawn(move || {
            let now = util::now_unix();
            // 阅读量 / 更新日期按用户的本地时区归日（2026-10-02：此前按 UTC，东八区会错一天）
            let utc_offset_seconds = util::local_utc_offset_seconds();
            let stats = store.stats(now, utc_offset_seconds);
            let metadata_dir = std::path::Path::new(&root_path).join(METADATA_DIR);
            // 数据库（含 WAL）与封面缓存的占用
            let db_bytes = stats_view::file_size(&metadata_dir.join("library.db"))
                + stats_view::file_size(&metadata_dir.join("library.db-wal"));
            let cache_bytes = stats_view::dir_size_bytes(&metadata_dir.join("cache"));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                let Ok(stats) = stats else {
                    let message = crate::tr!("统计失败（见日志）");
                    ui.set_stats_updated_text(SharedString::from(message.clone()));
                    ui.set_stats_sample_note(SharedString::from(message));
                    return;
                };
                let total = stats.comics;
                ui.set_stats_updated_text(SharedString::from(stats_view::updated_text(
                    now,
                    utc_offset_seconds,
                )));
                ui.set_stats_kpis(ModelRc::new(VecModel::from(stats_view::kpi_rows(&stats))));
                ui.set_stats_read_share(if total == 0 {
                    0.0
                } else {
                    stats.read as f32 / total as f32
                });
                ui.set_stats_progress_share(if total == 0 {
                    0.0
                } else {
                    stats.in_progress as f32 / total as f32
                });
                ui.set_stats_reading(ModelRc::new(VecModel::from(stats_view::reading_rows(
                    &stats,
                ))));
                ui.set_stats_rating_chart(ModelRc::new(VecModel::from(
                    stats_view::rating_chart_rows(&stats.by_rating),
                )));
                ui.set_stats_publisher(ModelRc::new(VecModel::from(stats_view::bucket_rows(
                    &stats.by_publisher,
                ))));
                ui.set_stats_decade(ModelRc::new(VecModel::from(stats_view::column_rows(
                    &stats.by_decade,
                ))));
                ui.set_stats_recent(ModelRc::new(VecModel::from(stats_view::recent_day_rows(
                    &stats.recent_days,
                    7,
                ))));
                ui.set_stats_recent_empty(stats.recent_days.iter().all(|bucket| bucket.count == 0));
                ui.set_stats_largest(ModelRc::new(VecModel::from(stats_view::top_rows(&stats))));
                ui.set_stats_storage(ModelRc::new(VecModel::from(stats_view::storage_rows(
                    &root_path,
                    db_bytes,
                    cache_bytes,
                ))));
                ui.set_stats_rank_time(ModelRc::new(VecModel::from(stats_view::rank_rows(
                    &stats.top_by_reading_time,
                    stats_view::RankValue::Seconds,
                ))));
                ui.set_stats_rank_opens(ModelRc::new(VecModel::from(stats_view::rank_rows(
                    &stats.top_by_open_count,
                    stats_view::RankValue::Opens,
                ))));
                ui.set_stats_reading_total_text(SharedString::from(
                    stats_view::reading_total_text(&stats),
                ));
                // 系列进度前 10 拆两栏各 5 行，左栏先排（面板两栏等高对齐）
                let half = stats.series_progress.len().div_ceil(2);
                ui.set_stats_series_a(ModelRc::new(VecModel::from(
                    stats_view::series_progress_rows(&stats.series_progress[..half]),
                )));
                ui.set_stats_series_b(ModelRc::new(VecModel::from(
                    stats_view::series_progress_rows(&stats.series_progress[half..]),
                )));
                ui.set_stats_completion_text(SharedString::from(stats_view::completion_text(
                    &stats,
                )));
                ui.set_stats_sample_note(SharedString::from(if stats.sampled {
                    crate::tr!(
                        "近似统计：分布类数据按 1/{} 采样，总数与体积仍是精确值",
                        stats.sample_step.max(1),
                    )
                } else {
                    String::new()
                }));
            });
        });
    }
}
