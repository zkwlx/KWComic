//! 书库应用：Tauri 装配 + IPC 命令。业务逻辑在 `comic-library-core`。
//!
//! 数据流（见 AGENTS.md）：库句柄由 `LibraryState.current` 持有（唯一写入方是
//! `library_create` / `library_open`），消费方是扫描、查询与 `cover://` 协议。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod tray;
pub mod watch;

use std::sync::{Arc, Mutex};

use comic_core::clock::{Clock, SystemClock};
use comic_core::error::IpcError;
use comic_core::paths;
use comic_desktop::state::AppState;
use comic_ipc::{
    AppInfo, AssignNumberRowDto, AssignNumbersApplyRequest, AssignNumbersApplyResultDto,
    AssignNumbersConflictDto, AssignNumbersLastRunDto, AssignNumbersOptionsDto,
    AssignNumbersPreviewDto, AssignNumbersPreviewRequest, AssignNumbersUndoRequest,
    AssignNumbersUndoResultDto, BackupEntryDto, ComicMetadataDto, ComicMetadataPatchDto,
    ComicRowDto, ComicTaxonomyDto, ComicUpdateMetadataBatchRequest, ComicUpdateMetadataRequest,
    ComicVineApplyRequest, ComicVineIssueDto, ComicVineVolumeDto, CoverCacheStatsDto,
    CoverExportRequest, CoverExportSummaryDto, DuplicateCopyDto, DuplicateGroupDto,
    DuplicateIgnoreRequest, DuplicatesDeleteRequest, DuplicatesDeleteResultDto,
    DuplicatesExportRequest, DuplicatesReportDto, DuplicatesRequest, FolderNodeDto, LabelDto,
    LargestComicDto, LibraryCreateRequest, LibraryDiagnosisDto, LibraryEntryDto, LibraryFilter,
    LibraryImportRequest, LibraryImportResultDto, LibraryInfoDto, LibraryNavigationStateDto,
    LibraryPreferenceDto, LibraryProgressRequest, LibraryRatingRequest,
    LibraryRegistryRenameRequest, LibraryRelocateRequest, LibrarySearchRequest,
    LibrarySetTypeRequest, LibrarySortDirection, LibrarySortKey, LibraryStatsDto,
    MaintenanceBackupRequest, MaintenanceRepairRequest, MaintenanceRestoreRequest,
    MetadataExportRequest, MetadataWritebackResultDto, NameCreateRequest, OrganizeApplyRequest,
    OrganizeApplyResultDto, OrganizePreviewRequest, OrganizeRenameRowDto, OrganizeUndoRequest,
    OrganizeUndoResultDto, PingResult, ReadingListDto, ReadingListReorderRequest, RebuildReportDto,
    RenameRequest, RepairReportDto, RestoreOutcomeDto, ScanProgressDto, ScanSummaryDto,
    SearchFieldDto, SettingKey, SettingValue, SettingsSetRequest, StatsBucketDto,
    TaxonomyAssignRequest, ThirdPartyStatusDto, UnfinishedOrganizeDto, ViewCountsDto,
    YdbExportRequest, YdbExportResultDto, YdbImportRequest, YdbImportResultDto, YdbPreviewDto,
    YdbPreviewEntryDto,
};
use comic_library_core::{
    AssignNumberRow, AssignNumberStatus, AssignNumbersOptions, ComicVineClient, CoverExportFormat,
    FolderNode, IssueHit, Label, LibraryError, LibraryFilter as CoreFilter, LibraryInfo,
    LibraryRegistry, LibraryStore, MetadataDetail, MetadataPatch, ReadingList, RenameRow,
    RenameStatus, ScanOptions, ScanSummary, SearchQuery, SortDirection as CoreSortDirection,
    SortKey, ViewCounts, VolumeHit, WritebackMode, rescan_comic, scan_library,
};
use tauri::http::{Response, StatusCode};
use tauri::{Emitter, Manager};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 书库应用状态：应用信息 + 当前打开的库。
/// 搜索结果计数的 5 秒缓存（LIB-10：总数单独查询并缓存）。
#[derive(Default)]
pub struct SearchCountCache {
    entry: Mutex<Option<(String, std::time::Instant, u32)>>,
}

pub struct LibraryState {
    pub app: Arc<AppState>,
    /// 当前库句柄；`None` 表示还没有选择库。
    pub current: Mutex<Option<Arc<LibraryStore>>>,
    /// 多库注册表（`libraries.json`，见 LIB-36）。
    pub registry: Mutex<LibraryRegistry>,
    /// 搜索结果计数缓存（5 秒）。
    pub search_count: SearchCountCache,
    /// 库内容监听（LIB-03 的“自动检测”）；打开/新建库时替换。
    pub watcher: Mutex<Option<watch::LibraryWatcher>>,
    /// 正在进行的扫描的取消标志（None = 没有扫描在跑）。
    pub scan_cancel: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    /// 启动参数里的目录（拖放/命令行打开库或建库时由前端取走）。
    pub cli_path: Option<String>,
    /// 自动更新是否暂停（LIB-35：托盘菜单与界面开关共用）。
    pub scan_paused: std::sync::atomic::AtomicBool,
}

impl LibraryState {
    /// 把一条库记录写进注册表（建库/打开库都会刷新最近打开时间）。
    fn touch_registry(&self, path: &str, name: &str) {
        let result = self
            .registry
            .lock()
            .map_err(|_| LibraryErrorShim::Lock)
            .and_then(|mut registry| {
                registry
                    .upsert(path, name, comic_core::clock::SystemClock.now_unix())
                    .map_err(|_| LibraryErrorShim::Write)
            });
        if result.is_err() {
            tracing::warn!(path, "库注册表写入失败（不影响本次打开）");
        }
    }

    pub fn new() -> Self {
        let data_root = paths::default_app_data_root()
            .unwrap_or_else(|| std::path::PathBuf::from(".comic-suite"));
        let app = Arc::new(AppState::new(
            "Comic Library",
            VERSION,
            option_env!("CS_BUILD_ID").unwrap_or("dev"),
            &data_root,
            paths::library_settings_path(&data_root),
        ));
        let cli_path = std::env::args()
            .skip(1)
            .find(|arg| !arg.starts_with('-') && std::path::Path::new(arg).is_dir());
        let registry = LibraryRegistry::load(paths::libraries_registry_path(&data_root));
        Self {
            app,
            current: Mutex::new(None),
            registry: Mutex::new(registry),
            search_count: SearchCountCache::default(),
            watcher: Mutex::new(None),
            scan_cancel: Mutex::new(None),
            cli_path,
            scan_paused: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// 为当前库启动（或替换）文件系统监听；失败不阻塞打开库。
    fn restart_watcher(&self, app: &tauri::AppHandle) {
        let Some(root) = self
            .current
            .lock()
            .ok()
            .and_then(|current| current.as_ref().map(|store| store.root().to_path_buf()))
        else {
            return;
        };
        match watch::start(app, root) {
            Ok(watcher) => {
                if let Ok(mut slot) = self.watcher.lock() {
                    *slot = Some(watcher);
                }
            }
            Err(err) => tracing::warn!(error = %err, "库内容监听启动失败，仍按定时扫描兜底"),
        }
    }

    fn store(&self) -> Result<Arc<LibraryStore>, IpcError> {
        self.current
            .lock()
            .map_err(|_| internal("库状态锁失效"))?
            .clone()
            .ok_or_else(|| not_found("还没有打开任何库"))
    }
}

impl Default for LibraryState {
    fn default() -> Self {
        Self::new()
    }
}

/// 注册表写入失败时的内部标记（只用于日志，不向用户暴露）。
enum LibraryErrorShim {
    Lock,
    Write,
}

fn internal(message: &str) -> IpcError {
    IpcError::from(comic_core::error::AppError::Internal(message.to_string()))
}

fn not_found(message: &str) -> IpcError {
    IpcError::from(comic_core::error::AppError::NotFound(message.to_string()))
}

fn invalid(message: &str) -> IpcError {
    IpcError::from(comic_core::error::AppError::InvalidInput(
        message.to_string(),
    ))
}

fn to_ipc(err: comic_library_core::LibraryError) -> IpcError {
    IpcError::from(comic_core::error::AppError::from(err))
}

fn info_dto(info: LibraryInfo) -> LibraryInfoDto {
    LibraryInfoDto {
        name: info.name,
        root_path: info.root_path,
        comic_count: info.comic_count,
        folder_count: info.folder_count,
    }
}

fn rows_dto(rows: Vec<comic_library_core::ComicRow>) -> Vec<ComicRowDto> {
    rows.into_iter()
        .map(|row| ComicRowDto {
            id: row.id,
            file_name: row.file_name,
            path: row.path,
            page_count: row.page_count,
            has_cover: row.cover_file.is_some(),
            title: row.title,
            series: row.series,
            number: row.number,
            writer: row.writer,
            publisher: row.publisher,
            year: row.year,
            read: row.read,
            current_page: row.current_page,
            rating: row.rating,
            cover_page: row.cover_page,
            cover_stamp: row.cover_stamp,
            missing: row.missing,
            favorite: row.favorite,
            size_bytes: row.size_bytes,
            added_at: row.added_at,
            type_id: row.type_id,
        })
        .collect()
}

fn folder_dto(node: FolderNode) -> FolderNodeDto {
    FolderNodeDto {
        id: node.id,
        parent_id: node.parent_id,
        name: node.name,
        path: node.path,
        comic_count: node.comic_count,
        total_comic_count: node.total_comic_count,
        folder_count: node.folder_count,
    }
}

fn view_counts_dto(counts: ViewCounts) -> ViewCountsDto {
    ViewCountsDto {
        all: counts.all,
        unread: counts.unread,
        in_progress: counts.in_progress,
        highly_rated: counts.highly_rated,
        recent: counts.recent,
        missing: counts.missing,
        favorites: counts.favorites,
    }
}

#[tauri::command]
fn app_info(state: tauri::State<'_, LibraryState>) -> AppInfo {
    tracing::info!("前端已连接（app_info）");
    comic_desktop::commands::app_info(&state.app)
}

#[tauri::command]
fn ping(state: tauri::State<'_, LibraryState>) -> PingResult {
    comic_desktop::commands::ping(&state.app)
}

#[tauri::command]
fn settings_get(
    state: tauri::State<'_, LibraryState>,
    key: SettingKey,
) -> Result<SettingValue, IpcError> {
    comic_desktop::commands::settings_get(&state.app, key)
}

#[tauri::command]
fn settings_set(
    state: tauri::State<'_, LibraryState>,
    request: SettingsSetRequest,
) -> Result<(), IpcError> {
    comic_desktop::commands::settings_set(&state.app, request)
}

/// 建库：在选定目录创建 `.comiclibrarian/` 并设为当前库。
#[tauri::command]
fn library_create(
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
    request: LibraryCreateRequest,
) -> Result<LibraryInfoDto, IpcError> {
    let store = LibraryStore::create(&request.path, &request.name).map_err(to_ipc)?;
    state.touch_registry(&request.path, &request.name);
    tracing::info!(path = %request.path, name = %request.name, "已创建库");
    let info = store.info().map_err(to_ipc)?;
    *state.current.lock().map_err(|_| internal("库状态锁失效"))? = Some(Arc::new(store));
    state.restart_watcher(&app);
    Ok(info_dto(info))
}

/// 打开已有库。
#[tauri::command]
fn library_open(
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
    path: String,
) -> Result<LibraryInfoDto, IpcError> {
    let store = LibraryStore::open(&path).map_err(to_ipc)?;
    // 每日首次打开自动备份（LIB-30；失败不影响打开）
    if let Err(error) = store.maybe_auto_backup(SystemClock.now_unix()) {
        tracing::warn!(error = %error, "自动备份失败（不影响打开库）");
    }
    let info = store.info().map_err(to_ipc)?;
    state.touch_registry(&path, &info.name);
    tracing::info!(path = %path, comics = info.comic_count, "已打开库");
    *state.current.lock().map_err(|_| internal("库状态锁失效"))? = Some(Arc::new(store));
    state.restart_watcher(&app);
    Ok(info_dto(info))
}

/// 当前库信息；没有库时返回 null。
#[tauri::command]
fn library_info(state: tauri::State<'_, LibraryState>) -> Result<Option<LibraryInfoDto>, IpcError> {
    let current = state
        .current
        .lock()
        .map_err(|_| internal("库状态锁失效"))?
        .clone();
    match current {
        Some(store) => Ok(Some(info_dto(store.info().map_err(to_ipc)?))),
        None => Ok(None),
    }
}

/// 新建目录（LIB-33）。
#[tauri::command]
fn library_create_folder(
    state: tauri::State<'_, LibraryState>,
    parent_id: Option<i64>,
    name: String,
) -> Result<i64, IpcError> {
    state
        .store()?
        .create_folder(parent_id, &name)
        .map_err(to_ipc)
}

/// 重命名目录（磁盘 + 库内路径前缀一起更新）。
#[tauri::command]
fn library_rename_folder(
    state: tauri::State<'_, LibraryState>,
    folder_id: i64,
    name: String,
) -> Result<(), IpcError> {
    state
        .store()?
        .rename_folder(folder_id, &name)
        .map_err(to_ipc)
}

/// 删除目录（整棵目录树移入废纸篓，并删除库记录），返回删除的漫画记录数。
#[tauri::command]
fn library_delete_folder(
    state: tauri::State<'_, LibraryState>,
    folder_id: i64,
) -> Result<u32, IpcError> {
    state.store()?.delete_folder(folder_id).map_err(to_ipc)
}

/// 拖入导入：把外部文件/目录复制进当前库（或指定目录），随后增量扫描。
#[tauri::command]
fn library_import_paths(
    state: tauri::State<'_, LibraryState>,
    request: LibraryImportRequest,
) -> Result<LibraryImportResultDto, IpcError> {
    let store = state.store()?;
    let result = store
        .import_paths(&request.paths, request.folder_id)
        .map_err(to_ipc)?;
    let summary = scan_library(&store, ScanOptions::default()).map_err(to_ipc)?;
    tracing::info!(
        imported = result.imported,
        skipped = result.skipped.len(),
        added = summary.added,
        "拖入导入并扫描完成"
    );
    Ok(LibraryImportResultDto {
        imported: result.imported,
        skipped: result.skipped,
        summary: ScanSummaryDto {
            added: summary.added,
            updated: summary.updated,
            skipped: summary.skipped,
            failed: summary.failed,
            missing: summary.missing,
            cancelled: summary.cancelled,
        },
    })
}

/// 启动一次可取消的扫描（后台线程 + 进度事件；封面在首次扫描时生成）。
///
/// 返回 `false` 表示已有扫描在跑。扫描完成后 emit `library-scan-done`（含汇总），
/// 进度通过 `library-scan-progress` 推送；取消用 `library_scan_cancel`。
#[tauri::command]
fn library_scan_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
) -> Result<bool, IpcError> {
    if state.scan_paused.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(invalid("自动更新已暂停（可在托盘菜单或信息面板恢复）"));
    }
    let mut slot = state
        .scan_cancel
        .lock()
        .map_err(|_| internal("扫描状态锁失效"))?;
    if slot.is_some() {
        return Ok(false);
    }
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    *slot = Some(Arc::clone(&cancel));
    drop(slot);

