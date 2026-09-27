//! 阅读器应用：Tauri 装配 + IPC 命令。业务逻辑在 `comic-*` crates 中。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod page_cache;
pub mod renderer;
#[cfg(test)]
pub(crate) mod test_support;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use comic_core::error::IpcError;
use comic_core::paths;
use comic_desktop::protocol::register_with_renderer;
use comic_desktop::state::AppState;
use comic_ipc::{
    AppInfo, LayoutDto, OpenComicRequest, OpenComicResult, PageInfoDto, PageProblemDto, PageSize,
    PingResult, ReaderExportNaming, ReaderExportRequest, ReaderExportSummaryDto,
    ReaderFiltersRequest, ReaderMemoryDto, ReaderPageCacheStatsDto, ReaderProblemKind,
    ReaderQueueDto, ReaderRotationRequest, ReaderSkipProblemRequest, ReaderStateDto,
    ReadingDirection, RecentComicDto, SetLayoutRequest, SettingKey, SettingValue,
    SettingsSetRequest, ViewMode,
};
use comic_reader_core::{
    ExportFormat, ExportJob, ExportNaming, ExportProgress, ExportRequest, ExportSummary,
    LayoutOptions, OverwritePolicy, ProblemKind, QueueDirection, ReaderError, ReaderStateStore,
    ReadingDirection as CoreDirection, SessionManager, ViewMode as CoreViewMode, queue_title,
};

use tauri::{Emitter, Manager};

use crate::renderer::ReaderRenderer;

