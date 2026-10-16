//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：刷新流程（网格 / 详情 / 封面 / 状态）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::lifecycle::*;
use super::rows::*;
use super::sidebar::*;
use super::status::*;
use super::*;

/// 一次操作（收藏/评分/已读）之后：刷新网格与信息面板。
pub(super) fn after_action(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, comic_id: i32) {
    refresh_rows_async(Arc::clone(&inner), weak.clone());
    refresh_detail_async(inner, weak, comic_id as i64);
}

/// 封面变更后的收尾（必须在 UI 线程调用）：失效内存封面 → 重新请求 → 刷新网格/详情/缓存文案。
pub(super) fn refresh_after_cover_change(
    inner: Arc<Inner>,
    weak: slint::Weak<AppWindow>,
    comic_id: i64,
) {
    // 卡片图与详情大图都要失效（换封面页 / 自定义 / 重置后两张图都变了）
    for kind in [inner.card_cover_kind(), CoverKind::Detail] {
        if let Some(key) = cover_key(&inner, comic_id, kind) {
            COVER_CACHE.with(|cache| cache.borrow_mut().remove(&key));
        }
        request_cover_now(&inner, comic_id, kind);
    }
    // 不重跑查询 / 不重建网格模型：新封面回来时 `apply_cover` 会按 id 只更新这一行
    // （大库下重跑查询会重建整个 VecModel，还会把滚动位置顶回顶部——2026-09-30 优化）。
    refresh_detail_async(Arc::clone(&inner), weak.clone(), comic_id);
    refresh_cover_cache_text(inner, weak);
}

/// 探针用：首屏封面数量与已交付计数（12 张到手 ≈ 网格里已经有内容，用户不再看空卡片）。
const FIRST_SCREEN_COVERS: u64 = 12;
static PROBE_COVERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 请求一张封面（与 `App::request_cover` 同一逻辑；供 UI 闭包里的自由函数调用）。
pub(super) fn request_cover_now(inner: &Arc<Inner>, comic_id: i64, kind: CoverKind) {
    if comic_id <= 0 {
        return;
    }
    let Some(key) = cover_key(inner, comic_id, kind) else {
        return;
    };
    if COVER_CACHE.with(|cache| cache.borrow().get(&key).is_some()) {
        return;
    }
    {
        let Ok(mut pending) = inner.pending_covers.lock() else {
            return;
        };
        if !pending.insert(key.clone()) {
            return;
        }
    }
    match inner.store() {
        Some(store) => inner.covers.request(store, key),
        None => {
            if let Ok(mut pending) = inner.pending_covers.lock() {
                pending.remove(&key);
            }
        }
    }
}

/// 封面缓存占用文案（信息面板「封面」一节）。
pub(super) fn refresh_cover_cache_text(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    std::thread::spawn(move || {
        let Some(store) = inner.store() else { return };
        let text = match store.cover_cache_stats() {
            Ok(stats) => crate::tr!(
                "缓存：{} 个文件 · {}",
                stats.files,
                crate::common::format_bytes(stats.bytes as i64),
            ),
            Err(error) => crate::tr!("缓存统计失败：{}", error),
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_cover_cache_text(SharedString::from(text));
            }
        });
    });
}

/// 重新查询网格（关键词 / 排序 / 范围变化）。
pub(super) fn refresh_rows_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    std::thread::spawn(move || {
        let Some(store) = inner.store() else {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    push_rows(&ui, &inner, Vec::new());
                }
            });
            return;
        };
        let query = match inner.query.lock() {
            Ok(query) => query.clone(),
            Err(_) => return,
        };
        let outcome = store.search(&query.to_search());
        let counts = store.view_counts().ok();
        if let Ok(mut slot) = inner.counts.lock() {
            *slot = counts;
        }
        match outcome {
            Ok(rows) => {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        push_rows(&ui, &inner, rows);
                        push_sidebar(&ui, &inner);
                        ui.set_status_text(SharedString::from(status_line(&inner)));
                        // 导航历史恢复（LIB-38）：行模型重建完再把滚动位置落回去
                        if let Some(scroll_y) = inner
                            .pending_scroll
                            .lock()
                            .ok()
                            .and_then(|mut slot| slot.take())
                        {
                            ui.set_grid_scroll_y(scroll_y);
                        }
                    }
                });
            }
            Err(error) => toast_async(&weak, crate::tr!("查询失败：{}", error)),
        }
    });
}