    let store = state.store()?;
    let handle = app.clone();
    std::thread::spawn(move || {
        let progress_handle = handle.clone();
        let options = ScanOptions {
            extract_covers: true,
            max_files: 0,
            cancel: Some(Arc::clone(&cancel)),
            on_progress: Some(Box::new(move |progress| {
                let _ = progress_handle.emit(
                    "library-scan-progress",
                    ScanProgressDto {
                        scanned: progress.scanned,
                        total: progress.total,
                        added: progress.added,
                        updated: progress.updated,
                        skipped: progress.skipped,
                        failed: progress.failed,
                    },
                );
            })),
        };
        match scan_library(&store, options) {
            Ok(summary) => {
                tracing::info!(
                    added = summary.added,
                    updated = summary.updated,
                    skipped = summary.skipped,
                    failed = summary.failed,
                    missing = summary.missing,
                    cancelled = summary.cancelled,
                    "库扫描完成"
                );
                let dto = ScanSummaryDto {
                    added: summary.added,
                    updated: summary.updated,
                    skipped: summary.skipped,
                    failed: summary.failed,
                    missing: summary.missing,
                    cancelled: summary.cancelled,
                };
                let _ = handle.emit("library-scan-done", dto);
            }
            Err(err) => {
                tracing::warn!(error = %err, "库扫描失败");
                let _ = handle.emit("library-scan-failed", err.to_string());
            }
        }
        let state = handle.state::<LibraryState>();
        if let Ok(mut slot) = state.scan_cancel.lock() {
            *slot = None;
        }
        // 托盘菜单里的「继续阅读」跟着最新扫描结果刷新
        tray::refresh(&handle, &state);
    });
    Ok(true)
}

/// 取消正在进行的扫描（已入库的部分保留，重新扫描即续做）。
#[tauri::command]
fn library_scan_cancel(state: tauri::State<'_, LibraryState>) -> Result<bool, IpcError> {
    let slot = state
        .scan_cancel
        .lock()
        .map_err(|_| internal("扫描状态锁失效"))?;
    match slot.as_ref() {
        Some(flag) => {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(true)
        }
        None => Ok(false),
    }
}

/// 扫描当前库（同步执行；封面在首次扫描时生成）。
#[tauri::command]
fn library_scan(
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
) -> Result<ScanSummaryDto, IpcError> {
    if state.scan_paused.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(invalid("自动更新已暂停（可在托盘菜单或信息面板恢复）"));
    }
    let store = state.store()?;
    let summary: ScanSummary = scan_library(&store, ScanOptions::default()).map_err(to_ipc)?;
    tray::refresh(&app, &state);
    tracing::info!(
        added = summary.added,
        updated = summary.updated,
        skipped = summary.skipped,
        failed = summary.failed,
        missing = summary.missing,
        "库扫描完成"
    );
    Ok(ScanSummaryDto {
        added: summary.added,
        updated: summary.updated,
        skipped: summary.skipped,
        failed: summary.failed,
        missing: summary.missing,
        cancelled: summary.cancelled,
    })
}

/// 列出当前库的漫画（`limit = 0` 表示全部）。
#[tauri::command]
fn library_comics(
    state: tauri::State<'_, LibraryState>,
    limit: u32,
) -> Result<Vec<ComicRowDto>, IpcError> {
    let store = state.store()?;
    Ok(rows_dto(store.list_comics(limit).map_err(to_ipc)?))
}

fn label_dto(label: Label) -> LabelDto {
    LabelDto {
        id: label.id,
        name: label.name,
        color: label.color,
        comic_count: label.comic_count,
    }
}

fn list_dto(list: ReadingList) -> ReadingListDto {
    ReadingListDto {
        id: list.id,
        name: list.name,
        comic_count: list.comic_count,
    }
}

/// 全部标签（含计数）。
#[tauri::command]
fn library_labels(state: tauri::State<'_, LibraryState>) -> Result<Vec<LabelDto>, IpcError> {
    let labels = state.store()?.list_labels().map_err(to_ipc)?;
    Ok(labels.into_iter().map(label_dto).collect())
}

#[tauri::command]
fn library_create_label(
    state: tauri::State<'_, LibraryState>,
    request: NameCreateRequest,
) -> Result<LabelDto, IpcError> {
    state
        .store()?
        .create_label(&request.name, None)
        .map(label_dto)
        .map_err(to_ipc)
}

#[tauri::command]
fn library_delete_label(
    state: tauri::State<'_, LibraryState>,
    label_id: i64,
) -> Result<(), IpcError> {
    state.store()?.delete_label(label_id).map_err(to_ipc)
}

#[tauri::command]
fn library_set_label(
    state: tauri::State<'_, LibraryState>,
    request: TaxonomyAssignRequest,
) -> Result<(), IpcError> {
    state
        .store()?
        .set_comic_label(request.comic_id, request.target_id, request.assigned)
        .map_err(to_ipc)
}

/// 全部阅读列表（含计数）。
#[tauri::command]
fn library_reading_lists(
    state: tauri::State<'_, LibraryState>,
) -> Result<Vec<ReadingListDto>, IpcError> {
    let lists = state.store()?.list_reading_lists().map_err(to_ipc)?;
    Ok(lists.into_iter().map(list_dto).collect())
}

#[tauri::command]
fn library_create_list(
    state: tauri::State<'_, LibraryState>,
    request: NameCreateRequest,
) -> Result<ReadingListDto, IpcError> {
    state
        .store()?
        .create_reading_list(&request.name)
        .map(list_dto)
        .map_err(to_ipc)
}

#[tauri::command]
fn library_delete_list(
    state: tauri::State<'_, LibraryState>,
    list_id: i64,
) -> Result<(), IpcError> {
    state.store()?.delete_reading_list(list_id).map_err(to_ipc)
}