/// 应用版本（与 tauri.conf.json / Cargo.toml 保持一致）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 阅读器状态：设置 + 会话管理。
pub struct ReaderState {
    pub app: Arc<AppState>,
    pub manager: Arc<SessionManager>,
    /// `comic://` 交付缓存（内存压力提示与“释放缓存”命令用，见 M2-15）。
    pub renderer: Arc<ReaderRenderer>,
    /// 启动参数里的漫画路径（双击文件 / 命令行打开时由前端取走一次）。
    pub cli_path: Option<String>,
    /// socket 收到、尚未被前端取走的打开请求（避免前端还没挂载时丢事件）。
    pub pending_open: Mutex<Option<String>>,
    /// 正在运行的导出任务取消标志（同时只允许一个，见 READ-22）。
    pub export_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

impl ReaderState {
    pub fn new() -> Self {
        let data_root = paths::default_app_data_root()
            .unwrap_or_else(|| std::path::PathBuf::from(".comic-suite"));
        let app = Arc::new(AppState::new(
            "Comic Reader",
            VERSION,
            option_env!("CS_BUILD_ID").unwrap_or("dev"),
            &data_root,
            paths::reader_settings_path(&data_root),
        ));

        let store = match ReaderStateStore::open(paths::reader_state_db_path(&data_root)) {
            Ok(store) => Arc::new(store),
            Err(err) => {
                tracing::error!(error = %err, "状态库打开失败，回退内存库（本次进度不会持久化）");
                match ReaderStateStore::in_memory() {
                    Ok(store) => Arc::new(store),
                    Err(fallback) => {
                        tracing::error!(error = %fallback, "内存状态库创建失败，无法启动");
                        std::process::exit(1);
                    }
                }
            }
        };

        // 只接受"真实存在且不像开关"的参数，避免把系统/调试参数当成漫画路径
        let cli_path = std::env::args()
            .skip(1)
            .find(|arg| !arg.starts_with('-') && std::path::Path::new(arg).exists());

        let manager = Arc::new(SessionManager::new(store));
        let settings = app.load_settings().unwrap_or_default();
        let memory_budget_mb = settings.memory_budget_mb as u64;
        let disk = open_page_cache(settings.page_cache_mb);
        let renderer = Arc::new(ReaderRenderer::new(
            Arc::clone(&manager),
            memory_budget_mb,
            disk,
        ));
        Self {
            app,
            manager,
            renderer,
            cli_path,
            pending_open: Mutex::new(None),
            export_cancel: Mutex::new(None),
        }
    }
}

/// 按设置打开磁盘交付缓存（见 READ-31）。
///
/// 缓存目录取系统缓存目录（`~/Library/Caches/ComicSuite/reader/…`）：系统在磁盘紧张时可以清理，
/// 丢了就重新生成。目录解析失败或索引打不开时降级为「没有磁盘缓存」，不影响阅读。
fn open_page_cache(page_cache_mb: u32) -> Option<Arc<page_cache::PageDiskCache>> {
    if page_cache_mb == 0 {
        return None;
    }
    let Some(cache_root) = paths::default_app_cache_root() else {
        tracing::warn!("取不到系统缓存目录，磁盘交付缓存停用");
        return None;
    };
    let capacity_bytes = u64::from(page_cache_mb) * 1024 * 1024;
    match page_cache::PageDiskCache::open(
        &paths::reader_page_cache_db_path(&cache_root),
        &paths::reader_page_cache_dir(&cache_root),
        capacity_bytes,
    ) {
        // 就绪日志在 `run()` 里补记（本函数早于日志初始化执行）
        Ok(cache) => cache.map(Arc::new),
        Err(err) => {
            tracing::warn!(error = %err, "磁盘交付缓存打不开，本次不启用");
            None
        }
    }
}

impl Default for ReaderState {
    fn default() -> Self {
        Self::new()
    }
}

#[tauri::command]
fn app_info(state: tauri::State<'_, ReaderState>) -> AppInfo {
    // 前端启动后第一个调用，作为“窗口已渲染 + IPC 通路可用”的证据写入日志
    tracing::info!("前端已连接（app_info）");
    comic_desktop::commands::app_info(&state.app)
}

#[tauri::command]
fn ping(state: tauri::State<'_, ReaderState>) -> PingResult {
    comic_desktop::commands::ping(&state.app)
}

#[tauri::command]
fn settings_get(
    state: tauri::State<'_, ReaderState>,
    key: SettingKey,
) -> Result<SettingValue, IpcError> {
    comic_desktop::commands::settings_get(&state.app, key)
}

#[tauri::command]
fn settings_set(
    state: tauri::State<'_, ReaderState>,
    request: SettingsSetRequest,
) -> Result<(), IpcError> {
    comic_desktop::commands::settings_set(&state.app, request)
}

/// 打开一部漫画（文件或图片目录）。
#[tauri::command]
fn open_comic(
    state: tauri::State<'_, ReaderState>,
    request: OpenComicRequest,
) -> Result<OpenComicResult, IpcError> {
    let queue: Option<Vec<std::path::PathBuf>> = request
        .queue
        .as_ref()
        .map(|paths| paths.iter().map(std::path::PathBuf::from).collect());
    open_comic_inner(&state, &request.path, request.page, queue.as_deref())
}

/// 打开漫画的公共实现（`open_comic` 与「上一部 / 下一部」共用）。
fn open_comic_inner(
    state: &ReaderState,
    path: &str,
    page: Option<u32>,
    queue: Option<&[std::path::PathBuf]>,
) -> Result<OpenComicResult, IpcError> {
    // M8-3：每次打开前同步一次「外部 7z/unrar 后备」开关（设置随时可改）
    if let Ok(settings) = state.app.load_settings() {
        state
            .manager
            .set_external_archive_fallback(settings.external_archive_fallback);
    }
    let opened = state
        .manager
        .open_with_queue(path, page, queue)
        .map_err(|err| {
            tracing::warn!(path = %path, error = %err, "打开漫画失败");
            to_ipc(err)
        })?;
    tracing::info!(path = %path, pages = opened.page_count, "已打开漫画");
    // 新漫画套用设置里的默认调整值（READ-19：逐条记忆，未调整过才用默认）
    if opened.image_filters.is_empty() {
        if let Ok(settings) = state.app.load_settings() {
            if !settings.image_filters_default.is_empty() {
                if let Err(err) = state
                    .manager
                    .set_filters(&opened.session_id, &settings.image_filters_default)
                {
                    tracing::warn!(error = %err, "应用默认图像调整失败");
                }
            }
        }
    }
    Ok(OpenComicResult {
        raw_only: opened.raw_only,
        session_id: opened.session_id,
        title: opened.title,
        page_count: opened.page_count,
        current_page: opened.current_page,
    })
}

/// 阅读队列状态（READ-03：工具栏上一部/下一部与末尾提示）。
#[tauri::command]
fn reader_queue_info(
    state: tauri::State<'_, ReaderState>,
    session_id: String,
) -> Result<ReaderQueueDto, IpcError> {
    let queue = state
        .manager
        .queue_for_session(&session_id)
        .map_err(to_ipc)?;
    let previous = queue.peek(QueueDirection::Previous).map(queue_title);
    let next = queue.peek(QueueDirection::Next).map(queue_title);
    Ok(ReaderQueueDto {
        position: queue.position() as u32,
        total: queue.len() as u32,
        has_previous: previous.is_some(),
        has_next: next.is_some(),
        previous_title: previous,
        next_title: next,
    })
}

/// 打开队列里的上一部 / 下一部（READ-03）；队列两端或打开失败时返回 `None` 并保持当前漫画。
#[tauri::command]
fn reader_open_adjacent(
    state: tauri::State<'_, ReaderState>,
    session_id: String,
    direction: String,
) -> Result<Option<OpenComicResult>, IpcError> {
    let direction = QueueDirection::from_key(&direction).map_err(to_ipc)?;
    let Some(path) = state
        .manager
        .adjacent_path(&session_id, direction)
        .map_err(to_ipc)?
    else {
        return Ok(None);
    };
    let path = path.to_string_lossy().to_string();
    match open_comic_inner(&state, &path, None, None) {
        Ok(result) => {
            tracing::info!(path = %path, direction = ?direction, "已切换到相邻漫画");
            Ok(Some(result))
        }
        Err(err) => {
            // 打开失败保持当前漫画（READ-03 边界）
            tracing::warn!(path = %path, error = ?err, "相邻漫画打开失败");
            Err(err)
        }
    }
}

/// 读取会话状态（含屏划分）。
#[tauri::command]
fn reader_state(
    state: tauri::State<'_, ReaderState>,
    session_id: String,
) -> Result<ReaderStateDto, IpcError> {
    state_dto(&state.manager, &session_id)
}

/// 从会话 key（`f:<hash>:<pages>`）里取出内容哈希；格式不符时返回 `None`。
fn hash_from_session_key(key: &str) -> Option<String> {
    let mut parts = key.split(':');
    if parts.next()? != "f" {
        return None;
    }
    let hash = parts.next()?;
    if hash.is_empty() {
        return None;
    }
    Some(hash.to_string())
}

/// 通知书库“进度已更新”（书库侧秒级同步，见 M3 门槛 ≤300 ms）；书库没在跑时静默失败。
fn notify_library_progress(handle: &tauri::AppHandle, key: &str) {
    let Some(hash) = hash_from_session_key(key) else {
        return;
    };
    let data_root = handle.state::<ReaderState>().app.data_root.clone();
    let socket = comic_core::open_channel::library_progress_socket_path(&data_root);
    match comic_core::open_channel::send_progress_notice(&socket, &hash) {
        Ok(()) => tracing::debug!(hash = %hash, "已通知书库进度更新"),
        Err(err) => tracing::debug!(error = %err, "书库未在运行，跳过进度通知"),
    }
}

#[tauri::command]
fn reader_set_progress(
    app: tauri::AppHandle,
    state: tauri::State<'_, ReaderState>,
    session_id: String,
    page: u32,
    read: bool,
) -> Result<ReaderStateDto, IpcError> {
    let key = state
        .manager
        .summary(&session_id)
        .map(|summary| summary.key)
        .unwrap_or_default();
    state
        .manager
        .set_progress(&session_id, page, read)
        .map_err(to_ipc)?;
    notify_library_progress(&app, &key);
    state_dto(&state.manager, &session_id)
}

#[tauri::command]
fn reader_set_bookmark(
    state: tauri::State<'_, ReaderState>,
    session_id: String,
    slot: u32,
    page: Option<u32>,
) -> Result<ReaderStateDto, IpcError> {
    state
        .manager
        .set_bookmark(&session_id, slot as usize, page)
        .map_err(to_ipc)?;
    state_dto(&state.manager, &session_id)
}

#[tauri::command]
fn reader_set_layout(
    state: tauri::State<'_, ReaderState>,
    session_id: String,
    request: SetLayoutRequest,
) -> Result<ReaderStateDto, IpcError> {
    state
        .manager
        .set_layout(&session_id, layout_from_dto(request))
        .map_err(to_ipc)?;
    state_dto(&state.manager, &session_id)
}

#[tauri::command]
fn reader_recent(
    state: tauri::State<'_, ReaderState>,
    limit: u32,
) -> Result<Vec<RecentComicDto>, IpcError> {
    let entries = state.manager.recent(limit as usize).map_err(to_ipc)?;
    Ok(entries
        .into_iter()
        .map(|entry| RecentComicDto {
            hash: entry.hash,
            path: entry.path.display().to_string(),
            title: entry.title,
            page_count: entry.page_count,
            current_page: entry.current_page,
            opened_at: entry.opened_at,
        })
        .collect())
}

#[tauri::command]
fn reader_close(state: tauri::State<'_, ReaderState>, session_id: String) -> bool {
    state.manager.close(&session_id)
}

/// 设置图像调整（READ-19：亮度/对比度/伽马，`b{..}c{..}g{..}`）。
#[tauri::command]
fn reader_set_filters(
    state: tauri::State<'_, ReaderState>,
    request: ReaderFiltersRequest,
) -> Result<ReaderStateDto, IpcError> {
    comic_desktop::protocol::url::parse_filters_str(&request.filters).map_err(|reason| {
        IpcError::from(comic_core::error::AppError::InvalidInput(format!(
            "图像调整参数非法（{reason}）"
        )))
    })?;
    state
        .manager
        .set_filters(&request.session_id, &request.filters)
        .map_err(to_ipc)?;
    state_dto(&state.manager, &request.session_id)
}

/// 设置旋转（READ-10：逐页 / 应用全部页）。
#[tauri::command]
fn reader_set_rotation(
    state: tauri::State<'_, ReaderState>,
    request: ReaderRotationRequest,
) -> Result<ReaderStateDto, IpcError> {
    if !matches!(request.degrees % 360, 0 | 90 | 180 | 270) {
        return Err(IpcError::from(comic_core::error::AppError::InvalidInput(
            "旋转角度必须是 0/90/180/270".to_string(),
        )));
    }
    state
        .manager
        .set_rotation(&request.session_id, request.page, request.degrees)
        .map_err(to_ipc)?;
    state_dto(&state.manager, &request.session_id)
}

/// 内存快照（M2-15）：交付缓存占用、预算与是否进入降级。
#[tauri::command]
fn reader_memory_info(state: tauri::State<'_, ReaderState>) -> ReaderMemoryDto {
    let info = state.renderer.memory_info();
    ReaderMemoryDto {
        cache_bytes: info.cache_bytes as u64,
        capacity_bytes: info.capacity_bytes as u64,
        entries: info.entries as u32,
        degraded: info.degraded,
    }
}

/// 释放交付缓存（内存压力下的立即降级动作），返回释放的条目数。
#[tauri::command]
fn reader_clear_cache(state: tauri::State<'_, ReaderState>) -> u32 {
    let released = state.renderer.clear_cache() as u32;
    tracing::info!(released, "已释放交付缓存");
    released
}

/// 磁盘交付缓存快照（READ-31）：设置面板显示占用。
#[tauri::command]
fn reader_page_cache_stats(state: tauri::State<'_, ReaderState>) -> ReaderPageCacheStatsDto {
    let directory = paths::default_app_cache_root()
        .map(|root| {
            paths::reader_page_cache_dir(&root)
                .to_string_lossy()
                .to_string()
        })
        .unwrap_or_default();
    match state.renderer.disk_cache() {
        Some(cache) => {
            let stats = cache.stats();
            ReaderPageCacheStatsDto {
                bytes: stats.bytes,
                capacity_bytes: stats.capacity_bytes,
                entries: stats.entries,
                directory,
            }
        }
        None => ReaderPageCacheStatsDto {
            bytes: 0,
            capacity_bytes: 0,
            entries: 0,
            directory,
        },
    }
}

/// 清空磁盘交付缓存，返回释放的字节数。
#[tauri::command]
fn reader_clear_page_cache(state: tauri::State<'_, ReaderState>) -> u64 {
    let freed = state
        .renderer
        .disk_cache()
        .map(|cache| cache.clear())
        .unwrap_or(0);
    tracing::info!(freed, "已清空磁盘交付缓存");
    freed
}

/// 设置磁盘交付缓存上限（MB；0 = 关闭并清空）。
///
/// 独立命令（而不是通用 `settings_set`）：改设置的同时要把新预算应用到正在运行的缓存上，
/// 并落盘保存，保证下次启动一致。
#[tauri::command]
fn reader_set_page_cache_mb(
    state: tauri::State<'_, ReaderState>,
    mb: u32,
) -> Result<ReaderPageCacheStatsDto, IpcError> {
    if mb > 8192 {
        return Err(IpcError::from(comic_core::error::AppError::InvalidInput(
            "pageCacheMb 必须在 0..=8192（0 = 关闭）".to_string(),
        )));
    }
    let mut settings = state.app.load_settings().unwrap_or_default();
    settings.page_cache_mb = mb;
    state.app.save_settings(&settings).map_err(IpcError::from)?;
    if let Some(cache) = state.renderer.disk_cache() {
        cache.set_capacity(u64::from(mb) * 1024 * 1024);
    }
    tracing::info!(mb, "已更新磁盘交付缓存上限");
    Ok(reader_page_cache_stats(state))
}

/// 启动参数中的漫画路径（前端挂载后调用一次；无则为 null）。
#[tauri::command]
fn reader_cli_path(state: tauri::State<'_, ReaderState>) -> Option<String> {
    state.cli_path.clone()
}

/// 取走 socket 打开通道收到的待打开路径（前端挂载后调用一次）。
#[tauri::command]
fn reader_take_pending_path(state: tauri::State<'_, ReaderState>) -> Option<String> {
    state
        .pending_open
        .lock()
        .ok()
        .and_then(|mut pending| pending.take())
}

/// 保存当前页 / 导出页码范围（READ-22）。
///
/// 导出可能持续数秒，命令立即返回；进度与结果通过事件推送：
/// `reader-export-progress`（done/total/page）、`reader-export-done`（汇总）、
/// `reader-export-failed`（错误文案）。取消用 [`reader_export_cancel`]。
#[tauri::command]
fn reader_export_pages(
    state: tauri::State<'_, ReaderState>,
    handle: tauri::AppHandle,
    request: ReaderExportRequest,
) -> Result<(), IpcError> {
    let (session_id, core_request) = export_request_from_dto(request).map_err(to_ipc)?;
    let filters = if core_request.apply_filters {
        let raw = state
            .manager
            .summary(&session_id)
            .map_err(to_ipc)?
            .image_filters;
        let parsed = comic_desktop::protocol::url::parse_filters_str(&raw).map_err(|reason| {
            IpcError::from(comic_core::error::AppError::InvalidInput(format!(
                "图像调整参数非法（{reason}）"
            )))
        })?;
        comic_imaging::Filters {
            brightness: parsed.brightness,
            contrast: parsed.contrast,
            gamma: parsed.gamma,
        }
    } else {
        comic_imaging::Filters::NONE
    };

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut slot = state.export_cancel.lock().map_err(|_| {
            IpcError::from(comic_core::error::AppError::Internal("导出锁失效".into()))
        })?;
        if slot.is_some() {
            return Err(IpcError::from(comic_core::error::AppError::InvalidInput(
                "已有导出任务在进行，请等待完成或取消".to_string(),
            )));
        }
        *slot = Some(Arc::clone(&cancel));
    }

