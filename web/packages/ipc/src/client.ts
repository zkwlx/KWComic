// 前端访问 Rust 的唯一入口（见 docs/02 第 4.2 节）。
import { invoke } from "@tauri-apps/api/core";

import type {
  AppInfo,
  AssignNumbersApplyRequest,
  AssignNumbersApplyResultDto,
  AssignNumbersLastRunDto,
  AssignNumbersPreviewDto,
  AssignNumbersPreviewRequest,
  AssignNumbersUndoResultDto,
  BackupEntryDto,
  ComicRowDto,
  ComicVineApplyRequest,
  ComicVineIssueDto,
  ComicVineVolumeDto,
  CoverExportRequest,
  CoverExportSummaryDto,
  ComicMetadataDto,
  DuplicatesDeleteRequest,
  DuplicatesDeleteResultDto,
  DuplicatesExportRequest,
  DuplicatesReportDto,
  DuplicatesRequest,
  ComicUpdateMetadataBatchRequest,
  ComicUpdateMetadataRequest,
  ComicTaxonomyDto,
  CoverCacheStatsDto,
  ErrorCode,
  FolderNodeDto,
  IpcError,
  LabelDto,
  LibraryCreateRequest,
  LibraryDiagnosisDto,
  LibraryEntryDto,
  LibraryFilter,
  LibraryImportRequest,
  LibraryImportResultDto,
  LibraryInfoDto,
  LibraryPreferenceDto,
  LibraryStatsDto,
  LibrarySearchRequest,
  MetadataExportRequest,
  OrganizeApplyRequest,
  OrganizeApplyResultDto,
  OrganizePreviewRequest,
  OrganizeRenameRowDto,
  OrganizeUndoResultDto,
  UnfinishedOrganizeDto,
  RebuildReportDto,
  RepairReportDto,
  RestoreOutcomeDto,
  MetadataWritebackResultDto,
  OpenComicRequest,
  OpenComicResult,
  PageProblemDto,
  PageInfoDto,
  PingResult,
  ReaderMemoryDto,
  ReaderPageCacheStatsDto,
  ReaderExportRequest,
  ReaderQueueDto,
  ReaderSkipProblemRequest,
  ReaderStateDto,
  ReadingListDto,
  RecentComicDto,
  ScanSummaryDto,
  SearchFieldDto,
  SetLayoutRequest,
  SettingKey,
  SettingValue,
  ThirdPartyStatusDto,
  ViewCountsDto,
  YdbExportRequest,
  YdbExportResultDto,
  YdbImportRequest,
  YdbImportResultDto,
  YdbPreviewDto,
} from "./types";

/** Tauri 的 invoke 函数签名（可注入，便于测试）。 */
export type InvokeFn = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export const tauriInvoke: InvokeFn = <T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> => invoke<T>(command, args);

/** 后端返回的结构化错误（Rust 侧 `IpcError`）。 */
export class BackendError extends Error {
  readonly code: ErrorCode;
  readonly messageKey: string;
  readonly retryable: boolean;
  readonly detail: string | null;

  constructor(payload: IpcError) {
    super(`${payload.code}: ${payload.messageKey}`);
    this.name = "BackendError";
    this.code = payload.code;
    this.messageKey = payload.messageKey;
    this.retryable = payload.retryable;
    this.detail = payload.detail ?? null;
  }

  static isIpcError(value: unknown): value is IpcError {
    if (typeof value !== "object" || value === null) return false;
    const candidate = value as Record<string, unknown>;
    return (
      typeof candidate["code"] === "string" &&
      typeof candidate["messageKey"] === "string" &&
      typeof candidate["retryable"] === "boolean"
    );
  }

  static from(value: unknown): BackendError {
    if (BackendError.isIpcError(value)) return new BackendError(value);
    return new BackendError({
      code: "internal",
      messageKey: "errors.system.internal",
      retryable: false,
      detail: typeof value === "string" ? value : null,
    });
  }
}