#[tauri::command]
fn library_set_list(
    state: tauri::State<'_, LibraryState>,
    request: TaxonomyAssignRequest,
) -> Result<(), IpcError> {
    state
        .store()?
        .set_comic_in_list(request.comic_id, request.target_id, request.assigned)
        .map_err(to_ipc)
}

fn sort_key_from_dto(key: LibrarySortKey) -> SortKey {
    match key {
        LibrarySortKey::FileName => SortKey::FileName,
        LibrarySortKey::Title => SortKey::Title,
        LibrarySortKey::Series => SortKey::Series,
        LibrarySortKey::Number => SortKey::Number,
        LibrarySortKey::Volume => SortKey::Volume,
        LibrarySortKey::Publisher => SortKey::Publisher,
        LibrarySortKey::Year => SortKey::Year,
        LibrarySortKey::Rating => SortKey::Rating,
        LibrarySortKey::PageCount => SortKey::PageCount,
        LibrarySortKey::Size => SortKey::Size,
        LibrarySortKey::Added => SortKey::Added,
        LibrarySortKey::LastOpened => SortKey::LastOpened,
    }
}

fn direction_from_dto(direction: Option<LibrarySortDirection>) -> CoreSortDirection {
    match direction {
        Some(LibrarySortDirection::Desc) => CoreSortDirection::Desc,
        _ => CoreSortDirection::Asc,
    }
}

fn filter_from_dto(filter: LibraryFilter) -> CoreFilter {
    match filter {
        LibraryFilter::All => CoreFilter::All,
        LibraryFilter::Unread => CoreFilter::Unread,
        LibraryFilter::InProgress => CoreFilter::InProgress,
        LibraryFilter::HighlyRated => CoreFilter::HighlyRated,
        LibraryFilter::Recent => CoreFilter::Recent,
    }
}

/// 记录阅读进度（阅读器侧或手动标记）。
#[tauri::command]
fn library_set_progress(
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
    request: LibraryProgressRequest,
) -> Result<(), IpcError> {
    let store = state.store()?;
    store
        .set_progress(request.comic_id, request.page, request.read)
        .map_err(to_ipc)?;
    // 进度变化会影响托盘「继续阅读」列表
    tray::refresh(&app, &state);
    Ok(())
}

/// 标记已读 / 未读（标记未读不清空进度）。
#[tauri::command]
fn library_set_read(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
    read: bool,
) -> Result<(), IpcError> {
    state.store()?.set_read(comic_id, read).map_err(to_ipc)
}

/// 设置评分（0–5）。
#[tauri::command]
fn library_set_rating(
    state: tauri::State<'_, LibraryState>,
    request: LibraryRatingRequest,
) -> Result<(), IpcError> {
    let store = state.store()?;
    store
        .set_rating(request.comic_id, request.rating)
        .map_err(to_ipc)
}

/// 把阅读器独立状态库的进度合并进当前库（返回更新条数）。
#[tauri::command]
fn library_sync_reader_state(
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
) -> Result<u32, IpcError> {
    let store = state.store()?;
    let reader_db = comic_core::paths::default_app_data_root()
        .map(|root| comic_core::paths::reader_state_db_path(&root))
        .unwrap_or_default();
    let updated = store.sync_from_reader_state(&reader_db).map_err(to_ipc)?;
    tracing::info!(updated, path = %reader_db.display(), "已同步阅读器进度");
    if updated > 0 {
        tray::refresh(&app, &state);
    }
    Ok(updated)
}

/// 搜索 + 排序（网格与搜索框的数据来源）。
#[tauri::command]
fn library_search(
    state: tauri::State<'_, LibraryState>,
    request: LibrarySearchRequest,
) -> Result<Vec<ComicRowDto>, IpcError> {
    let store = state.store()?;
    let keyword = request.query.clone();
    let rows = store
        .search(&SearchQuery {
            keyword: request.query,
            sort: sort_key_from_dto(request.sort),
            filter: filter_from_dto(request.filter),
            label_id: request.label_id,
            list_id: request.list_id,
            folder_id: request.folder_id,
            favorites_only: request.favorites_only.unwrap_or(false),
            direction: direction_from_dto(request.direction),
            limit: request.limit,
        })
        .map_err(to_ipc)?;
    tracing::debug!(
        rows = rows.len(),
        query = %keyword.chars().take(120).collect::<String>(),
        "库搜索完成"
    );
    Ok(rows_dto(rows))
}

/// 搜索语法帮助：字段白名单（含是否已接入），供搜索框的语法帮助对话框渲染。
#[tauri::command]
fn library_search_fields() -> Vec<SearchFieldDto> {
    comic_library_core::SEARCH_FIELDS
        .iter()
        .map(|field| SearchFieldDto {
            name: field.name.to_string(),
            display: field.display.to_string(),
            kind: field.kind.as_str().to_string(),
            category: field.category.to_string(),
            supported: field.supported,
            example: field.example.to_string(),
        })
        .collect()
}

/// 库注册表（多库切换，见 LIB-36）。
#[tauri::command]
fn library_registry(
    state: tauri::State<'_, LibraryState>,
) -> Result<Vec<LibraryEntryDto>, IpcError> {
    let registry = state
        .registry
        .lock()
        .map_err(|_| internal("库注册表锁失效"))?;
    Ok(registry
        .list()
        .into_iter()
        .map(|entry| LibraryEntryDto {
            name: entry.name,
            path: entry.path,
            last_opened_at: entry.last_opened_at,
        })
        .collect())
}

/// 重命名库（只改显示名，不动磁盘目录）。
#[tauri::command]
fn library_registry_rename(
    state: tauri::State<'_, LibraryState>,
    request: LibraryRegistryRenameRequest,
) -> Result<(), IpcError> {
    state
        .registry
        .lock()
        .map_err(|_| internal("库注册表锁失效"))?
        .rename(&request.path, &request.name)
        .map_err(to_ipc)
}

/// 从注册表移除（不删除磁盘文件）。
#[tauri::command]
fn library_registry_remove(
    state: tauri::State<'_, LibraryState>,
    path: String,
) -> Result<(), IpcError> {
    state
        .registry
        .lock()
        .map_err(|_| internal("库注册表锁失效"))?
        .remove(&path)
        .map_err(to_ipc)
}

/// 重新定位库目录（用户在访达里移动过）。
#[tauri::command]
fn library_registry_relocate(
    state: tauri::State<'_, LibraryState>,
    request: LibraryRelocateRequest,
) -> Result<(), IpcError> {
    state
        .registry
        .lock()
        .map_err(|_| internal("库注册表锁失效"))?
        .relocate(&request.old_path, &request.new_path)
        .map_err(to_ipc)
}

/// 搜索结果总数（LIB-10：`COUNT(*)` 单独查询并缓存 5 秒）。
#[tauri::command]
fn library_search_count(
    state: tauri::State<'_, LibraryState>,
    request: LibrarySearchRequest,
) -> Result<u32, IpcError> {
    let key = format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        request.query,
        request.filter,
        request.label_id,
        request.list_id,
        request.folder_id,
        request.favorites_only
    );
    {
        let cache = state
            .search_count
            .entry
            .lock()
            .map_err(|_| internal("搜索计数缓存锁失效"))?;
        if let Some((cached_key, at, count)) = cache.as_ref() {
            if cached_key == &key && at.elapsed() < std::time::Duration::from_secs(5) {
                return Ok(*count);
            }
        }
    }
    let store = state.store()?;
    let query = SearchQuery {
        keyword: request.query,
        sort: sort_key_from_dto(request.sort),
        filter: filter_from_dto(request.filter),
        label_id: request.label_id,
        list_id: request.list_id,
        folder_id: request.folder_id,
        favorites_only: request.favorites_only.unwrap_or(false),
        direction: direction_from_dto(request.direction),
        limit: 0,
    };
    let count = store.search_count(&query).map_err(to_ipc)?;
    let mut cache = state
        .search_count
        .entry
        .lock()
        .map_err(|_| internal("搜索计数缓存锁失效"))?;
    *cache = Some((key, std::time::Instant::now(), count));
    Ok(count)
}

/// 继续阅读（LIB-17：在读且按最近打开倒序，最多 `limit` 部）。
#[tauri::command]
fn library_continue_reading(
    state: tauri::State<'_, LibraryState>,
    limit: u32,
) -> Result<Vec<ComicRowDto>, IpcError> {
    let store = state.store()?;
    let rows = store
        .search(&SearchQuery {
            filter: CoreFilter::InProgress,
            sort: SortKey::LastOpened,
            direction: CoreSortDirection::Desc,
            limit,
            ..Default::default()
        })
        .map_err(to_ipc)?;
    Ok(rows_dto(rows))
}

/// 在访达中显示某个库内目录（LIB-09 的「在访达中显示」）。
#[tauri::command]
fn library_reveal_folder(
    state: tauri::State<'_, LibraryState>,
    folder_id: i64,
) -> Result<(), IpcError> {
    let store = state.store()?;
    let (path,): (String,) = {
        let connection = store.connection().map_err(|_| internal("库锁失效"))?;
        connection
            .query_row(
                "SELECT path FROM folder WHERE id = ?1",
                [folder_id],
                |row| Ok((row.get(0)?,)),
            )
            .map_err(|_| not_found(&format!("目录 {folder_id}")))?
    };
    let absolute = store.root().join(path);
    if !absolute.is_dir() {
        return Err(not_found(&format!("目录不存在: {}", absolute.display())));
    }
    std::process::Command::new("open")
        .arg(&absolute)
        .spawn()
        .map_err(|err| internal(&format!("打开目录失败: {err}")))?;
    Ok(())
}

/// 第三方阅读器模板状态（LIB-34）：界面据此决定右键菜单是否出现。
#[tauri::command]
fn library_check_third_party(
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
    template: Option<String>,
) -> Result<ThirdPartyStatusDto, IpcError> {
    let _ = app;
    // 传了模板就按它校验（保存前预览），否则读已保存的设置
    let command = match template {
        Some(template) => template,
        None => {
            state
                .app
                .load_settings()
                .map_err(IpcError::from)?
                .third_party_reader_command
        }
    };
    if command.trim().is_empty() {
        return Ok(ThirdPartyStatusDto {
            configured: false,
            program: None,
            exists: false,
            error: None,
        });
    }
    let values = comic_library_core::ThirdPartyValues {
        comic_file_path: "/dev/null".to_string(),
        page: Some(1),
        library_root: "/".to_string(),
    };
    match comic_library_core::build_third_party_command(&command, &values) {
        Ok(built) => Ok(ThirdPartyStatusDto {
            configured: true,
            exists: std::path::Path::new(&built.program).exists(),
            program: Some(built.program),
            error: None,
        }),
        Err(error) => Ok(ThirdPartyStatusDto {
            configured: true,
            program: None,
            exists: false,
            error: Some(error.to_string()),
        }),
    }
}