    let manager = Arc::clone(&state.manager);
    std::thread::spawn(move || {
        let progress_handle = handle.clone();
        let progress_cancel = Arc::clone(&cancel);
        let mut on_progress = move |progress: ExportProgress| {
            let _ = progress_handle.emit(
                "reader-export-progress",
                serde_json::json!({
                    "done": progress.done,
                    "total": progress.total,
                    "page": progress.page,
                }),
            );
            !progress_cancel.load(Ordering::Relaxed)
        };
        let outcome = manager.export_pages(
            &session_id,
            ExportJob {
                request: &core_request,
                filters,
                on_progress: Some(&mut on_progress),
            },
        );
        drop(on_progress);
        match outcome {
            Ok(summary) => {
                if let Err(err) = handle.emit("reader-export-done", export_summary_to_dto(summary))
                {
                    tracing::warn!(error = %err, "导出完成事件发送失败");
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "导出失败");
                if let Err(emit_err) = handle.emit("reader-export-failed", err.to_string()) {
                    tracing::warn!(error = %emit_err, "导出失败事件发送失败");
                }
            }
        }

        // 只清理属于本次任务的标志，避免清掉后来的导出任务
        let state = handle.state::<ReaderState>();
        if let Ok(mut slot) = state.export_cancel.lock() {
            if slot.as_ref().is_some_and(|flag| Arc::ptr_eq(flag, &cancel)) {
                *slot = None;
            }
        }
    });
    Ok(())
}