export interface IpcClient {
  appInfo(): Promise<AppInfo>;
  ping(): Promise<PingResult>;
  settingsGet(key: SettingKey): Promise<SettingValue>;
  settingsSet(key: SettingKey, value: SettingValue): Promise<void>;
  openComic(request: OpenComicRequest): Promise<OpenComicResult>;
  /** 读取会话状态（含屏划分）。 */
  readerState(sessionId: string): Promise<ReaderStateDto>;
  /** 写入阅读进度；返回最新状态。 */
  setProgress(sessionId: string, page: number, read: boolean): Promise<ReaderStateDto>;
  /** 设置/清除书签（page = null 表示清除）。 */
  setBookmark(sessionId: string, slot: number, page: number | null): Promise<ReaderStateDto>;
  /** 更新版式（单页/双页/连续、方向、封面单页、偏移）。 */
  setLayout(sessionId: string, layout: SetLayoutRequest): Promise<ReaderStateDto>;
  /** 最近打开列表。 */
  recent(limit: number): Promise<RecentComicDto[]>;
  /** 页尺寸清单（连续滚动占位用）。 */
  pageInfo(sessionId: string): Promise<PageInfoDto>;
  /** 启动参数里的漫画路径（双击文件 / 命令行打开；无则 null）。 */
  cliPath(): Promise<string | null>;
  /** 取走本机打开通道（socket）收到的待打开路径；无则 null。 */
  takePendingPath(): Promise<string | null>;
  /** 设置图像调整（READ-19：`b{..}c{..}g{..}`，空串重置）。 */
  setFilters(sessionId: string, filters: string): Promise<ReaderStateDto>;
  /** 设置旋转（READ-10：page=null 应用到全部页，否则只覆盖该页）。 */
  setRotation(sessionId: string, page: number | null, degrees: number): Promise<ReaderStateDto>;
  /**
   * 保存当前页 / 导出页码范围（READ-22）。
   *
   * 立即返回；进度与结果走事件：`reader-export-progress`（done/total/page）、
   * `reader-export-done`（ReaderExportSummaryDto）、`reader-export-failed`（错误文案）。
   */
  exportPages(request: ReaderExportRequest): Promise<void>;
  /** 同名文件预检（READ-22 的「覆盖 / 全部覆盖 / 跳过 / 取消」提示）。 */
  exportConflicts(request: ReaderExportRequest): Promise<string[]>;
  /** 取消正在运行的导出（已完成的部分保留）。 */
  cancelExport(): Promise<boolean>;
  /** 阅读队列状态（READ-03：上一部 / 下一部与末尾提示）。 */
  queueInfo(sessionId: string): Promise<ReaderQueueDto>;
  /** 打开队列里的上一部 / 下一部；队列两端返回 null（前端给出「已到末尾」提示）。 */
  openAdjacent(
    sessionId: string,
    direction: "previous" | "next",
  ): Promise<OpenComicResult | null>;
  /** 文件问题清单（READ-30：损坏/加密/截断的页与原因）。 */
  problems(sessionId: string): Promise<PageProblemDto[]>;
  /** 跳过损坏页，返回下一可读页（跳过后该页交付占位图）。 */
  skipProblem(request: ReaderSkipProblemRequest): Promise<number | null>;
  /** 阅读器内存快照（M2-15）。 */
  memoryInfo(): Promise<ReaderMemoryDto>;
  /** 释放交付缓存（内存压力降级），返回释放条目数。 */
  clearReaderCache(): Promise<number>;
  /** 磁盘交付缓存占用（READ-31）：设置面板显示与清空用。 */
  pageCacheStats(): Promise<ReaderPageCacheStatsDto>;
  /** 清空磁盘交付缓存，返回释放的字节数。 */
  clearPageCache(): Promise<number>;
  /** 设置磁盘交付缓存上限（MB，0 = 关闭并清空）。 */
  setPageCacheMb(mb: number): Promise<ReaderPageCacheStatsDto>;
  /** 把前端日志写进同一份日志文件（排查 WebView 侧问题用）。 */
  log(level: "info" | "warn" | "error", message: string): Promise<void>;
  /** 建库（在选定目录创建 .comiclibrarian/ 并设为当前库）。 */
  libraryCreate(request: LibraryCreateRequest): Promise<LibraryInfoDto>;
  /** 打开已有库。 */
  libraryOpen(path: string): Promise<LibraryInfoDto>;
  /** 当前库信息；未打开库时返回 null。 */
  libraryInfo(): Promise<LibraryInfoDto | null>;
  /** 库级排序偏好（LIB-11：按库记忆）。 */
  sortPreference(): Promise<LibraryPreferenceDto>;
  /** 保存库级排序偏好。 */
  setSortPreference(preference: LibraryPreferenceDto): Promise<void>;
  /** 读取导航栈（LIB-38；内容由前端定义，后端按键存库）。 */
  navigationState(): Promise<string | null>;
  /** 保存导航栈（上限 64 KB）。 */
  setNavigationState(state: string): Promise<void>;
  /** 第三方阅读器模板状态（LIB-34）：传模板则按它校验，不传则读已保存设置。 */
  checkThirdParty(template?: string): Promise<ThirdPartyStatusDto>;
  /** 用第三方阅读器打开（参数数组 spawn，不经 shell）。 */
  openThirdParty(comicId: number): Promise<void>;
  /** 自动更新是否暂停（LIB-35：托盘与界面共用）。 */
  scanPaused(): Promise<boolean>;
  /** 切换暂停状态（会广播 `library-scan-paused` 事件）。 */
  setScanPaused(paused: boolean): Promise<boolean>;
  /** 库统计（LIB-43）。 */
  stats(): Promise<LibraryStatsDto>;
  /** 多库注册表（libraries.json）。 */
  registry(): Promise<LibraryEntryDto[]>;
  /** 重命名库（只改显示名）。 */
  renameRegistryEntry(path: string, name: string): Promise<void>;
  /** 从注册表移除（不删磁盘文件）。 */
  removeRegistryEntry(path: string): Promise<void>;
  /** 重新定位库目录。 */
  relocateRegistryEntry(oldPath: string, newPath: string): Promise<void>;
  /** 扫描当前库（首次含封面生成）。 */
  libraryScan(): Promise<ScanSummaryDto>;
  /** 拖入导入：把外部文件/目录复制进库并增量扫描（LIB-08）。 */
  importPaths(request: LibraryImportRequest): Promise<LibraryImportResultDto>;
  /** 启动一次可取消的扫描（进度走 `library-scan-progress` 事件；返回 false 表示已有扫描在跑）。 */
  startScan(): Promise<boolean>;
  /** 取消正在进行的扫描（已入库部分保留，重新扫描即续做）。 */
  cancelScan(): Promise<boolean>;
  /** 列出当前库漫画（limit = 0 表示全部）。 */
  libraryComics(limit: number): Promise<ComicRowDto[]>;
  /** 搜索 + 排序（空 query 表示不过滤）。 */
  librarySearch(request: LibrarySearchRequest): Promise<ComicRowDto[]>;
  /** 搜索结果总数（服务端 5 秒缓存，LIB-10）。 */
  searchCount(request: LibrarySearchRequest): Promise<number>;
  /** 继续阅读（在读 + 最近打开倒序，LIB-17）。 */
  continueReading(limit: number): Promise<ComicRowDto[]>;
  /** 搜索语法帮助的字段白名单（含是否已接入）。 */
  searchFields(): Promise<SearchFieldDto[]>;
  /** 目录树（扁平列表 + 每级计数）。 */
  folders(): Promise<FolderNodeDto[]>;
  /** 侧栏默认列表的计数。 */
  viewCounts(): Promise<ViewCountsDto>;
  /** 某漫画的标签、阅读列表与收藏归属。 */
  comicTaxonomy(comicId: number): Promise<ComicTaxonomyDto>;
  /** 收藏 / 取消收藏（系统默认列表 favorites）。 */
  setFavorite(comicId: number, favorite: boolean): Promise<void>;
  /** 记录阅读进度（页面钳制在有效范围，读完自动标记已读）。 */
  setProgressForComic(comicId: number, page: number, read: boolean): Promise<void>;
  /** 标记已读 / 未读（标记未读不清空进度）。 */
  setRead(comicId: number, read: boolean): Promise<void>;
  /** 设置评分（0–5，允许半星）。 */
  setRating(comicId: number, rating: number): Promise<void>;
  /** 编辑用的完整元数据（LIB-20 / M5-1）。 */
  comicMetadata(comicId: number): Promise<ComicMetadataDto>;
  /** 单条元数据编辑（只提交改动过的字段；带乐观锁时间戳）。 */
  updateMetadata(request: ComicUpdateMetadataRequest): Promise<void>;
  /** 批量元数据编辑（同一份 patch 应用到多部）。 */
  updateMetadataBatch(request: ComicUpdateMetadataBatchRequest): Promise<number>;
  /** 写回 ComicInfo.xml（LIB-21：ZIP 原地、其它格式侧车；skip 模式为空操作）。 */
  writebackMetadata(comicId: number): Promise<MetadataWritebackResultDto>;
  /** 导出元数据到目录（不改原文件），返回写出的文件数。 */
  exportMetadata(request: MetadataExportRequest): Promise<number>;
  /** 批量导出封面（LIB-23：系列 期号.ext，重名追加序号）。 */
  exportCovers(request: CoverExportRequest): Promise<CoverExportSummaryDto>;
  /** 重命名预览（LIB-26）：只读计算每行新名与状态。 */
  organizePreview(request: OrganizePreviewRequest): Promise<OrganizeRenameRowDto[]>;
  /** 应用重命名（回传可手改的预览行）。 */
  organizeApply(request: OrganizeApplyRequest): Promise<OrganizeApplyResultDto>;
  /** 整批撤销一次整理运行。 */
  organizeUndo(runId: number): Promise<OrganizeUndoResultDto>;
  /** 整理到文件夹预览（LIB-27）。 */
  organizeFolderPreview(request: OrganizePreviewRequest): Promise<OrganizeRenameRowDto[]>;
  /** 应用整理到文件夹。 */
  organizeFolderApply(request: OrganizeApplyRequest): Promise<OrganizeApplyResultDto>;
  /** 未完成的整理批次（崩溃后提示继续/撤销）。 */
  organizeUnfinished(): Promise<UnfinishedOrganizeDto[]>;
  /** 按当前顺序分配期号预览（LIB-28）：只读计算新期号与同系列冲突项。 */
  assignNumbersPreview(request: AssignNumbersPreviewRequest): Promise<AssignNumbersPreviewDto>;
  /** 应用分配期号（整批一个事务，可撤销）。 */
  assignNumbersApply(request: AssignNumbersApplyRequest): Promise<AssignNumbersApplyResultDto>;
  /** 撤销一次编号批次（按旧值快照恢复）。 */
  assignNumbersUndo(runId: number): Promise<AssignNumbersUndoResultDto>;
  /** 最近一次可撤销的编号批次；没有则返回 null。 */
  assignNumbersLast(): Promise<AssignNumbersLastRunDto | null>;
  /** 查找重复项（LIB-29）：按内容哈希分组，可连同已忽略的组一起返回。 */
  duplicates(request: DuplicatesRequest): Promise<DuplicatesReportDto>;
  /** 忽略 / 取消忽略一组（按哈希）。 */
  duplicatesIgnore(hash: string, ignored: boolean): Promise<void>;
  /** 删除一组里的其它副本（保留项必须与待删项同哈希）。 */
  duplicatesDelete(request: DuplicatesDeleteRequest): Promise<DuplicatesDeleteResultDto>;
  /** 导出重复项 CSV 报告，返回写入路径。 */
  duplicatesExport(request: DuplicatesExportRequest): Promise<string>;
  /** 立即备份（LIB-30）：kind = auto / manual / pre_migration。 */
  maintenanceBackup(kind: string): Promise<BackupEntryDto>;
  /** 备份历史（含文件是否仍在磁盘）。 */
  maintenanceBackups(): Promise<BackupEntryDto[]>;
  /** 删除一份备份（文件 + 历史记录）。 */
  maintenanceDeleteBackup(backupId: number): Promise<void>;
  /** 从备份恢复（当前库先隔离到 recovery/）。 */
  maintenanceRestore(backupId: number): Promise<RestoreOutcomeDto>;
  /** 快速/深度检查 + 轻微修复。 */
  maintenanceRepair(deep: boolean): Promise<RepairReportDto>;
  /** 重建索引（保留用户状态；重建前导出 rebuilt-state.json）。 */
  maintenanceRebuild(): Promise<RebuildReportDto>;
  /** 体检一个库目录（损坏库启动向导：不依赖已打开的库）。 */
  maintenanceDiagnose(path: string): Promise<LibraryDiagnosisDto>;
  /** 对指定库目录做修复（向导用）。 */
  maintenanceRepairPath(path: string, deep: boolean): Promise<RepairReportDto>;
  /** 从备份恢复指定库目录（向导用）。 */
  maintenanceRestorePath(path: string, backupId: number): Promise<RestoreOutcomeDto>;
  /** 导出漫画信息包（LIB-31）：目标文件已存在时报错。 */
  exportYdb(request: YdbExportRequest): Promise<YdbExportResultDto>;
  /** 导入预览：按哈希匹配，返回匹配/未匹配计数与条目（不写数据）。 */
  ydbPreview(path: string): Promise<YdbPreviewDto>;
  /** 导入信息包：默认只填空白，用户状态取并集，失败整批回滚。 */
  ydbImport(request: YdbImportRequest): Promise<YdbImportResultDto>;
  /** Comic Vine 搜卷（LIB-24）。 */
  comicVineSearchVolumes(query: string): Promise<ComicVineVolumeDto[]>;
  /** Comic Vine 列出某卷期号。 */
  comicVineListIssues(volumeId: number): Promise<ComicVineIssueDto[]>;
  /** 应用一期数据（默认只填空字段），返回写入字段数。 */
  comicVineApply(request: ComicVineApplyRequest): Promise<number>;
  /** 把阅读器独立状态库的进度合并进当前库（返回更新条数）。 */
  syncReaderState(): Promise<number>;
  /** 仅按筛选列出（等价于空查询 + filter）。 */
  listByFilter(filter: LibraryFilter): Promise<ComicRowDto[]>;
  /** 全部标签（含计数）。 */
  labels(): Promise<LabelDto[]>;
  /** 新建标签。 */
  createLabel(name: string): Promise<LabelDto>;
  /** 删除标签（只删标签与关联）。 */
  deleteLabel(labelId: number): Promise<void>;
  /** 设置标签颜色（必须是调色板里的值，LIB-15）。 */
  setLabelColor(labelId: number, color: string): Promise<void>;
  /** 打标签 / 取消标签。 */
  setLabel(comicId: number, targetId: number, assigned: boolean): Promise<void>;
  /** 全部阅读列表（含计数）。 */
  readingLists(): Promise<ReadingListDto[]>;
  /** 新建阅读列表。 */
  createList(name: string): Promise<ReadingListDto>;
  /** 重命名标签。 */
  renameLabel(labelId: number, name: string): Promise<LabelDto>;
  /** 重命名阅读列表。 */
  renameList(listId: number, name: string): Promise<ReadingListDto>;
  /** 阅读列表拖拽排序（按给定顺序写 ordering）。 */
  reorderList(listId: number, comicIds: number[]): Promise<void>;
  /** 删除阅读列表。 */
  deleteList(listId: number): Promise<void>;
  /** 加入 / 移出阅读列表。 */
  setList(comicId: number, targetId: number, assigned: boolean): Promise<void>;
  /** 把第 N 页设为封面（重新生成缩略图）。 */
  setCoverPage(comicId: number, page: number): Promise<void>;
  /** 用本地图片作为自定义封面。 */
  setCustomCover(comicId: number, imagePath: string): Promise<void>;
  /** 重置为默认封面。 */
  resetCover(comicId: number): Promise<void>;
  /** 在系统文件管理器中显示该漫画（LIB-14）。 */
  revealInFinder(comicId: number): Promise<void>;
  /** 在访达中显示库内目录（LIB-09）。 */
  revealFolder(folderId: number): Promise<void>;
  /** 新建目录（LIB-33）：`parentId` 为 null 表示建在库根。 */
  createFolder(parentId: number | null, name: string): Promise<number>;
  /** 重命名目录（磁盘 + 库内路径前缀）。 */
  renameFolder(folderId: number, name: string): Promise<void>;
  /** 删除目录（移入废纸篓 + 删库记录），返回删除的漫画记录数。 */
  deleteFolder(folderId: number): Promise<number>;
  /** 封面缓存统计（文件数 / 字节数）。 */
  cacheStats(): Promise<CoverCacheStatsDto>;
  /** 清理封面缓存（返回删除的文件数）。 */
  clearCache(): Promise<number>;
  /** 批量删除（返回成功条数）。 */
  deleteMany(comicIds: number[], deleteFile: boolean): Promise<number>;
  /** 清理缺失记录（返回清理条数）。 */
  purgeMissing(): Promise<number>;
  /** 缺失记录数量。 */
  missingCount(): Promise<number>;
  /** 删除漫画：deleteFile=true 移入废纸篓，false 仅从库移除。 */
  removeComic(comicId: number, deleteFile: boolean): Promise<void>;
  /** 强制重扫单本漫画（忽略文件时间戳）。 */
  rescanComic(comicId: number): Promise<void>;
  /** 删除漫画元数据（保留进度、评分、标签与封面）。 */
  deleteMetadata(comicId: number): Promise<void>;
  /** 用阅读器打开指定漫画（相对库根的路径）。 */
  openInReader(comicPath: string): Promise<void>;
  /** 启动参数里的目录（命令行/拖放打开库）。 */
  libraryCliPath(): Promise<string | null>;
  /** 关闭会话。 */
  closeSession(sessionId: string): Promise<boolean>;
}