/// 用第三方阅读器打开（LIB-34）：模板 → 参数数组 spawn，不经 shell。
#[tauri::command]
fn library_open_third_party(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
) -> Result<(), IpcError> {
    let template = state
        .app
        .load_settings()
        .map_err(IpcError::from)?
        .third_party_reader_command;
    let store = state.store()?;
    let path = store.comic_absolute_path(comic_id).map_err(to_ipc)?;
    let page = {
        let connection = store.connection().map_err(to_ipc)?;
        connection
            .query_row(
                "SELECT info.current_page FROM comic c JOIN comic_info info ON info.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| row.get::<_, i64>(0),
            )
            .ok()
            .map(|page| page.max(1) as u32)
    };
    let values = comic_library_core::ThirdPartyValues {
        comic_file_path: path.display().to_string(),
        page,
        library_root: store.root().display().to_string(),
    };
    comic_library_core::spawn_third_party(&template, &values).map_err(to_ipc)
}

/// 读取导航栈（LIB-38；前端定义 JSON 结构，这里只按键存取）。
#[tauri::command]
fn library_navigation_state(
    state: tauri::State<'_, LibraryState>,
) -> Result<Option<String>, IpcError> {
    state
        .store()?
        .setting("lastNavigationState")
        .map_err(to_ipc)
}

/// 保存导航栈（上限 64 KB，防止异常前端把设置文件撑坏）。
#[tauri::command]
fn library_set_navigation_state(
    state: tauri::State<'_, LibraryState>,
    request: LibraryNavigationStateDto,
) -> Result<(), IpcError> {
    if request.state.len() > 64 * 1024 {
        return Err(invalid("导航状态过大（> 64 KB）"));
    }
    state
        .store()?
        .set_setting("lastNavigationState", &request.state)
        .map_err(to_ipc)
}

/// 读取库级排序偏好（LIB-11；没有记录时返回默认「文件名升序」）。
#[tauri::command]
fn library_sort_preference(
    state: tauri::State<'_, LibraryState>,
) -> Result<LibraryPreferenceDto, IpcError> {
    let store = state.store()?;
    let sort = match store.setting("sortKey").map_err(to_ipc)?.as_deref() {
        Some("title") => LibrarySortKey::Title,
        Some("series") => LibrarySortKey::Series,
        Some("number") => LibrarySortKey::Number,
        Some("volume") => LibrarySortKey::Volume,
        Some("publisher") => LibrarySortKey::Publisher,
        Some("year") => LibrarySortKey::Year,
        Some("rating") => LibrarySortKey::Rating,
        Some("pageCount") => LibrarySortKey::PageCount,
        Some("size") => LibrarySortKey::Size,
        Some("added") => LibrarySortKey::Added,
        Some("lastOpened") => LibrarySortKey::LastOpened,
        _ => LibrarySortKey::FileName,
    };
    let direction = match store.setting("sortDirection").map_err(to_ipc)?.as_deref() {
        Some("desc") => LibrarySortDirection::Desc,
        _ => LibrarySortDirection::Asc,
    };
    Ok(LibraryPreferenceDto { sort, direction })
}

/// 保存排序偏好（LIB-11：按库记忆）。
#[tauri::command]
fn library_set_sort_preference(
    state: tauri::State<'_, LibraryState>,
    request: LibraryPreferenceDto,
) -> Result<(), IpcError> {
    let store = state.store()?;
    let sort = match request.sort {
        LibrarySortKey::Title => "title",
        LibrarySortKey::Series => "series",
        LibrarySortKey::Number => "number",
        LibrarySortKey::Volume => "volume",
        LibrarySortKey::Publisher => "publisher",
        LibrarySortKey::Year => "year",
        LibrarySortKey::Rating => "rating",
        LibrarySortKey::PageCount => "pageCount",
        LibrarySortKey::Size => "size",
        LibrarySortKey::Added => "added",
        LibrarySortKey::LastOpened => "lastOpened",
        LibrarySortKey::FileName => "fileName",
    };
    let direction = match request.direction {
        LibrarySortDirection::Desc => "desc",
        LibrarySortDirection::Asc => "asc",
    };
    store.set_setting("sortKey", sort).map_err(to_ipc)?;
    store
        .set_setting("sortDirection", direction)
        .map_err(to_ipc)?;
    Ok(())
}

/// 目录树（扁平列表 + 每级计数；见 LIB-09）。
#[tauri::command]
fn library_folders(state: tauri::State<'_, LibraryState>) -> Result<Vec<FolderNodeDto>, IpcError> {
    let folders = state.store()?.list_folders().map_err(to_ipc)?;
    tracing::debug!(folders = folders.len(), "返回目录树");
    Ok(folders.into_iter().map(folder_dto).collect())
}

/// 侧栏默认列表的计数。
#[tauri::command]
fn library_view_counts(state: tauri::State<'_, LibraryState>) -> Result<ViewCountsDto, IpcError> {
    state
        .store()?
        .view_counts()
        .map(view_counts_dto)
        .map_err(to_ipc)
}

/// 某漫画的标签与阅读列表归属（右键菜单勾选态）。
#[tauri::command]
fn library_comic_taxonomy(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
) -> Result<ComicTaxonomyDto, IpcError> {
    let taxonomy = state.store()?.taxonomy_of_comic(comic_id).map_err(to_ipc)?;
    Ok(ComicTaxonomyDto {
        label_ids: taxonomy.label_ids,
        list_ids: taxonomy.list_ids,
        favorite: taxonomy.favorite,
    })
}

/// 重命名标签。
#[tauri::command]
fn library_rename_label(
    state: tauri::State<'_, LibraryState>,
    request: RenameRequest,
) -> Result<LabelDto, IpcError> {
    state
        .store()?
        .rename_label(request.id, &request.name)
        .map(label_dto)
        .map_err(to_ipc)
}

/// 设置标签颜色（LIB-15）。
#[tauri::command]
fn library_set_label_color(
    state: tauri::State<'_, LibraryState>,
    label_id: i64,
    color: String,
) -> Result<(), IpcError> {
    state
        .store()?
        .set_label_color(label_id, &color)
        .map_err(to_ipc)
}

/// 重命名阅读列表。
#[tauri::command]
fn library_rename_list(
    state: tauri::State<'_, LibraryState>,
    request: RenameRequest,
) -> Result<ReadingListDto, IpcError> {
    state
        .store()?
        .rename_reading_list(request.id, &request.name)
        .map(list_dto)
        .map_err(to_ipc)
}

/// 阅读列表拖拽排序（写 `comic_reading_list.ordering`）。
#[tauri::command]
fn library_reorder_list(
    state: tauri::State<'_, LibraryState>,
    request: ReadingListReorderRequest,
) -> Result<(), IpcError> {
    state
        .store()?
        .reorder_reading_list(request.list_id, &request.comic_ids)
        .map_err(to_ipc)
}

/// 收藏 / 取消收藏（系统默认列表，见 LIB-17）。
#[tauri::command]
fn library_set_favorite(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
    favorite: bool,
) -> Result<(), IpcError> {
    state
        .store()?
        .set_comic_favorite(comic_id, favorite)
        .map_err(to_ipc)
}

/// 设置漫画类型（LIB-12）。
#[tauri::command]
fn library_set_type(
    state: tauri::State<'_, LibraryState>,
    request: LibrarySetTypeRequest,
) -> Result<(), IpcError> {
    state
        .store()?
        .set_metadata_type(request.comic_id, request.type_id)
        .map_err(to_ipc)
}

/// 删除漫画元数据（清空标题/系列/作者等，保留进度、评分、标签与封面）。
#[tauri::command]
fn library_delete_metadata(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
) -> Result<(), IpcError> {
    state.store()?.delete_metadata(comic_id).map_err(to_ipc)
}

/// 读取编辑所需的全部元数据字段（LIB-20 / M5-1）。
#[tauri::command]
fn library_comic_metadata(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
) -> Result<ComicMetadataDto, IpcError> {
    let detail = state.store()?.metadata_detail(comic_id).map_err(to_ipc)?;
    Ok(metadata_to_dto(detail))
}

/// 单条元数据编辑（LIB-20）：`patch` 里缺省的字段保持原值，带乐观锁时间戳。
#[tauri::command]
fn library_comic_update_metadata(
    state: tauri::State<'_, LibraryState>,
    request: ComicUpdateMetadataRequest,
) -> Result<(), IpcError> {
    let patch = patch_from_dto(request.patch);
    state
        .store()?
        .update_metadata(
            request.comic_id,
            &patch,
            request.expected_edited_at,
            SystemClock.now_unix(),
        )
        .map_err(to_ipc)
}

/// 批量元数据编辑（LIB-20）：同一份 patch 应用到多部漫画，只写触碰过的字段。
#[tauri::command]
fn library_comic_update_metadata_batch(
    state: tauri::State<'_, LibraryState>,
    request: ComicUpdateMetadataBatchRequest,
) -> Result<u32, IpcError> {
    let patch = patch_from_dto(request.patch);
    state
        .store()?
        .update_metadata_batch(&request.comic_ids, &patch, SystemClock.now_unix())
        .map_err(to_ipc)
}