/// 取消正在运行的导出任务（已完成的部分保留，见 READ-22）。
#[tauri::command]
fn reader_export_cancel(state: tauri::State<'_, ReaderState>) -> bool {
    match state.export_cancel.lock() {
        Ok(slot) => match slot.as_ref() {
            Some(flag) => {
                flag.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        },
        Err(_) => false,
    }
}

/// 导出前的同名文件预检（READ-22：提示「覆盖 / 全部覆盖 / 跳过 / 取消」）。
#[tauri::command]
fn reader_export_conflicts(
    state: tauri::State<'_, ReaderState>,
    request: ReaderExportRequest,
) -> Result<Vec<String>, IpcError> {
    let (session_id, core_request) = export_request_from_dto(request).map_err(to_ipc)?;
    let conflicts = state
        .manager
        .export_conflicts(&session_id, &core_request)
        .map_err(to_ipc)?;
    Ok(conflicts
        .into_iter()
        .map(|path| path.display().to_string())
        .collect())
}

/// 文件问题清单（READ-30）：损坏/加密/截断的页与原因（原因已脱敏）。
#[tauri::command]
fn reader_problems(
    state: tauri::State<'_, ReaderState>,
    session_id: String,
) -> Result<Vec<PageProblemDto>, IpcError> {
    let problems = state.manager.problems(&session_id).map_err(to_ipc)?;
    Ok(problems.into_iter().map(problem_to_dto).collect())
}

/// 跳过损坏页并返回下一可读页（READ-30；跳过后该页交付占位图，不再重试）。
#[tauri::command]
fn reader_skip_problem(
    state: tauri::State<'_, ReaderState>,
    request: ReaderSkipProblemRequest,
) -> Result<Option<u32>, IpcError> {
    let next = state
        .manager
        .skip_problem(&request.session_id, request.page)
        .map_err(to_ipc)?;
    tracing::info!(page = request.page, next = ?next, "已跳过问题页");
    Ok(next)
}

fn problem_to_dto(problem: comic_reader_core::PageProblem) -> PageProblemDto {
    PageProblemDto {
        page: problem.page,
        kind: match problem.kind {
            ProblemKind::Encrypted => ReaderProblemKind::Encrypted,
            ProblemKind::Corrupt => ReaderProblemKind::Corrupt,
            ProblemKind::Truncated => ReaderProblemKind::Truncated,
            ProblemKind::Unsupported => ReaderProblemKind::Unsupported,
            ProblemKind::Unknown => ReaderProblemKind::Unknown,
        },
        reason: problem.reason,
        skipped: problem.skipped,
    }
}

/// 启动本机打开通道：书库应用优先通过它把路径交给**已运行**的阅读器（见 M3-14）。
/// 已有实例在监听（正常情况：本应用就是那个实例）或平台不支持时只记日志。
fn start_open_listener(handle: tauri::AppHandle) {
    let data_root = handle.state::<ReaderState>().app.data_root.clone();
    let socket_path = comic_core::open_channel::reader_open_socket_path(&data_root);
    let listener = match comic_core::open_channel::bind_open_listener(&socket_path) {
        Ok(listener) => listener,
        Err(err) => {
            tracing::warn!(path = %socket_path.display(), error = %err, "打开通道未启动");
            return;
        }
    };
    tracing::info!(path = %socket_path.display(), "打开通道已监听（socket 优先）");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            match comic_core::open_channel::read_open_request(stream) {
                Ok(path) => {
                    let path = path.to_string_lossy().to_string();
                    tracing::info!(path = %path, "收到 socket 打开请求");
                    {
                        let state = handle.state::<ReaderState>();
                        if let Ok(mut pending) = state.pending_open.lock() {
                            *pending = Some(path.clone());
                        }
                    }
                    if let Err(err) = handle.emit("reader-open-request", path) {
                        tracing::warn!(error = %err, "打开请求事件发送失败（前端可用取待打开路径兜底）");
                    }
                }
                Err(err) => tracing::warn!(error = %err, "打开请求无效"),
            }
        }
    });
}