/**
 * 订阅后端事件（Tauri 事件总线）。
 *
 * 浏览器开发模式 / 前端单测没有 Tauri 运行时：调用会抛错，由调用方忽略即可。
 * 返回取消订阅函数。
 */
export async function subscribe<T>(
  event: string,
  handler: (payload: T) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<T>(event, (message) => handler(message.payload));
}

/**
 * 订阅窗口拖放事件（Tauri 桌面端的 `onDragDropEvent`）。
 *
 * 浏览器模式 / 单测没有该 API：调用会抛错，由调用方忽略。
 */
export async function subscribeDragDrop(
  handler: (payload: { type: string; paths: string[]; x: number; y: number }) => void,
): Promise<() => void> {
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview().onDragDropEvent((event) => {
    const payload = event.payload as {
      type: string;
      paths?: string[];
      position?: { x: number; y: number };
    };
    handler({
      type: payload.type,
      paths: payload.paths ?? [],
      x: payload.position?.x ?? 0,
      y: payload.position?.y ?? 0,
    });
  });
}

/** 用注入的 invoke 构造客户端；错误统一转成 `BackendError`。 */
export function createIpcClient(invokeFn: InvokeFn = tauriInvoke): IpcClient {
  const call = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
    try {
      return await invokeFn<T>(command, args);
    } catch (error) {
      throw BackendError.from(error);
    }
  };

  return {
    appInfo: () => call<AppInfo>("app_info"),
    ping: () => call<PingResult>("ping"),
    settingsGet: (key) => call<SettingValue>("settings_get", { key }),
    settingsSet: (key, value) =>
      call<void>("settings_set", { request: { key, value } satisfies { key: SettingKey; value: SettingValue } }),
    openComic: (request) => call<OpenComicResult>("open_comic", { request }),
    readerState: (sessionId) => call<ReaderStateDto>("reader_state", { sessionId }),
    setProgress: (sessionId, page, read) =>
      call<ReaderStateDto>("reader_set_progress", { sessionId, page, read }),
    setBookmark: (sessionId, slot, page) =>
      call<ReaderStateDto>("reader_set_bookmark", { sessionId, slot, page }),
    setLayout: (sessionId, layout) =>
      call<ReaderStateDto>("reader_set_layout", { sessionId, request: layout }),
    recent: (limit) => call<RecentComicDto[]>("reader_recent", { limit }),
    pageInfo: (sessionId) => call<PageInfoDto>("reader_page_info", { sessionId }),
    cliPath: () => call<string | null>("reader_cli_path"),
    takePendingPath: () => call<string | null>("reader_take_pending_path"),
    setFilters: (sessionId, filters) =>
      call<ReaderStateDto>("reader_set_filters", { request: { sessionId, filters } }),
    setRotation: (sessionId, page, degrees) =>
      call<ReaderStateDto>("reader_set_rotation", { request: { sessionId, page, degrees } }),
    exportPages: (request) => call<void>("reader_export_pages", { request }),
    exportConflicts: (request) => call<string[]>("reader_export_conflicts", { request }),
    cancelExport: () => call<boolean>("reader_export_cancel"),
    queueInfo: (sessionId) => call<ReaderQueueDto>("reader_queue_info", { sessionId }),
    openAdjacent: (sessionId, direction) =>
      call<OpenComicResult | null>("reader_open_adjacent", { sessionId, direction }),
    problems: (sessionId) => call<PageProblemDto[]>("reader_problems", { sessionId }),
    skipProblem: (request) => call<number | null>("reader_skip_problem", { request }),
    memoryInfo: () => call<ReaderMemoryDto>("reader_memory_info"),
    clearReaderCache: () => call<number>("reader_clear_cache"),
    pageCacheStats: () => call<ReaderPageCacheStatsDto>("reader_page_cache_stats"),
    clearPageCache: () => call<number>("reader_clear_page_cache"),
    setPageCacheMb: (mb) =>
      call<ReaderPageCacheStatsDto>("reader_set_page_cache_mb", { mb }),
    log: (level, message) => call<void>("frontend_log", { level, message }),
    libraryCreate: (request) => call<LibraryInfoDto>("library_create", { request }),
    libraryOpen: (path) => call<LibraryInfoDto>("library_open", { path }),
    libraryInfo: () => call<LibraryInfoDto | null>("library_info"),
    sortPreference: () => call<LibraryPreferenceDto>("library_sort_preference"),
    setSortPreference: (preference) =>
      call<void>("library_set_sort_preference", { request: preference }),
    navigationState: () => call<string | null>("library_navigation_state"),
    setNavigationState: (state) =>
      call<void>("library_set_navigation_state", { request: { state } }),
    checkThirdParty: (template) =>
      call<ThirdPartyStatusDto>("library_check_third_party", template === undefined ? {} : { template }),
    openThirdParty: (comicId) =>
      call<void>("library_open_third_party", { comicId }),
    scanPaused: () => call<boolean>("library_scan_paused"),
    setScanPaused: (paused) => call<boolean>("library_set_scan_paused", { paused }),
    stats: () => call<LibraryStatsDto>("library_stats"),
    registry: () => call<LibraryEntryDto[]>("library_registry"),
    renameRegistryEntry: (path, name) =>
      call<void>("library_registry_rename", { request: { path, name } }),
    removeRegistryEntry: (path) => call<void>("library_registry_remove", { path }),
    relocateRegistryEntry: (oldPath, newPath) =>
      call<void>("library_registry_relocate", { request: { oldPath, newPath } }),
    libraryScan: () => call<ScanSummaryDto>("library_scan"),
    importPaths: (request) => call<LibraryImportResultDto>("library_import_paths", { request }),
    startScan: () => call<boolean>("library_scan_start"),
    cancelScan: () => call<boolean>("library_scan_cancel"),
    libraryComics: (limit) => call<ComicRowDto[]>("library_comics", { limit }),
    librarySearch: (request) => call<ComicRowDto[]>("library_search", { request }),
    searchFields: () => call<SearchFieldDto[]>("library_search_fields"),
    searchCount: (request) => call<number>("library_search_count", { request }),
    continueReading: (limit) => call<ComicRowDto[]>("library_continue_reading", { limit }),
    folders: () => call<FolderNodeDto[]>("library_folders"),
    viewCounts: () => call<ViewCountsDto>("library_view_counts"),
    comicTaxonomy: (comicId) => call<ComicTaxonomyDto>("library_comic_taxonomy", { comicId }),
    setFavorite: (comicId, favorite) =>
      call<void>("library_set_favorite", { comicId, favorite }),
    setProgressForComic: (comicId, page, read) =>
      call<void>("library_set_progress", { request: { comicId, page, read } }),
    setRead: (comicId, read) => call<void>("library_set_read", { comicId, read }),
    setRating: (comicId, rating) =>
      call<void>("library_set_rating", { request: { comicId, rating } }),
    comicMetadata: (comicId) => call<ComicMetadataDto>("library_comic_metadata", { comicId }),
    updateMetadata: (request) => call<void>("library_comic_update_metadata", { request }),
    updateMetadataBatch: (request) =>
      call<number>("library_comic_update_metadata_batch", { request }),
    writebackMetadata: (comicId) =>
      call<MetadataWritebackResultDto>("library_writeback_metadata", { comicId }),
    exportMetadata: (request) => call<number>("library_export_metadata", { request }),
    exportCovers: (request) =>
      call<CoverExportSummaryDto>("library_export_covers", { request }),
    organizePreview: (request) =>
      call<OrganizeRenameRowDto[]>("library_organize_preview", { request }),
    organizeApply: (request) =>
      call<OrganizeApplyResultDto>("library_organize_apply", { request }),
    organizeUndo: (runId) =>
      call<OrganizeUndoResultDto>("library_organize_undo", { request: { runId } }),
    organizeFolderPreview: (request) =>
      call<OrganizeRenameRowDto[]>("library_organize_folder_preview", { request }),
    organizeFolderApply: (request) =>
      call<OrganizeApplyResultDto>("library_organize_folder_apply", { request }),
    organizeUnfinished: () =>
      call<UnfinishedOrganizeDto[]>("library_organize_unfinished"),
    assignNumbersPreview: (request) =>
      call<AssignNumbersPreviewDto>("library_assign_numbers_preview", { request }),
    assignNumbersApply: (request) =>
      call<AssignNumbersApplyResultDto>("library_assign_numbers_apply", { request }),
    assignNumbersUndo: (runId) =>
      call<AssignNumbersUndoResultDto>("library_assign_numbers_undo", {
        request: { runId },
      }),
    assignNumbersLast: () =>
      call<AssignNumbersLastRunDto | null>("library_assign_numbers_last"),
    duplicates: (request) => call<DuplicatesReportDto>("library_duplicates", { request }),
    duplicatesIgnore: (hash, ignored) =>
      call<void>("library_duplicates_ignore", { request: { hash, ignored } }),
    duplicatesDelete: (request) =>
      call<DuplicatesDeleteResultDto>("library_duplicates_delete", { request }),
    duplicatesExport: (request) =>
      call<string>("library_duplicates_export", { request }),
    maintenanceBackup: (kind) =>
      call<BackupEntryDto>("library_maintenance_backup", { request: { kind } }),
    maintenanceBackups: () => call<BackupEntryDto[]>("library_maintenance_backups"),
    maintenanceDeleteBackup: (backupId) =>
      call<void>("library_maintenance_delete_backup", { backupId }),
    maintenanceRestore: (backupId) =>
      call<RestoreOutcomeDto>("library_maintenance_restore", { request: { backupId } }),
    maintenanceRepair: (deep) =>
      call<RepairReportDto>("library_maintenance_repair", { request: { deep } }),
    maintenanceRebuild: () => call<RebuildReportDto>("library_maintenance_rebuild"),
    maintenanceDiagnose: (path) =>
      call<LibraryDiagnosisDto>("library_maintenance_diagnose", { path }),
    maintenanceRepairPath: (path, deep) =>
      call<RepairReportDto>("library_maintenance_repair_path", { path, request: { deep } }),
    maintenanceRestorePath: (path, backupId) =>
      call<RestoreOutcomeDto>("library_maintenance_restore_path", {
        path,
        request: { backupId },
      }),
    exportYdb: (request) => call<YdbExportResultDto>("library_export_ydb", { request }),
    ydbPreview: (path) => call<YdbPreviewDto>("library_ydb_preview", { path }),
    ydbImport: (request) => call<YdbImportResultDto>("library_ydb_import", { request }),
    comicVineSearchVolumes: (query) =>
      call<ComicVineVolumeDto[]>("library_comicvine_search_volumes", { query }),
    comicVineListIssues: (volumeId) =>
      call<ComicVineIssueDto[]>("library_comicvine_list_issues", { volumeId }),
    comicVineApply: (request) => call<number>("library_comicvine_apply", { request }),
    syncReaderState: () => call<number>("library_sync_reader_state"),
    labels: () => call<LabelDto[]>("library_labels"),
    createLabel: (name) => call<LabelDto>("library_create_label", { request: { name } }),
    deleteLabel: (labelId) => call<void>("library_delete_label", { labelId }),
    setLabelColor: (labelId, color) =>
      call<void>("library_set_label_color", { labelId, color }),
    setLabel: (comicId, targetId, assigned) =>
      call<void>("library_set_label", { request: { comicId, targetId, assigned } }),
    readingLists: () => call<ReadingListDto[]>("library_reading_lists"),
    createList: (name) => call<ReadingListDto>("library_create_list", { request: { name } }),
    renameLabel: (labelId, name) =>
      call<LabelDto>("library_rename_label", { request: { id: labelId, name } }),
    renameList: (listId, name) =>
      call<ReadingListDto>("library_rename_list", { request: { id: listId, name } }),
    reorderList: (listId, comicIds) =>
      call<void>("library_reorder_list", { request: { listId, comicIds } }),
    deleteList: (listId) => call<void>("library_delete_list", { listId }),
    setList: (comicId, targetId, assigned) =>
      call<void>("library_set_list", { request: { comicId, targetId, assigned } }),
    listByFilter: (filter) =>
      call<ComicRowDto[]>("library_search", {
        request: { query: "", sort: "fileName", filter, limit: 0 },
      }),
    setCoverPage: (comicId, page) => call<void>("library_set_cover_page", { comicId, page }),
    setCustomCover: (comicId, imagePath) =>
      call<void>("library_set_custom_cover", { comicId, imagePath }),
    resetCover: (comicId) => call<void>("library_reset_cover", { comicId }),
    revealInFinder: (comicId) => call<void>("library_reveal_in_finder", { comicId }),
    revealFolder: (folderId) => call<void>("library_reveal_folder", { folderId }),
    createFolder: (parentId, name) =>
      call<number>("library_create_folder", { parentId, name }),
    renameFolder: (folderId, name) => call<void>("library_rename_folder", { folderId, name }),
    deleteFolder: (folderId) => call<number>("library_delete_folder", { folderId }),
    cacheStats: () => call<CoverCacheStatsDto>("library_cache_stats"),
    clearCache: () => call<number>("library_clear_cache"),
    deleteMany: (comicIds, deleteFile) =>
      call<number>("library_delete_many", { comicIds, deleteFile }),
    purgeMissing: () => call<number>("library_purge_missing"),
    missingCount: () => call<number>("library_missing_count"),
    removeComic: (comicId, deleteFile) =>
      call<void>("library_remove_comic", { comicId, deleteFile }),
    rescanComic: (comicId) => call<void>("library_rescan_comic", { comicId }),
    deleteMetadata: (comicId) => call<void>("library_delete_metadata", { comicId }),
    openInReader: (comicPath) => call<void>("library_open_in_reader", { comicPath }),
    libraryCliPath: () => call<string | null>("library_cli_path"),
    closeSession: (sessionId) => call<boolean>("reader_close", { sessionId }),
  };
}