/// 把库内元数据写回文件（LIB-21）：ZIP 原地、其它格式按设置走侧车。
#[tauri::command]
fn library_writeback_metadata(
    state: tauri::State<'_, LibraryState>,
    app: tauri::State<'_, AppState>,
    comic_id: i64,
) -> Result<MetadataWritebackResultDto, IpcError> {
    let mode = app
        .load_settings()
        .map(|settings| settings.metadata_writeback_mode)
        .unwrap_or_else(|_| "sidecar".to_string());
    let mode = WritebackMode::from_key(&mode).map_err(to_ipc)?;
    let outcome = state
        .store()?
        .writeback_metadata(comic_id, mode, SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(MetadataWritebackResultDto {
        target: outcome.target.map(|path| path.display().to_string()),
        hash_changed: outcome.hash_changed,
        merged_into: outcome.merged_into,
    })
}

/// 导出元数据到目录（LIB-21 的手动入口，不修改原文件）。
#[tauri::command]
fn library_export_metadata(
    state: tauri::State<'_, LibraryState>,
    request: MetadataExportRequest,
) -> Result<u32, IpcError> {
    let store = state.store()?;
    store
        .export_metadata_dir(&request.comic_ids, std::path::Path::new(&request.dir))
        .map_err(to_ipc)
}

/// 批量导出封面（LIB-23）：按「系列 期号.ext」命名，重名追加序号。
#[tauri::command]
fn library_export_covers(
    state: tauri::State<'_, LibraryState>,
    request: CoverExportRequest,
) -> Result<CoverExportSummaryDto, IpcError> {
    let format = CoverExportFormat::from_key(&request.format).map_err(to_ipc)?;
    let summary = state
        .store()?
        .export_covers(
            &request.comic_ids,
            std::path::Path::new(&request.dir),
            format,
            Some(request.max_size),
        )
        .map_err(to_ipc)?;
    Ok(CoverExportSummaryDto {
        written: summary.written,
        skipped: summary.skipped,
        dir: summary.dir.display().to_string(),
    })
}

/// 重命名预览（LIB-26：只读计算每行的新名与状态，六类之一）。
#[tauri::command]
fn library_organize_preview(
    state: tauri::State<'_, LibraryState>,
    request: OrganizePreviewRequest,
) -> Result<Vec<OrganizeRenameRowDto>, IpcError> {
    let rows = state
        .store()?
        .organize_preview(&request.comic_ids, &request.template)
        .map_err(to_ipc)?;
    Ok(rows.into_iter().map(rename_row_to_dto).collect())
}

/// 整理到文件夹预览（LIB-27）：路径模板用 `/` 分层，最后一段可省略（以 `/` 结尾沿用原名）。
#[tauri::command]
fn library_organize_folder_preview(
    state: tauri::State<'_, LibraryState>,
    request: OrganizePreviewRequest,
) -> Result<Vec<OrganizeRenameRowDto>, IpcError> {
    let rows = state
        .store()?
        .organize_folder_preview(&request.comic_ids, &request.template)
        .map_err(to_ipc)?;
    Ok(rows.into_iter().map(rename_row_to_dto).collect())
}

/// 应用整理（LIB-27）：建目录 + 移动文件 + 同步 path/parent_id/folder 表，可整批撤销。
#[tauri::command]
fn library_organize_folder_apply(
    state: tauri::State<'_, LibraryState>,
    request: OrganizeApplyRequest,
) -> Result<OrganizeApplyResultDto, IpcError> {
    let rows = request
        .rows
        .into_iter()
        .map(rename_row_from_dto)
        .collect::<Result<Vec<_>, _>>()
        .map_err(to_ipc)?;
    let summary = state
        .store()?
        .organize_folder_apply(&rows, &request.template, SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(OrganizeApplyResultDto {
        run_id: summary.run_id,
        renamed: summary.renamed,
        skipped: summary.skipped,
        failed: summary.failed,
        failures: summary.failures,
    })
}

/// 未完成的整理批次（崩溃后提示「上次整理未完成」）。
#[tauri::command]
fn library_organize_unfinished(
    state: tauri::State<'_, LibraryState>,
) -> Result<Vec<UnfinishedOrganizeDto>, IpcError> {
    let runs = state.store()?.unfinished_organize_runs().map_err(to_ipc)?;
    Ok(runs
        .into_iter()
        .map(|(id, kind, started_at)| UnfinishedOrganizeDto {
            run_id: id,
            kind,
            started_at,
        })
        .collect())
}

/// 应用重命名（LIB-26）：回传（可含手工改名的）预览行，返回汇总与批次 id。
#[tauri::command]
fn library_organize_apply(
    state: tauri::State<'_, LibraryState>,
    request: OrganizeApplyRequest,
) -> Result<OrganizeApplyResultDto, IpcError> {
    let rows = request
        .rows
        .into_iter()
        .map(rename_row_from_dto)
        .collect::<Result<Vec<_>, _>>()
        .map_err(to_ipc)?;
    let summary = state
        .store()?
        .organize_apply(&rows, &request.template, SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(OrganizeApplyResultDto {
        run_id: summary.run_id,
        renamed: summary.renamed,
        skipped: summary.skipped,
        failed: summary.failed,
        failures: summary.failures,
    })
}

/// 撤销一次重命名（LIB-26：整批撤销，单行失败不影响其它行）。
#[tauri::command]
fn library_organize_undo(
    state: tauri::State<'_, LibraryState>,
    request: OrganizeUndoRequest,
) -> Result<OrganizeUndoResultDto, IpcError> {
    let summary = state
        .store()?
        .organize_undo(request.run_id, SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(OrganizeUndoResultDto {
        restored: summary.restored,
        failed: summary.failed,
        failures: summary.failures,
    })
}

/// 按当前顺序分配期号预览（LIB-28）：只读计算新期号与同系列冲突项。
#[tauri::command]
fn library_assign_numbers_preview(
    state: tauri::State<'_, LibraryState>,
    request: AssignNumbersPreviewRequest,
) -> Result<AssignNumbersPreviewDto, IpcError> {
    let preview = state
        .store()?
        .assign_numbers_preview(&request.comic_ids, options_from_dto(request.options))
        .map_err(to_ipc)?;
    Ok(AssignNumbersPreviewDto {
        rows: preview.rows.into_iter().map(assign_row_to_dto).collect(),
        conflicts: preview
            .conflicts
            .into_iter()
            .map(|conflict| AssignNumbersConflictDto {
                comic_id: conflict.comic_id,
                series: conflict.series,
                number: conflict.number,
                occupied_by: conflict.occupied_by,
            })
            .collect(),
    })
}

/// 应用分配期号（LIB-28）：整批一个事务，写 `organize_journal` 旧值快照供撤销。
#[tauri::command]
fn library_assign_numbers_apply(
    state: tauri::State<'_, LibraryState>,
    request: AssignNumbersApplyRequest,
) -> Result<AssignNumbersApplyResultDto, IpcError> {
    let rows = request
        .rows
        .into_iter()
        .map(assign_row_from_dto)
        .collect::<Result<Vec<_>, _>>()
        .map_err(to_ipc)?;
    let summary = state
        .store()?
        .assign_numbers_apply(
            &rows,
            options_from_dto(request.options),
            SystemClock.now_unix(),
        )
        .map_err(to_ipc)?;
    Ok(AssignNumbersApplyResultDto {
        run_id: summary.run_id,
        assigned: summary.assigned,
        skipped: summary.skipped,
        failed: summary.failed,
        failures: summary.failures,
    })
}

/// 撤销一次分配期号（LIB-28：按批次快照恢复原值）。
#[tauri::command]
fn library_assign_numbers_undo(
    state: tauri::State<'_, LibraryState>,
    request: AssignNumbersUndoRequest,
) -> Result<AssignNumbersUndoResultDto, IpcError> {
    let summary = state
        .store()?
        .assign_numbers_undo(request.run_id, SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(AssignNumbersUndoResultDto {
        restored: summary.restored,
        failed: summary.failed,
        failures: summary.failures,
    })
}

/// 最近一次可撤销的编号批次（「撤销上一次批量编号」）。
#[tauri::command]
fn library_assign_numbers_last(
    state: tauri::State<'_, LibraryState>,
) -> Result<Option<AssignNumbersLastRunDto>, IpcError> {
    let run = state.store()?.last_assign_numbers_run().map_err(to_ipc)?;
    Ok(run.map(|run| AssignNumbersLastRunDto {
        run_id: run.run_id,
        assigned: run.assigned,
        started_at: run.started_at,
    }))
}

fn options_from_dto(dto: AssignNumbersOptionsDto) -> AssignNumbersOptions {
    AssignNumbersOptions {
        start: dto.start,
        step: dto.step,
        only_empty: dto.only_empty,
    }
}

fn assign_row_to_dto(row: AssignNumberRow) -> AssignNumberRowDto {
    AssignNumberRowDto {
        comic_id: row.comic_id,
        comic_info_id: row.comic_info_id,
        file_name: row.file_name,
        series: row.series,
        old_number: row.old_number,
        new_number: row.new_number,
        status: row.status.key().to_string(),
        detail: row.detail,
    }
}

fn assign_row_from_dto(dto: AssignNumberRowDto) -> Result<AssignNumberRow, LibraryError> {
    let status = AssignNumberStatus::from_key(&dto.status)
        .ok_or_else(|| LibraryError::Invalid(format!("未知的编号状态: {}", dto.status)))?;
    Ok(AssignNumberRow {
        comic_id: dto.comic_id,
        comic_info_id: dto.comic_info_id,
        file_name: dto.file_name,
        series: dto.series,
        old_number: dto.old_number,
        new_number: dto.new_number,
        status,
        detail: dto.detail,
    })
}

/// 查找重复项（LIB-29）：按内容哈希分组，默认略过已忽略的组。
#[tauri::command]
fn library_duplicates(
    state: tauri::State<'_, LibraryState>,
    request: DuplicatesRequest,
) -> Result<DuplicatesReportDto, IpcError> {
    let report = state
        .store()?
        .duplicate_groups(request.min_copies, request.include_ignored)
        .map_err(to_ipc)?;
    Ok(DuplicatesReportDto {
        groups: report
            .groups
            .into_iter()
            .map(|group| DuplicateGroupDto {
                hash: group.hash,
                comic_info_id: group.comic_info_id,
                title: group.title,
                series: group.series,
                number: group.number,
                copies: group
                    .copies
                    .into_iter()
                    .map(|copy| DuplicateCopyDto {
                        comic_id: copy.comic_id,
                        file_name: copy.file_name,
                        path: copy.path,
                        size_bytes: copy.size_bytes,
                        num_pages: copy.num_pages,
                        mtime: copy.mtime,
                        read: copy.read,
                        current_page: copy.current_page,
                        last_time_opened: copy.last_time_opened,
                        missing: copy.missing,
                        suggested_keeper: copy.suggested_keeper,
                    })
                    .collect(),
                wasted_bytes: group.wasted_bytes,
                differences: group.differences,
                ignored: group.ignored,
            })
            .collect(),
        total_wasted_bytes: report.total_wasted_bytes,
        ignored_group_count: report.ignored_group_count,
    })
}

/// 忽略 / 取消忽略一组（写入 `library_settings.duplicateIgnores`）。
#[tauri::command]
fn library_duplicates_ignore(
    state: tauri::State<'_, LibraryState>,
    request: DuplicateIgnoreRequest,
) -> Result<(), IpcError> {
    state
        .store()?
        .set_duplicate_ignored(&request.hash, request.ignored)
        .map_err(to_ipc)
}

/// 删除一组里的其它副本（保留项必须在组内；后端兜底「至少保留一份」）。
#[tauri::command]
fn library_duplicates_delete(
    state: tauri::State<'_, LibraryState>,
    request: DuplicatesDeleteRequest,
) -> Result<DuplicatesDeleteResultDto, IpcError> {
    let summary = state
        .store()?
        .delete_duplicate_copies(request.keep_comic_id, &request.delete_comic_ids)
        .map_err(to_ipc)?;
    Ok(DuplicatesDeleteResultDto {
        deleted: summary.deleted,
        failures: summary.failures,
    })
}

/// 导出重复项 CSV 报告到目录，返回写入路径。
#[tauri::command]
fn library_duplicates_export(
    state: tauri::State<'_, LibraryState>,
    request: DuplicatesExportRequest,
) -> Result<String, IpcError> {
    let path = state
        .store()?
        .export_duplicates_csv(std::path::Path::new(&request.dir), request.include_ignored)
        .map_err(to_ipc)?;
    Ok(path.display().to_string())
}

/// 立即备份（LIB-30）：kind = auto / manual / pre_migration。
#[tauri::command]
fn library_maintenance_backup(
    state: tauri::State<'_, LibraryState>,
    request: MaintenanceBackupRequest,
) -> Result<BackupEntryDto, IpcError> {
    let kind = comic_library_core::BackupKind::from_key(&request.kind).ok_or_else(|| {
        comic_core::error::AppError::InvalidInput(format!("未知备份类型: {}", request.kind))
    })?;
    let entry = state
        .store()?
        .backup_now(kind, SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(backup_entry_dto(entry))
}

/// 备份历史（含文件是否仍在磁盘）。
#[tauri::command]
fn library_maintenance_backups(
    state: tauri::State<'_, LibraryState>,
) -> Result<Vec<BackupEntryDto>, IpcError> {
    let entries = state.store()?.backups().map_err(to_ipc)?;
    Ok(entries.into_iter().map(backup_entry_dto).collect())
}

/// 删除一份备份（文件 + 历史记录）。
#[tauri::command]
fn library_maintenance_delete_backup(
    state: tauri::State<'_, LibraryState>,
    backup_id: i64,
) -> Result<(), IpcError> {
    state.store()?.delete_backup(backup_id).map_err(to_ipc)
}

/// 从备份恢复（当前库先隔离到 recovery/）。
#[tauri::command]
fn library_maintenance_restore(
    state: tauri::State<'_, LibraryState>,
    request: MaintenanceRestoreRequest,
) -> Result<RestoreOutcomeDto, IpcError> {
    let outcome = state
        .store()?
        .restore_backup(request.backup_id, SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(RestoreOutcomeDto {
        source: outcome.source,
        recovery_copy: outcome.recovery_copy,
        version_before: outcome.version_before,
        version_after: outcome.version_after,
    })
}

/// 快速/深度检查 + 轻微修复。
#[tauri::command]
fn library_maintenance_repair(
    state: tauri::State<'_, LibraryState>,
    request: MaintenanceRepairRequest,
) -> Result<RepairReportDto, IpcError> {
    let report = state
        .store()?
        .repair(request.deep, SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(repair_report_dto(report))
}

/// 重建索引（保留用户状态；重建前导出 rebuilt-state.json）。
#[tauri::command]
fn library_maintenance_rebuild(
    state: tauri::State<'_, LibraryState>,
) -> Result<RebuildReportDto, IpcError> {
    let report = state
        .store()?
        .rebuild_index(SystemClock.now_unix())
        .map_err(to_ipc)?;
    Ok(RebuildReportDto {
        exported_state: report.exported_state,
        comics: report.comics,
        labels_relinked: report.labels_relinked,
        lists_relinked: report.lists_relinked,
        favorites_relinked: report.favorites_relinked,
    })
}

/// 体检一个库目录（「库受损」向导：store 打不开时也能用）。
#[tauri::command]
fn library_maintenance_diagnose(path: String) -> Result<LibraryDiagnosisDto, IpcError> {
    let diagnosis = comic_library_core::maintenance::diagnose_library(std::path::Path::new(&path))
        .map_err(to_ipc)?;
    Ok(LibraryDiagnosisDto {
        path,
        db_exists: diagnosis.db_exists,
        ok: diagnosis.ok,
        quick_check: diagnosis.quick_check,
        problems: diagnosis.problems,
        version: diagnosis.version,
        comics: diagnosis.comics,
        backups: diagnosis
            .backups
            .into_iter()
            .map(backup_entry_dto)
            .collect(),
    })
}

/// 对指定库目录做修复（不经过 LibraryState）。
#[tauri::command]
fn library_maintenance_repair_path(
    path: String,
    request: MaintenanceRepairRequest,
) -> Result<RepairReportDto, IpcError> {
    let report = comic_library_core::maintenance::repair_library(
        std::path::Path::new(&path),
        request.deep,
        SystemClock.now_unix(),
    )
    .map_err(to_ipc)?;
    Ok(repair_report_dto(report))
}

/// 从备份恢复指定库目录（用于损坏库启动向导）。
#[tauri::command]
fn library_maintenance_restore_path(
    path: String,
    request: MaintenanceRestoreRequest,
) -> Result<RestoreOutcomeDto, IpcError> {
    let outcome = comic_library_core::maintenance::restore_library(
        std::path::Path::new(&path),
        request.backup_id,
        SystemClock.now_unix(),
    )
    .map_err(to_ipc)?;
    Ok(RestoreOutcomeDto {
        source: outcome.source,
        recovery_copy: outcome.recovery_copy,
        version_before: outcome.version_before,
        version_after: outcome.version_after,
    })
}

fn backup_entry_dto(entry: comic_library_core::BackupEntry) -> BackupEntryDto {
    BackupEntryDto {
        id: entry.id,
        file_path: entry.file_path,
        kind: entry.kind,
        size_bytes: entry.size_bytes,
        created_at: entry.created_at,
        exists: entry.exists,
    }
}

/// 导出漫画信息包（LIB-31）：目标文件已存在时拒绝，避免覆盖用户文件。
#[tauri::command]
fn library_export_ydb(
    state: tauri::State<'_, LibraryState>,
    request: YdbExportRequest,
) -> Result<YdbExportResultDto, IpcError> {
    let summary = state
        .store()?
        .export_ydb(
            &request.comic_ids,
            std::path::Path::new(&request.path),
            SystemClock.now_unix(),
        )
        .map_err(to_ipc)?;
    Ok(YdbExportResultDto {
        path: summary.path,
        exported: summary.exported,
        labels: summary.labels,
        lists: summary.lists,
    })
}

/// 导入预览：按哈希匹配库内记录（不写入任何数据）。
#[tauri::command]
fn library_ydb_preview(
    state: tauri::State<'_, LibraryState>,
    path: String,
) -> Result<YdbPreviewDto, IpcError> {
    let preview = state
        .store()?
        .ydb_preview(std::path::Path::new(&path))
        .map_err(to_ipc)?;
    Ok(YdbPreviewDto {
        total: preview.total,
        matched: preview.matched,
        unmatched: preview.unmatched,
        entries: preview
            .entries
            .into_iter()
            .map(|entry| YdbPreviewEntryDto {
                hash: entry.hash,
                title: entry.title,
                series: entry.series,
                number: entry.number,
                status: entry.status.to_string(),
            })
            .collect(),
    })
}

/// 导入漫画信息包（默认只填空白；用户状态按并集合并；失败整批回滚）。
#[tauri::command]
fn library_ydb_import(
    state: tauri::State<'_, LibraryState>,
    request: YdbImportRequest,
) -> Result<YdbImportResultDto, IpcError> {
    let summary = state
        .store()?
        .import_ydb(
            std::path::Path::new(&request.path),
            request.overwrite,
            SystemClock.now_unix(),
        )
        .map_err(to_ipc)?;
    Ok(YdbImportResultDto {
        matched: summary.matched,
        unmatched: summary.unmatched,
        labels_added: summary.labels_added,
        lists_added: summary.lists_added,
    })
}

fn repair_report_dto(report: comic_library_core::RepairReport) -> RepairReportDto {
    RepairReportDto {
        ok: report.ok,
        quick_check: report.quick_check,
        integrity_check: report.integrity_check,
        actions: report.actions,
        problems: report.problems,
    }
}

fn rename_row_to_dto(row: RenameRow) -> OrganizeRenameRowDto {
    OrganizeRenameRowDto {
        comic_id: row.comic_id,
        current_name: row.current_name,
        target_name: row.target_name,
        status: row.status.key().to_string(),
        target_path: row.target_path,
        detail: row.detail,
    }
}

fn rename_row_from_dto(dto: OrganizeRenameRowDto) -> Result<RenameRow, LibraryError> {
    let status = RenameStatus::from_key(&dto.status)
        .ok_or_else(|| LibraryError::Invalid(format!("未知重命名状态: {}", dto.status)))?;
    Ok(RenameRow {
        comic_id: dto.comic_id,
        current_name: dto.current_name,
        target_name: dto.target_name,
        status,
        target_path: dto.target_path,
        detail: dto.detail,
    })
}

/// Comic Vine：按关键词搜卷（LIB-24）。API Key 来自设置 `comicVineApiKey`。
#[tauri::command]
fn library_comicvine_search_volumes(
    app: tauri::State<'_, AppState>,
    query: String,
) -> Result<Vec<ComicVineVolumeDto>, IpcError> {
    let client = comicvine_client(&app)?;
    let volumes = client.search_volumes(&query).map_err(to_ipc)?;
    Ok(volumes.into_iter().map(volume_to_dto).collect())
}

/// Comic Vine：列出某卷的期号（LIB-24）。
#[tauri::command]
fn library_comicvine_list_issues(
    app: tauri::State<'_, AppState>,
    volume_id: i64,
) -> Result<Vec<ComicVineIssueDto>, IpcError> {
    let client = comicvine_client(&app)?;
    let issues = client.list_issues(volume_id).map_err(to_ipc)?;
    Ok(issues.into_iter().map(issue_to_dto).collect())
}

/// Comic Vine：把一期数据写入库内（默认只填空字段；可选下载封面）。
#[tauri::command]
fn library_comicvine_apply(
    state: tauri::State<'_, LibraryState>,
    app: tauri::State<'_, AppState>,
    request: ComicVineApplyRequest,
) -> Result<u32, IpcError> {
    let store = state.store()?;
    let volume = volume_from_dto(request.volume);
    let issue = issue_from_dto(request.issue);
    let written = store
        .apply_comicvine_issue(
            request.comic_id,
            &volume,
            &issue,
            request.overwrite,
            SystemClock.now_unix(),
        )
        .map_err(to_ipc)?;
    if request.download_cover && !issue.cover_url.is_empty() {
        match comicvine_client(&app)?.fetch_cover(&issue.cover_url) {
            Ok(bytes) => {
                if let Err(err) = store.set_custom_cover(request.comic_id, &bytes) {
                    tracing::warn!(error = %err, "Comic Vine 封面写入失败");
                }
            }
            Err(err) => tracing::warn!(error = %err, "Comic Vine 封面下载失败"),
        }
    }
    Ok(written)
}

/// 用设置里的 API Key 构造客户端（未配置时在调用处报「未配置」）。
fn comicvine_client(app: &AppState) -> Result<ComicVineClient, IpcError> {
    let key = app
        .load_settings()
        .map(|settings| settings.comic_vine_api_key)
        .unwrap_or_default();
    Ok(ComicVineClient::new(
        Box::new(comic_library_core::comicvine::CurlTransport),
        key,
    ))
}

fn volume_to_dto(volume: VolumeHit) -> ComicVineVolumeDto {
    ComicVineVolumeDto {
        id: volume.id,
        name: volume.name,
        start_year: volume.start_year,
        publisher: volume.publisher,
        count_of_issues: volume.count_of_issues,
        description: volume.description,
        cover_url: volume.cover_url,
    }
}

fn volume_from_dto(dto: ComicVineVolumeDto) -> VolumeHit {
    VolumeHit {
        id: dto.id,
        name: dto.name,
        start_year: dto.start_year,
        publisher: dto.publisher,
        count_of_issues: dto.count_of_issues,
        description: dto.description,
        cover_url: dto.cover_url,
    }
}

fn issue_to_dto(issue: IssueHit) -> ComicVineIssueDto {
    ComicVineIssueDto {
        id: issue.id,
        issue_number: issue.issue_number,
        title: issue.title,
        cover_date: issue.cover_date,
        store_date: issue.store_date,
        description: issue.description,
        writers: issue.writers,
        pencillers: issue.pencillers,
        characters: issue.characters,
        teams: issue.teams,
        locations: issue.locations,
        story_arcs: issue.story_arcs,
        cover_url: issue.cover_url,
    }
}

fn issue_from_dto(dto: ComicVineIssueDto) -> IssueHit {
    IssueHit {
        id: dto.id,
        issue_number: dto.issue_number,
        title: dto.title,
        cover_date: dto.cover_date,
        store_date: dto.store_date,
        description: dto.description,
        writers: dto.writers,
        pencillers: dto.pencillers,
        characters: dto.characters,
        teams: dto.teams,
        locations: dto.locations,
        story_arcs: dto.story_arcs,
        cover_url: dto.cover_url,
    }
}

/// DTO → 核心补丁（`None` 透传为「不改这一列」）。
fn patch_from_dto(dto: ComicMetadataPatchDto) -> MetadataPatch {
    MetadataPatch {
        title: dto.title,
        series: dto.series,
        number: dto.number,
        count: dto.count,
        volume: dto.volume,
        alternate_series: dto.alternate_series,
        alternate_number: dto.alternate_number,
        alternate_count: dto.alternate_count,
        writer: dto.writer,
        penciller: dto.penciller,
        inker: dto.inker,
        colorist: dto.colorist,
        letterer: dto.letterer,
        cover_artist: dto.cover_artist,
        editor: dto.editor,
        publisher: dto.publisher,
        year: dto.year,
        genre: dto.genre,
        notes: dto.notes,
        summary: dto.summary,
        type_id: dto.type_id,
    }
}

/// 核心读取结果 → DTO。
fn metadata_to_dto(detail: MetadataDetail) -> ComicMetadataDto {
    ComicMetadataDto {
        title: detail.title,
        series: detail.series,
        number: detail.number,
        count: detail.count,
        volume: detail.volume,
        alternate_series: detail.alternate_series,
        alternate_number: detail.alternate_number,
        alternate_count: detail.alternate_count,
        writer: detail.writer,
        penciller: detail.penciller,
        inker: detail.inker,
        colorist: detail.colorist,
        letterer: detail.letterer,
        cover_artist: detail.cover_artist,
        editor: detail.editor,
        publisher: detail.publisher,
        year: detail.year,
        genre: detail.genre,
        notes: detail.notes,
        summary: detail.summary,
        type_id: detail.type_id,
        edited: detail.edited,
        last_time_metadata_set: detail.last_time_metadata_set,
    }
}

/// 强制重扫单本漫画（忽略文件时间戳，适用于“内容被替换但 mtime 未变”）。
#[tauri::command]
fn library_rescan_comic(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
) -> Result<(), IpcError> {
    let store = state.store()?;
    rescan_comic(&store, comic_id).map_err(to_ipc)
}

/// 把第 `page` 页设为封面（重新生成缩略图）。
#[tauri::command]
fn library_set_cover_page(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
    page: u32,
) -> Result<(), IpcError> {
    state
        .store()?
        .set_cover_page(comic_id, page)
        .map_err(to_ipc)
}

/// 用本地图片文件作为自定义封面。
#[tauri::command]
fn library_set_custom_cover(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
    image_path: String,
) -> Result<(), IpcError> {
    let bytes =
        std::fs::read(&image_path).map_err(|err| internal(&format!("读取封面图片失败: {err}")))?;
    state
        .store()?
        .set_custom_cover(comic_id, &bytes)
        .map_err(to_ipc)
}

/// 在访达中显示该漫画（LIB-14 的“在该目录中显示”）。
#[tauri::command]
fn library_reveal_in_finder(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
) -> Result<(), IpcError> {
    let path = state
        .store()?
        .comic_absolute_path(comic_id)
        .map_err(to_ipc)?;
    if !path.exists() {
        return Err(not_found(&format!("找不到文件: {}", path.display())));
    }
    let result = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
            .arg("-R")
            .arg(&path)
            .spawn()
    } else {
        // 其它平台打开所在目录（不依赖额外插件）
        let dir = path.parent().unwrap_or(&path);
        std::process::Command::new(if cfg!(target_os = "windows") {
            "explorer"
        } else {
            "xdg-open"
        })
        .arg(dir)
        .spawn()
    };
    result.map_err(|err| internal(&format!("打开文件管理器失败: {err}")))?;
    Ok(())
}

/// 封面缓存统计（信息面板展示占用）。
#[tauri::command]
fn library_cache_stats(
    state: tauri::State<'_, LibraryState>,
) -> Result<CoverCacheStatsDto, IpcError> {
    let stats = state.store()?.cover_cache_stats().map_err(to_ipc)?;
    Ok(CoverCacheStatsDto {
        files: stats.files,
        bytes: stats.bytes,
    })
}

/// 清理封面缓存（下次扫描重建），返回删除的文件数。
#[tauri::command]
fn library_clear_cache(state: tauri::State<'_, LibraryState>) -> Result<u32, IpcError> {
    state.store()?.clear_cover_cache().map_err(to_ipc)
}

/// 重置为按 `cover_page` 生成的默认封面。
#[tauri::command]
fn library_reset_cover(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
) -> Result<(), IpcError> {
    state.store()?.reset_cover(comic_id).map_err(to_ipc)
}

/// 批量删除（`deleteFile = true` 移入废纸篓，`false` 仅移除记录）。
#[tauri::command]
fn library_delete_many(
    state: tauri::State<'_, LibraryState>,
    comic_ids: Vec<i64>,
    delete_file: bool,
) -> Result<u32, IpcError> {
    state
        .store()?
        .delete_many(&comic_ids, delete_file)
        .map_err(to_ipc)
}

/// 清理缺失记录（磁盘上已不存在的漫画记录）。
#[tauri::command]
fn library_purge_missing(state: tauri::State<'_, LibraryState>) -> Result<u32, IpcError> {
    state.store()?.purge_missing().map_err(to_ipc)
}

/// 缺失记录数量。
#[tauri::command]
fn library_missing_count(state: tauri::State<'_, LibraryState>) -> Result<u32, IpcError> {
    state.store()?.count_missing().map_err(to_ipc)
}

/// 删除漫画：`deleteFile = true` 移入废纸篓，`false` 仅从库移除。
#[tauri::command]
fn library_remove_comic(
    state: tauri::State<'_, LibraryState>,
    comic_id: i64,
    delete_file: bool,
) -> Result<(), IpcError> {
    let store = state.store()?;
    if delete_file {
        store.delete_comic(comic_id).map_err(to_ipc)
    } else {
        store.remove_comic(comic_id).map_err(to_ipc)
    }
}

/// 用阅读器打开指定漫画（同目录下的 `comic-reader`，失败时回退 `open -a`）。
#[tauri::command]
fn library_open_in_reader(
    state: tauri::State<'_, LibraryState>,
    comic_path: String,
) -> Result<(), IpcError> {
    let store = state.store()?;
    let absolute = store.root().join(&comic_path);
    if !absolute.exists() {
        return Err(not_found(&format!("找不到漫画: {}", absolute.display())));
    }
    request_reader_open(&state.app, &absolute);
    Ok(())
}

/// 请求阅读器打开一个绝对路径（socket 优先，其次同目录二进制，最后 `open -a`）。
///
/// 托盘菜单与 `library_open_in_reader` 共用；失败只记日志（调用方无法展示对话框）。
fn request_reader_open(app: &AppState, absolute: &std::path::Path) {
    // socket 优先：交给正在运行的阅读器实例（避免多开窗口，见 M3-14）
    let socket_path = comic_core::open_channel::reader_open_socket_path(&app.data_root);
    if comic_core::open_channel::send_open_request(&socket_path, absolute).is_ok() {
        tracing::info!(path = %absolute.display(), "已通过 socket 交给运行中的阅读器");
        return;
    }
    tracing::debug!(path = %socket_path.display(), "打开通道不可用，回退到参数拉起");

    let reader = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("comic-reader")))
        .filter(|path| path.exists());

    let result = match reader {
        Some(reader) => std::process::Command::new(reader).arg(absolute).spawn(),
        None => std::process::Command::new("open")
            .args(["-a", "Comic Reader"])
            .arg(absolute)
            .spawn(),
    };
    match result {
        Ok(_) => tracing::info!(path = %absolute.display(), "已请求阅读器打开"),
        Err(error) => tracing::warn!(path = %absolute.display(), %error, "启动阅读器失败"),
    }
}

/// 托盘菜单用：按**库内相对路径**打开漫画（路径不存在时只记日志）。
pub(crate) fn open_path_in_reader<R: tauri::Runtime>(app: &tauri::AppHandle<R>, comic_path: &str) {
    let state = app.state::<LibraryState>();
    let Ok(store) = state.store() else {
        return;
    };
    let absolute = store.root().join(comic_path);
    if !absolute.exists() {
        tracing::warn!(path = %absolute.display(), "托盘菜单要打开的漫画已不存在");
        return;
    }
    request_reader_open(&state.app, &absolute);
}

/// `cover://thumb/<comicId>`：返回该漫画的封面缩略图。
fn cover_response(state: &LibraryState, url: &str) -> (StatusCode, String, Vec<u8>) {
    let content_type = "text/plain; charset=utf-8".to_string();
    let comic_id: i64 = match url
        .strip_prefix("cover://thumb/")
        .and_then(|rest| rest.split(['?', '/']).next())
        .and_then(|id| id.parse().ok())
    {
        Some(id) => id,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                content_type,
                b"bad cover url".to_vec(),
            );
        }
    };

    let Ok(store) = state.store() else {
        return (StatusCode::NOT_FOUND, content_type, b"no library".to_vec());
    };
    let cover_file = {
        let Ok(connection) = store.connection() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                content_type,
                b"db lock".to_vec(),
            );
        };
        connection
            .query_row(
                "SELECT ci.cover_file FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
    };

    match cover_file {
        Some(file) => match std::fs::read(store.cover_dir().join(file)) {
            Ok(bytes) => (StatusCode::OK, "image/jpeg".to_string(), bytes),
            Err(_) => (
                StatusCode::NOT_FOUND,
                content_type,
                b"cover missing".to_vec(),
            ),
        },
        None => (StatusCode::NOT_FOUND, content_type, b"no cover".to_vec()),
    }
}

/// 前端日志（排查 WebView 侧问题；性能探针也写这里，见 docs/08 的 M3 性能门槛）。
#[tauri::command]
fn frontend_log(level: String, message: String) {
    match level.as_str() {
        "error" => tracing::error!(target: "frontend", "{message}"),
        "warn" => tracing::warn!(target: "frontend", "{message}"),
        _ => tracing::info!(target: "frontend", "{message}"),
    }
}

/// 启动“阅读器进度通知”监听：收到后 emit 给前端，由前端调用 `library_sync_reader_state`。
fn start_progress_listener(handle: tauri::AppHandle) {
    let data_root = handle.state::<LibraryState>().app.data_root.clone();
    let socket_path = comic_core::open_channel::library_progress_socket_path(&data_root);
    let listener = match comic_core::open_channel::bind_open_listener(&socket_path) {
        Ok(listener) => listener,
        Err(err) => {
            tracing::warn!(path = %socket_path.display(), error = %err, "进度通知通道未启动");
            return;
        }
    };
    tracing::info!(path = %socket_path.display(), "进度通知通道已监听");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            match comic_core::open_channel::read_progress_notice(stream) {
                Ok(hash) => {
                    tracing::debug!(hash = %hash, "收到阅读进度通知");
                    if let Err(err) = handle.emit("library-progress", hash) {
                        tracing::warn!(error = %err, "进度事件发送失败");
                    }
                }
                Err(err) => tracing::warn!(error = %err, "进度通知无效"),
            }
        }
    });
}