/// 前端日志（排查 WebView 侧问题：图片是否真的加载成功）。
#[tauri::command]
fn frontend_log(level: String, message: String) {
    match level.as_str() {
        "error" => tracing::error!(target: "frontend", "{message}"),
        "warn" => tracing::warn!(target: "frontend", "{message}"),
        _ => tracing::info!(target: "frontend", "{message}"),
    }
}

/// 页尺寸清单（连续滚动占位；首次调用会探测各页头部）。
#[tauri::command]
fn reader_page_info(
    state: tauri::State<'_, ReaderState>,
    session_id: String,
) -> Result<PageInfoDto, IpcError> {
    let summary = state.manager.summary(&session_id).map_err(to_ipc)?;
    let sizes = state.manager.page_sizes(&session_id).map_err(to_ipc)?;
    Ok(PageInfoDto {
        page_count: summary.page_count,
        sizes: sizes
            .into_iter()
            .map(|size| size.map(|(width, height)| PageSize { width, height }))
            .collect(),
    })
}

fn state_dto(manager: &SessionManager, session_id: &str) -> Result<ReaderStateDto, IpcError> {
    let summary = manager.summary(session_id).map_err(to_ipc)?;
    let spreads = manager.spreads(session_id).map_err(to_ipc)?;
    let raw_only = manager.is_raw_only(&summary.key).unwrap_or(false);
    Ok(ReaderStateDto {
        session_id: summary.session_id,
        raw_only,
        image_filters: summary.image_filters,
        rotation: summary.rotation,
        page_rotations: summary.page_rotation,
        key: summary.key,
        title: summary.title,
        page_count: summary.page_count,
        current_page: summary.current_page,
        read: summary.read,
        bookmarks: summary.bookmarks,
        layout: layout_to_dto(summary.layout),
        spreads,
    })
}