/// 重新读取库信息 / 目录树 / 标签 / 视图计数。
pub(super) fn refresh_all_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    refresh_rows_async(Arc::clone(&inner), weak.clone());
    // 「继续阅读」横幅（LIB-17）跟着整库刷新走：打开库 / 扫描 / 进度写回后都会经过这里
    super::on_deck::refresh_on_deck(Arc::clone(&inner), weak.clone());
    std::thread::spawn(move || {
        let Some(store) = inner.store() else { return };
        let mut info = store.info().ok();
        // 显示名以注册表为准（LIB-36：重命名只改注册表，不动库内数据）
        if let Some(info) = info.as_mut()
            && let Ok(registry) = inner.registry.lock()
            && let Some(name) = registered_name(&registry, &info.root_path)
        {
            info.name = name;
        }
        if let Ok(mut slot) = inner.library.lock() {
            *slot = info.clone();
        }
        if let Ok(mut slot) = inner.folders.lock() {
            *slot = store.list_folders().unwrap_or_default();
        }
        if let Ok(mut slot) = inner.labels.lock() {
            *slot = store.list_labels().unwrap_or_default();
        }
        if let Ok(mut slot) = inner.lists.lock() {
            *slot = store.list_reading_lists().unwrap_or_default();
        }
        if let Ok(lists) = store.smart_lists()
            && let Ok(mut slot) = inner.smart_lists.lock()
        {
            *slot = lists;
        }
        if let Ok(series) = store.series_summaries()
            && let Ok(mut slot) = inner.series.lock()
        {
            *slot = series;
        }
        // 展开状态不在这里初始化：打开库时由 `restore_expanded` 按库设置恢复
        // （LIB-09 的「展开/折叠状态持久化」；这里再兜底会把用户「全部折叠」又展开）。
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                if let Some(info) = inner.library.lock().ok().and_then(|slot| slot.clone()) {
                    ui.set_has_library(true);
                    ui.set_library_name(SharedString::from(info.name.clone()));
                    ui.set_library_path(SharedString::from(info.root_path.clone()));
                    ui.set_library_summary(SharedString::from(crate::tr!(
                        "{} 部 · {} 个目录",
                        info.comic_count,
                        info.folder_count,
                    )));
                }
                push_sidebar(&ui, &inner);
                ui.set_status_text(SharedString::from(status_line(&inner)));
            }
        });
    });
}

/// 请求一张卡片封面（网格、系列封面墙、选中项预览都走它）：已缓存 / 在途直接返回。
///
/// 抽成自由函数是因为调用点常常在异步回投的闭包里（拿不到 `App`，只有 `Arc<Inner>` + `Weak`）。
pub(super) fn request_card_cover(inner: &Arc<Inner>, comic_id: i64) {
    if comic_id <= 0 {
        return;
    }
    let Some(key) = cover_key(inner, comic_id, inner.card_cover_kind()) else {
        return;
    };
    if COVER_CACHE.with(|cache| cache.borrow().get(&key).is_some()) {
        return;
    }
    {
        let Ok(mut pending) = inner.pending_covers.lock() else {
            return;
        };
        if !pending.insert(key.clone()) {
            return;
        }
    }
    match inner.store() {
        Some(store) => inner.covers.request(store, key),
        None => {
            if let Ok(mut pending) = inner.pending_covers.lock() {
                pending.remove(&key);
            }
        }
    }
}