/// 启动参数里的目录（前端挂载后调用一次）。
#[tauri::command]
fn library_cli_path(state: tauri::State<'_, LibraryState>) -> Option<String> {
    state.cli_path.clone()
}

/// 库统计（LIB-43）：总量 + 各维度分布 + 最近 30 天 + 最大 10 部。
#[tauri::command]
fn library_stats(state: tauri::State<'_, LibraryState>) -> Result<LibraryStatsDto, IpcError> {
    let stats = state
        .store()?
        .stats(SystemClock.now_unix())
        .map_err(to_ipc)?;
    let bucket = |item: comic_library_core::StatsBucket| StatsBucketDto {
        label: item.label,
        count: item.count,
        size_bytes: item.size_bytes,
    };
    Ok(LibraryStatsDto {
        comics: stats.comics,
        folders: stats.folders,
        size_bytes: stats.size_bytes,
        pages: stats.pages,
        read: stats.read,
        unread: stats.unread,
        in_progress: stats.in_progress,
        favorite: stats.favorite,
        by_rating: stats.by_rating.into_iter().map(bucket).collect(),
        by_type: stats.by_type.into_iter().map(bucket).collect(),
        by_publisher: stats.by_publisher.into_iter().map(bucket).collect(),
        by_decade: stats.by_decade.into_iter().map(bucket).collect(),
        recent_days: stats.recent_days.into_iter().map(bucket).collect(),
        largest: stats
            .largest
            .into_iter()
            .map(|item| LargestComicDto {
                comic_id: item.comic_id,
                file_name: item.file_name,
                size_bytes: item.size_bytes,
                page_count: item.page_count,
            })
            .collect(),
        sampled: stats.sampled,
        sample_step: stats.sample_step,
    })
}