fn to_ipc(err: comic_reader_core::ReaderError) -> IpcError {
    IpcError::from(comic_core::error::AppError::from(err))
}

/// IPC DTO → 会话层导出请求（格式 / 命名 / 覆盖策略都是字符串键，非法值在此拦下）。
fn export_request_from_dto(
    dto: ReaderExportRequest,
) -> Result<(String, ExportRequest), ReaderError> {
    let format = ExportFormat::from_key(&dto.format)?;
    let overwrite = OverwritePolicy::from_key(&dto.overwrite)?;
    let naming = match dto.naming {
        ReaderExportNaming::Pattern { prefix } => ExportNaming::Pattern { prefix },
        ReaderExportNaming::Exact { file_name } => ExportNaming::Exact { file_name },
    };
    Ok((
        dto.session_id,
        ExportRequest {
            range: dto.range,
            dir: std::path::PathBuf::from(dto.dir),
            format,
            quality: dto.quality,
            apply_filters: dto.apply_filters,
            naming,
            overwrite,
        },
    ))
}

fn export_summary_to_dto(summary: ExportSummary) -> ReaderExportSummaryDto {
    ReaderExportSummaryDto {
        written: summary.written,
        skipped: summary.skipped,
        failed: summary.failed,
        cancelled: summary.cancelled,
        pages: summary.pages,
        dir: summary.dir.display().to_string(),
    }
}