/// 封面像素 → slint 图片 → 写进模型（必须在 UI 线程执行）。
pub(super) fn apply_cover(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, ready: CoverReady) {
    if let Ok(mut pending) = inner.pending_covers.lock() {
        pending.remove(&ready.key);
    }
    // 探针：首屏封面全部解码交付的时刻（用户看到「封面墙上线」的墙钟时间）。
    // 只数卡片图——详情大图是同一部漫画的第二份解码，不该算进「首屏封面」。
    if crate::common::perf::enabled() && matches!(ready.key.kind, CoverKind::Card(_)) {
        let delivered = PROBE_COVERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if delivered == 1 {
            crate::common::perf::milestone("library", "covers_first", &[]);
        }
        if delivered == FIRST_SCREEN_COVERS {
            crate::common::perf::milestone(
                "library",
                "covers",
                &[("covers".to_string(), FIRST_SCREEN_COVERS as f64)],
            );
        }
    }
    let _ = slint::invoke_from_event_loop(move || {
        // 切库竞态：旧库的请求可能在切库后才回投；只接受仍属当前库的结果。
        let Some(current_key) = cover_key(&inner, ready.key.comic_id, ready.key.kind) else {
            return;
        };
        if current_key != ready.key {
            return;
        }
        let comic_id = ready.key.comic_id;
        let image = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
            &ready.pixels,
            ready.width,
            ready.height,
        ));
        store_cover(current_key, image.clone());
        // 重复文件管理窗口（独立窗口）里的副本行也按 comic-id 补封面
        super::duplicates::apply_cover_to_duplicates_window(comic_id, &image);
        let Some(ui) = weak.upgrade() else { return };
        match ready.key.kind {
            CoverKind::Card(_) => {
                let index = inner
                    .card_index
                    .lock()
                    .ok()
                    .and_then(|index| index.get(&comic_id).copied());
                if let Some(index) = index {
                    let model = ui.get_comics();
                    if let Some(mut data) = model.row_data(index)
                        && data.id == comic_id as i32
                    {
                        data.cover = image.clone();
                        data.has_cover = true;
                        model.set_row_data(index, data);
                    }
                }
                // 系列详情页头部（docs/17 #2）的封面墙用同一份卡片图：命中就补上
                let covers = ui.get_series_covers();
                for index in 0..covers.row_count() {
                    let Some(mut item) = covers.row_data(index) else {
                        break;
                    };
                    if item.id == comic_id as i32 && item.status != 1 {
                        item.image = image.clone();
                        item.status = 1;
                        covers.set_row_data(index, item);
                        break;
                    }
                }
                // 详情大图还没解码好时，先用卡片图顶上（避免闪一下「无封面」）；
                // 大图到手后会走 Detail 分支替换掉。
                if ui.get_has_selection()
                    && ui.get_detail().id == comic_id as i32
                    && cached_cover(&inner, comic_id, CoverKind::Detail).is_none()
                {
                    let mut detail = ui.get_detail();
                    detail.cover = image;
                    detail.has_cover = true;
                    ui.set_detail(detail);
                }
            }
            CoverKind::Detail => {
                if ui.get_has_selection() && ui.get_detail().id == comic_id as i32 {
                    let mut detail = ui.get_detail();
                    detail.cover = image;
                    detail.has_cover = true;
                    ui.set_detail(detail);
                }
            }
            // 「继续阅读」横幅（LIB-17）：按 id 就地更新对应那一格
            CoverKind::Banner => {
                let index = inner
                    .on_deck
                    .lock()
                    .ok()
                    .and_then(|ids| ids.iter().position(|id| *id == comic_id));
                if let Some(index) = index {
                    let model = ui.get_on_deck();
                    if let Some(mut row) = model.row_data(index)
                        && row.id == comic_id as i32
                    {
                        row.cover = image;
                        row.has_cover = true;
                        model.set_row_data(index, row);
                    }
                }
            }
            // 封面背景层（LIB-37）：写进「隐藏的那一层」再翻转 → 300ms 交叉淡入淡出
            CoverKind::Background(_) => {
                if ui.get_background_from_cover()
                    && ui.get_has_selection()
                    && ui.get_detail().id == comic_id as i32
                {
                    let show_a = !ui.get_background_layer_a();
                    if show_a {
                        ui.set_background_cover_a(image);
                    } else {
                        ui.set_background_cover_b(image);
                    }
                    ui.set_background_layer_a(show_a);
                }
            }
        }
    });
}

/// 清空两层背景封面（关掉开关 / 取消选中；LIB-37）。
pub(super) fn clear_background_layer(ui: &AppWindow) {
    ui.set_background_cover_a(Image::default());
    ui.set_background_cover_b(Image::default());
    ui.set_background_layer_a(false);
}

/// 给当前选中项请求一张背景封面（开关刚打开 / 模糊档变化时调用；LIB-37）。
pub(super) fn request_background_cover_for_selection(ui: &AppWindow, inner: &Arc<Inner>) {
    if !ui.get_background_from_cover() || !ui.get_has_selection() {
        return;
    }
    let comic_id = i64::from(ui.get_detail().id);
    let kind = CoverKind::Background(background_cover_width(f64::from(ui.get_background_blur())));
    match cached_cover(inner, comic_id, kind) {
        Some(cover) => {
            let show_a = !ui.get_background_layer_a();
            if show_a {
                ui.set_background_cover_a(cover);
            } else {
                ui.set_background_cover_b(cover);
            }
            ui.set_background_layer_a(show_a);
        }
        None => request_cover_now(inner, comic_id, kind),
    }
}