/// 自动更新是否暂停（LIB-35：托盘菜单与信息面板共用同一开关）。
#[tauri::command]
fn library_scan_paused(state: tauri::State<'_, LibraryState>) -> bool {
    state.scan_paused.load(std::sync::atomic::Ordering::SeqCst)
}

/// 切换「暂停自动更新」；变化会通过 `library-scan-paused` 事件广播（托盘与界面同步）。
#[tauri::command]
fn library_set_scan_paused(
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
    paused: bool,
) -> Result<bool, IpcError> {
    state
        .scan_paused
        .store(paused, std::sync::atomic::Ordering::SeqCst);
    let _ = app.emit("library-scan-paused", paused);
    tray::refresh(&app, &state);
    Ok(paused)
}

pub fn run() {
    let state = LibraryState::new();

    let log_level = if cfg!(debug_assertions) {
        "debug"
    } else {
        "info"
    };
    if let Ok(guard) =
        comic_core::logging::init(&paths::logs_dir(&state.app.data_root), "library", log_level)
    {
        std::mem::forget(guard);
    }
    comic_core::panic::install_panic_hook();
    tracing::info!(
        version = VERSION,
        build = option_env!("CS_BUILD_ID").unwrap_or("dev"),
        data_root = %state.app.data_root.to_string_lossy(),
        "Comic Library 启动"
    );

    let builder = tauri::Builder::default()
        .setup(|app| {
            start_progress_listener(app.handle().clone());
            // 托盘（LIB-35）：建不起来时降级为「无托盘」，关闭窗口即退出
            let state = app.state::<LibraryState>();
            let tray_ready = tray::setup(&app.handle().clone(), &state);
            let settings = state.app.load_settings().unwrap_or_default();
            if settings.start_hidden {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                    tracing::info!("按设置启动时不显示主窗口");
                }
            }
            if !tray_ready {
                tracing::warn!("托盘不可用：降级为 Dock 模式，关闭窗口将退出应用");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // 关闭窗口时最小化到托盘（LIB-35）
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let state = app.state::<LibraryState>();
                let close_to_tray = state
                    .app
                    .load_settings()
                    .map(|settings| settings.close_to_tray)
                    .unwrap_or(false);
                if close_to_tray && app.tray_by_id("library-tray").is_some() {
                    api.prevent_close();
                    let _ = window.hide();
                    tracing::info!("已最小化到托盘（关闭窗口不退出）");
                }
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            app_info,
            ping,
            settings_get,
            settings_set,
            library_create,
            library_open,
            library_info,
            library_registry,
            library_sort_preference,
            library_navigation_state,
            library_set_navigation_state,
            library_check_third_party,
            library_open_third_party,
            library_search_count,
            library_continue_reading,
            library_reveal_folder,
            library_set_sort_preference,
            library_registry_rename,
            library_registry_remove,
            library_registry_relocate,
            library_scan,
            library_scan_start,
            library_import_paths,
            library_create_folder,
            library_rename_folder,
            library_delete_folder,
            library_scan_cancel,
            library_comics,
            library_search,
            library_search_fields,
            library_folders,
            library_view_counts,
            library_comic_taxonomy,
            library_rename_label,
            library_rename_list,
            library_set_label_color,
            library_reorder_list,
            library_rescan_comic,
            library_set_favorite,
            library_delete_metadata,
            library_set_type,
            library_comic_metadata,
            library_comic_update_metadata,
            library_comic_update_metadata_batch,
            library_writeback_metadata,
            library_export_metadata,
            library_export_covers,
            library_comicvine_search_volumes,
            library_comicvine_list_issues,
            library_comicvine_apply,
            library_organize_preview,
            library_organize_apply,
            library_organize_undo,
            library_organize_folder_preview,
            library_organize_folder_apply,
            library_organize_unfinished,
            library_assign_numbers_preview,
            library_assign_numbers_apply,
            library_assign_numbers_undo,
            library_assign_numbers_last,
            library_duplicates,
            library_duplicates_ignore,
            library_duplicates_delete,
            library_duplicates_export,
            library_maintenance_backup,
            library_maintenance_backups,
            library_maintenance_delete_backup,
            library_maintenance_restore,
            library_maintenance_repair,
            library_maintenance_rebuild,
            library_maintenance_diagnose,
            library_maintenance_repair_path,
            library_maintenance_restore_path,
            library_export_ydb,
            library_ydb_preview,
            library_ydb_import,
            library_set_progress,
            library_set_read,
            library_set_rating,
            library_sync_reader_state,
            library_labels,
            library_create_label,
            library_delete_label,
            library_set_label,
            library_reading_lists,
            library_create_list,
            library_delete_list,
            library_set_list,
            library_remove_comic,
            library_delete_many,
            library_purge_missing,
            library_missing_count,
            library_set_cover_page,
            library_set_custom_cover,
            library_reset_cover,
            library_cache_stats,
            library_clear_cache,
            library_reveal_in_finder,
            library_open_in_reader,
            library_cli_path,
            library_scan_paused,
            library_set_scan_paused,
            library_stats,
            frontend_log
        ])
        .register_asynchronous_uri_scheme_protocol("cover", move |ctx, request, responder| {
            let url = request.uri().to_string();
            let state = ctx.app_handle().state::<LibraryState>();
            let (status, content_type, body) = cover_response(&state, &url);
            tracing::debug!(url = %url, status = status.as_u16(), bytes = body.len(), "cover:// 请求");
            let response = Response::builder()
                .status(status)
                .header("Content-Type", content_type)
                .header("Cache-Control", "private, max-age=31536000, immutable")
                .body(body)
                .unwrap_or_else(|_| Response::new(Vec::new()));
            responder.respond(response);
        });

    match builder.run(tauri::generate_context!()) {
        Ok(()) => {}
        Err(err) => {
            tracing::error!(error = %err, "书库应用退出：启动失败");
            std::process::exit(1);
        }
    }
}