fn layout_from_dto(dto: SetLayoutRequest) -> LayoutOptions {
    LayoutOptions {
        mode: core_mode(dto.mode),
        direction: core_direction(dto.direction),
        cover_single: dto.cover_single,
        offset: dto.offset,
    }
}

fn layout_to_dto(layout: LayoutOptions) -> LayoutDto {
    LayoutDto {
        mode: ipc_mode(layout.mode),
        direction: ipc_direction(layout.direction),
        cover_single: layout.cover_single,
        offset: layout.offset,
    }
}

fn core_mode(mode: ViewMode) -> CoreViewMode {
    match mode {
        ViewMode::Single => CoreViewMode::Single,
        ViewMode::Double => CoreViewMode::Double,
        ViewMode::Continuous => CoreViewMode::Continuous,
    }
}

fn ipc_mode(mode: CoreViewMode) -> ViewMode {
    match mode {
        CoreViewMode::Single => ViewMode::Single,
        CoreViewMode::Double => ViewMode::Double,
        CoreViewMode::Continuous => ViewMode::Continuous,
    }
}

fn core_direction(direction: ReadingDirection) -> CoreDirection {
    match direction {
        ReadingDirection::LeftToRight => CoreDirection::LeftToRight,
        ReadingDirection::RightToLeft => CoreDirection::RightToLeft,
    }
}

fn ipc_direction(direction: CoreDirection) -> ReadingDirection {
    match direction {
        CoreDirection::LeftToRight => ReadingDirection::LeftToRight,
        CoreDirection::RightToLeft => ReadingDirection::RightToLeft,
    }
}