/// 读取一部漫画的详细信息（含 ComicInfo.xml）。
pub(super) fn refresh_detail_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, comic_id: i64) {
    std::thread::spawn(move || {
        let Some(data) = build_detail(&inner, comic_id) else {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_has_selection(false);
                    // 选中项没了：背景层一起淡出（LIB-37）
                    clear_background_layer(&ui);
                }
            });
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                // 详情栏要**大图**：缓存里有详情图就用它；还没解码好时先用卡片图顶上
                // （避免「无封面」闪烁），同时发起详情图请求，到货后由 `apply_cover` 替换。
                let detail_cover = cached_cover(&inner, data.id, CoverKind::Detail);
                let cover = detail_cover
                    .clone()
                    .or_else(|| cached_cover(&inner, data.id, inner.card_cover_kind()));
                let has_cover = cover.is_some();
                if detail_cover.is_none() {
                    request_cover_now(&inner, data.id, CoverKind::Detail);
                }
                // 封面背景层（LIB-37）：跟着选中项走；没缓存就请求（模糊档决定分辨率）
                if ui.get_background_from_cover() {
                    let kind = CoverKind::Background(background_cover_width(f64::from(
                        ui.get_background_blur(),
                    )));
                    match cached_cover(&inner, data.id, kind) {
                        Some(cover) => {
                            let show_a = !ui.get_background_layer_a();
                            if show_a {
                                ui.set_background_cover_a(cover);
                            } else {
                                ui.set_background_cover_b(cover);
                            }
                            ui.set_background_layer_a(show_a);
                        }
                        None => request_cover_now(&inner, data.id, kind),
                    }
                }
                ui.set_detail(ComicDetail {
                    id: data.id as i32,
                    title: SharedString::from(data.title),
                    subtitle: SharedString::from(data.subtitle),
                    series: SharedString::from(data.series),
                    number: SharedString::from(data.number),
                    volume: SharedString::from(data.volume),
                    writer: SharedString::from(data.writer),
                    publisher: SharedString::from(data.publisher),
                    year: SharedString::from(data.year),
                    genre: SharedString::from(data.genre),
                    summary: SharedString::from(data.summary),
                    path: SharedString::from(data.path),
                    page_count: data.page_count as i32,
                    current_page: data.current_page as i32,
                    size_text: SharedString::from(util::format_bytes(data.size_bytes)),
                    added_text: SharedString::from(util::format_added(
                        data.added_at,
                        util::now_unix(),
                    )),
                    cover: cover.unwrap_or_default(),
                    has_cover,
                    has_metadata: data.has_metadata,
                    rating: data.rating as f32,
                    read: data.read,
                    favorite: data.favorite,
                });
                ui.set_has_selection(true);
                ui.set_selected_id(data.id as i32);
            }
        });
    });
}

pub(super) fn build_detail(inner: &Arc<Inner>, comic_id: i64) -> Option<DetailData> {
    let store = inner.store()?;
    // 直接从库里取这一行：操作（评分/收藏/已读/元数据）之后网格查询是异步重跑的，
    // 信息面板若从 `inner.results` 取行会读到写库前的旧值（2026-10-03 用户反馈）。
    let row = match store.comic_row(comic_id) {
        Ok(Some(row)) => row,
        Ok(None) => return None,
        Err(error) => {
            tracing::warn!(comic_id, %error, "读取漫画行失败（信息面板保持原样）");
            return None;
        }
    };
    let path = store.comic_absolute_path(comic_id).ok()?;
    // 元数据以**库内**为准（编辑器写的就是库；docs/12 里「只展示 8 个字段且从文件读」的 🟡 由此收口）
    let metadata = store.metadata_detail(comic_id).ok();
    let title = if row.title.trim().is_empty() {
        // 与卡片同一套兜底（2026-10-10 用户要求）：文件名只去扩展名、不改内容
        util::strip_extension(&row.file_name)
    } else {
        row.title.clone()
    };
    let subtitle = subtitle_of(&row);
    let (series, number, volume, writer, publisher, year, genre, summary, has_metadata) =
        match &metadata {
            Some(meta) => (
                meta.series.clone(),
                meta.number.clone(),
                meta.volume.clone(),
                meta.writer.clone(),
                meta.publisher.clone(),
                meta.year
                    .map(|year| year.to_string())
                    .unwrap_or_else(|| row.year.map(|year| year.to_string()).unwrap_or_default()),
                meta.genre.clone(),
                meta.summary.clone(),
                !(meta.title.trim().is_empty()
                    && meta.series.trim().is_empty()
                    && meta.number.trim().is_empty()
                    && meta.volume.trim().is_empty()
                    && meta.writer.trim().is_empty()
                    && meta.publisher.trim().is_empty()
                    && meta.year.is_none()
                    && meta.genre.trim().is_empty()
                    && meta.summary.trim().is_empty()),
            ),
            None => (
                row.series.clone(),
                row.number.clone(),
                String::new(),
                row.writer.clone(),
                row.publisher.clone(),
                row.year.map(|year| year.to_string()).unwrap_or_default(),
                String::new(),
                String::new(),
                false,
            ),
        };
    Some(DetailData {
        id: comic_id,
        title,
        subtitle,
        series,
        number,
        volume,
        writer,
        publisher,
        year,
        genre,
        summary,
        path: path.display().to_string(),
        page_count: row.page_count,
        current_page: row.current_page,
        size_bytes: row.size_bytes,
        added_at: row.added_at,
        has_metadata,
        rating: row.rating,
        read: row.read,
        favorite: row.favorite,
    })
}