/// 启动 Tauri 应用。
pub fn run() {
    let state = ReaderState::new();

    let log_level = if cfg!(debug_assertions) {
        "debug"
    } else {
        "info"
    };
    if let Ok(guard) =
        comic_core::logging::init(&paths::logs_dir(&state.app.data_root), "reader", log_level)
    {
        // 保持 guard 存活到进程结束，确保日志刷盘
        std::mem::forget(guard);
    }
    comic_core::panic::install_panic_hook();
    tracing::info!(
        version = VERSION,
        build = option_env!("CS_BUILD_ID").unwrap_or("dev"),
        data_root = %state.app.data_root.display(),
        "Comic Reader 启动"
    );
    comic_desktop::prewarm_image_codecs();

    // 缓存状态在日志初始化之后补记一次（`ReaderState::new()` 早于日志初始化，那里的日志会被丢掉）
    if let Some(cache) = state.renderer.disk_cache() {
        let stats = cache.stats();
        tracing::info!(
            entries = stats.entries,
            bytes = stats.bytes,
            capacity_bytes = stats.capacity_bytes,
            "磁盘交付缓存已就绪"
        );
    }

    let renderer = Arc::clone(&state.renderer);

    let builder = tauri::Builder::default()
        .setup(|app| {
            start_open_listener(app.handle().clone());
            // 初始窗口铺满显示器可用区域（不再每次手动双击标题栏放大）
            if let Some(window) = app.get_webview_window("main") {
                if let Err(err) = comic_desktop::window::apply_work_area(&window) {
                    tracing::warn!(error = %err, "初始窗口布局失败，沿用配置尺寸");
                }
                let _ = window.show();
                tracing::debug!(
                    visible = window.is_visible().unwrap_or(false),
                    "主窗口已显示"
                );
            }
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            app_info,
            ping,
            settings_get,
            settings_set,
            open_comic,
            reader_queue_info,
            reader_open_adjacent,
            reader_state,
            reader_set_progress,
            reader_set_bookmark,
            reader_set_layout,
            reader_recent,
            reader_close,
            reader_page_info,
            reader_cli_path,
            reader_memory_info,
            reader_page_cache_stats,
            reader_clear_page_cache,
            reader_set_page_cache_mb,
            reader_set_filters,
            reader_set_rotation,
            reader_export_pages,
            reader_export_conflicts,
            reader_export_cancel,
            reader_problems,
            reader_skip_problem,
            reader_clear_cache,
            reader_take_pending_path,
            frontend_log
        ]);

    let builder = register_with_renderer(builder, renderer);

    match builder.run(tauri::generate_context!()) {
        Ok(()) => {}
        Err(err) => {
            tracing::error!(error = %err, "阅读器退出：启动失败");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_conversion_round_trips() {
        let layout = LayoutOptions::default();
        let dto = layout_to_dto(layout);
        assert_eq!(dto.mode, ViewMode::Double);
        assert_eq!(dto.direction, ReadingDirection::LeftToRight);
        assert!(dto.cover_single);
        let request = SetLayoutRequest {
            mode: dto.mode,
            direction: dto.direction,
            cover_single: dto.cover_single,
            offset: dto.offset,
        };
        assert_eq!(layout_from_dto(request), layout);
    }

    #[test]
    fn mode_and_direction_mapping_is_total() {
        for mode in [ViewMode::Single, ViewMode::Double, ViewMode::Continuous] {
            assert_eq!(ipc_mode(core_mode(mode)), mode);
        }
        for direction in [ReadingDirection::LeftToRight, ReadingDirection::RightToLeft] {
            assert_eq!(ipc_direction(core_direction(direction)), direction);
        }
    }

    #[test]
    fn export_request_maps_keys_and_naming() {
        let dto = ReaderExportRequest {
            session_id: "sess-1".to_string(),
            range: "5-6".to_string(),
            dir: "/tmp/out".to_string(),
            format: "png".to_string(),
            quality: 80,
            apply_filters: true,
            naming: ReaderExportNaming::Exact {
                file_name: "第5页.png".to_string(),
            },
            overwrite: "overwrite".to_string(),
        };
        let (session_id, request) = export_request_from_dto(dto).expect("映射导出请求");
        assert_eq!(session_id, "sess-1");
        assert_eq!(request.format, ExportFormat::Png);
        assert_eq!(request.overwrite, OverwritePolicy::Overwrite);
        assert_eq!(
            request.naming,
            ExportNaming::Exact {
                file_name: "第5页.png".to_string()
            }
        );
        assert_eq!(request.dir, std::path::PathBuf::from("/tmp/out"));
    }

    #[test]
    fn export_request_rejects_unknown_keys() {
        let dto = ReaderExportRequest {
            session_id: "sess-1".to_string(),
            range: "1".to_string(),
            dir: "/tmp/out".to_string(),
            format: "gif".to_string(),
            quality: 80,
            apply_filters: false,
            naming: ReaderExportNaming::Pattern {
                prefix: "星落 7".to_string(),
            },
            overwrite: "skip".to_string(),
        };
        let err = export_request_from_dto(dto).expect_err("未知格式应报错");
        assert!(err.to_string().contains("导出格式不支持"), "实际：{err}");
    }

    #[test]
    fn export_summary_maps_to_dto() {
        let dto = export_summary_to_dto(ExportSummary {
            written: 2,
            skipped: 1,
            failed: 0,
            cancelled: true,
            pages: vec![5, 6],
            dir: std::path::PathBuf::from("/tmp/out"),
        });
        assert_eq!(dto.written, 2);
        assert!(dto.cancelled);
        assert_eq!(dto.pages, vec![5, 6]);
        assert_eq!(dto.dir, "/tmp/out");
    }
}

#[cfg(test)]
mod progress_notice_tests {
    use super::hash_from_session_key;

    #[test]
    fn extracts_hash_from_session_key() {
        assert_eq!(
            hash_from_session_key("f:13dbffee6f3f9120e8f8ef49b95c796effb9a0c9:980"),
            Some("13dbffee6f3f9120e8f8ef49b95c796effb9a0c9".to_string())
        );
        assert_eq!(
            hash_from_session_key("d:/tmp/a.cbz"),
            None,
            "目录会话没有内容哈希"
        );
        assert_eq!(hash_from_session_key("f::980"), None);
        assert_eq!(hash_from_session_key("f:abc"), Some("abc".to_string()));
    }
}
