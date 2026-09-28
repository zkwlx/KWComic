// 浏览器开发模式（VITE_IPC_MOCK=1）与前端单测使用的内存实现。
import type { IpcClient } from "./client";
import type {
  ComicMetadataDto,
  ComicMetadataPatchDto,
  ComicRowDto,
  FolderNodeDto,
  AppInfo,
  LibraryInfoDto,
  OpenComicResult,
  ReaderPageCacheStatsDto,
  ReaderQueueDto,
  ReaderStateDto,
  RecentComicDto,
  SettingKey,
  SettingValue,
  ViewMode,
} from "./types";

export interface MockOptions {
  appName?: string;
  version?: string;
  settings?: Partial<Record<SettingKey, SettingValue>>;
  /** 预置的页面数量（模拟打开一本 N 页的漫画）。 */
  pageCount?: number;
  /** 合成书库规模：用于浏览器里做网格/目录树性能采样（见 docs/08 的 M3 性能门槛）。 */
  libraryComicCount?: number;
  libraryFolderCount?: number;
}

const DEFAULTS: Record<SettingKey, SettingValue> = {
  language: "zh-CN",
  themeMode: "dark",
  backgroundColor: "#202020",
  prefetchPages: 2,
  memoryBudgetMb: 768,
  pageCacheMb: 1024,
  imageFiltersDefault: "",
  thumbnailFlowSoftware: false,
  thumbnailFlowPreset: "stripe",
  continuousMode: "normal",
  shortcuts: "",
  imageScaling: "lanczos3",
  imageVsync: true,
  lowPerformanceMode: false,
  metadataWritebackMode: "sidecar",
  comicVineApiKey: "",
  libraryBackgroundFromCover: false,
  libraryBackgroundOpacity: 0.35,
  libraryBackgroundBlur: 24,
  thirdPartyReaderCommand: "",
  closeToTray: false,
  startHidden: false,
  serverBind: "127.0.0.1",
  serverPort: 8737,
  serverPairingRequired: true,
  externalArchiveFallback: false,
};

export function createMockClient(options: MockOptions = {}): IpcClient {
  const appName = options.appName ?? "Comic Suite (mock)";
  const version = options.version ?? "0.1.0-mock";
  const settings: Record<SettingKey, SettingValue> = { ...DEFAULTS, ...options.settings };
  const sessions = new Map<string, ReaderStateDto>();
  const recents: RecentComicDto[] = [];
  let nextSession = 1;
  /** 阅读队列（READ-03）：浏览器模式只按传入的多选顺序，或只有当前文件。 */
  let queue: string[] = [];
  let queueIndex = 0;
  const mockComics: ComicRowDto[] = Array.from(
    { length: options.libraryComicCount ?? 0 },
    (_value, index) => ({
      id: index + 1,
      fileName: `${String(index).padStart(5, "0")}.cbz`,
      path: `系列${String(index % 200).padStart(3, "0")}/卷${String(index % 997).padStart(3, "0")}/${String(index).padStart(5, "0")}.cbz`,
      pageCount: 80 + (index % 220),
      hasCover: false,
      title: `第 ${index} 部`,
      series: `性能系列${String(index % 200).padStart(3, "0")}`,
      number: String(index % 40),
      writer: "采样作者",
      publisher: "采样出版社",
      year: 2021,
      read: index % 2 === 0,
      currentPage: 1,
      rating: ((index % 10) / 2) as number,
      coverPage: 1,
      coverStamp: 0,
      missing: false,
      favorite: index % 7 === 0,
      sizeBytes: 1_000_000 + index * 1_000,
      addedAt: 1_800_000_000 - (index % 365) * 86_400,
    }),
  );
  const mockFolders: FolderNodeDto[] = Array.from(
    { length: options.libraryFolderCount ?? 0 },
    (_value, index) => ({
      id: index + 1,
      parentId: index < 100 ? 0 : (index % 100) + 1,
      name: index < 100 ? `系列${String(index).padStart(3, "0")}` : `卷${String(index).padStart(3, "0")}`,
      path:
        index < 100
          ? `系列${String(index).padStart(3, "0")}`
          : `系列${String(index % 100).padStart(3, "0")}/卷${String(index).padStart(3, "0")}`,
      comicCount: 0,
      totalComicCount: Math.floor(mockComics.length / Math.max(options.libraryFolderCount ?? 1, 1)),
      folderCount: index < 100 ? Math.ceil(((options.libraryFolderCount ?? 0) - 100) / 100) : 0,
    }),
  );

  const spreadsFor = (pageCount: number, mode: ViewMode, coverSingle: boolean): number[][] => {
    if (pageCount <= 0) return [];
    if (mode !== "double") {
      return Array.from({ length: pageCount }, (_value, index) => [index + 1]);
    }
    const result: number[][] = [];
    let cursor = 1;
    if (coverSingle) {
      result.push([1]);
      cursor = 2;
    }
    while (cursor <= pageCount) {
      result.push(cursor < pageCount ? [cursor, cursor + 1] : [cursor]);
      cursor += 2;
    }
    return result;
  };

  const requireSession = (sessionId: string): ReaderStateDto => {
    const session = sessions.get(sessionId);
    if (!session) {
      throw new Error(`会话不存在: ${sessionId}`);
    }
    return session;
  };

  /** 路径 → 标题（去扩展名；与 Rust 侧 `queue_title` 一致）。 */
  const titleOf = (path: string): string => {
    const name = path.split("/").pop() ?? path;
    const dot = name.lastIndexOf(".");
    return dot > 0 ? name.slice(0, dot) : name;
  };

  /** 应用元数据补丁（只写给定字段；`null` = 清空数字字段）。 */
  const applyMetadataPatch = (row: ComicRowDto, patch: ComicMetadataPatchDto) => {
    if (patch.title !== undefined) row.title = patch.title;
    if (patch.series !== undefined) row.series = patch.series;
    if (patch.number !== undefined) row.number = patch.number;
    if (patch.writer !== undefined) row.writer = patch.writer;
    if (patch.publisher !== undefined) row.publisher = patch.publisher;
    if (patch.year !== undefined) row.year = patch.year ?? null;
  };

  const client: IpcClient = {
    appInfo: async (): Promise<AppInfo> => ({
      name: appName,
      version,
      build: "mock",
      platform: {
        os: "macos",
        arch: "aarch64",
        osVersion: "mock",
        appDataDir: "/tmp/comic-suite-mock",
      },
    }),
    ping: async () => ({ ok: true, version }),
    settingsGet: async (key) => settings[key],
    settingsSet: async (key, value) => {
      settings[key] = value;
    },
    openComic: async (request): Promise<OpenComicResult> => {
      const sessionId = `mock-session-${nextSession++}`;
      const pageCount = options.pageCount ?? 10;
      const title = request.path.split("/").pop() ?? request.path;
      // 队列：多选顺序优先，否则只有当前文件（浏览器模式没有目录扫描）
      queue = (request.queue ?? [request.path]).slice();
      queueIndex = Math.max(0, queue.indexOf(request.path));
      const state: ReaderStateDto = {
        rawOnly: false,
        imageFilters: "",
        rotation: 0,
        pageRotations: {},
        sessionId,
        key: `f:mock-hash-${sessionId}:${pageCount}`,
        title,
        pageCount,
        currentPage: request.page ?? 1,
        read: false,
        bookmarks: [-1, -1, -1],
        layout: {
          mode: "double",
          direction: "leftToRight",
          coverSingle: true,
          offset: 0,
        },
        spreads: spreadsFor(pageCount, "double", true),
      };
      sessions.set(sessionId, state);
      recents.unshift({
        hash: `mock-hash-${sessionId}`,
        path: request.path,
        title,
        pageCount,
        currentPage: state.currentPage,
        openedAt: Math.floor(Date.now() / 1000),
      });
      return {
        sessionId,
        title,
        pageCount,
        currentPage: state.currentPage,
        rawOnly: false,
      };
    },
    readerState: async (sessionId) => requireSession(sessionId),
    setProgress: async (sessionId, page, read) => {
      const session = requireSession(sessionId);
      session.currentPage = Math.min(Math.max(1, page), session.pageCount);
      session.read = read || session.currentPage === session.pageCount;
      const recent = recents.find((entry) => entry.path.endsWith(session.title));
      if (recent) recent.currentPage = session.currentPage;
      return session;
    },
    setBookmark: async (sessionId, slot, page) => {
      const session = requireSession(sessionId);
      if (slot < 0 || slot > 2) throw new Error(`书签槽位非法: ${slot}`);
      session.bookmarks[slot] = page === null ? -1 : page;
      return session;
    },
    setLayout: async (sessionId, layout) => {
      const session = requireSession(sessionId);
      session.layout = { ...layout };
      session.spreads = spreadsFor(session.pageCount, layout.mode, layout.coverSingle);
      return session;
    },
    recent: async (limit) => recents.slice(0, Math.max(0, limit)),
    closeSession: async (sessionId) => sessions.delete(sessionId),
    pageInfo: async (sessionId) => {
      const session = requireSession(sessionId);
      return {
        pageCount: session.pageCount,
        sizes: Array.from({ length: session.pageCount }, () => ({
          width: 1000,
          height: 1500,
        })),
      };
    },
    cliPath: async () => null,
    takePendingPath: async () => null,
    setFilters: async (sessionId) => requireSession(sessionId),
    setRotation: async (sessionId) => requireSession(sessionId),
    exportPages: async () => {
      // 浏览器模式没有本地文件系统；导出走桌面端 IPC（READ-22）
      throw new Error("导出仅在桌面应用中可用");
    },
    exportConflicts: async () => {
      throw new Error("导出仅在桌面应用中可用");
    },
    cancelExport: async () => false,
    queueInfo: async (sessionId) => {
      requireSession(sessionId);
      const info: ReaderQueueDto = {
        position: queue.length === 0 ? 0 : queueIndex + 1,
        total: queue.length,
        hasPrevious: queueIndex > 0,
        hasNext: queueIndex >= 0 && queueIndex + 1 < queue.length,
      };
      if (queueIndex > 0) info.previousTitle = titleOf(queue[queueIndex - 1] ?? "");
      if (queueIndex >= 0 && queueIndex + 1 < queue.length) {
        info.nextTitle = titleOf(queue[queueIndex + 1] ?? "");
      }
      return info;
    },
    openAdjacent: async (sessionId, direction) => {
      requireSession(sessionId);
      const target = direction === "next" ? queueIndex + 1 : queueIndex - 1;
      const path = queue[target];
      if (path === undefined) return null;
      return client.openComic({ path });
    },
    problems: async () => [],
    skipProblem: async () => null,
    memoryInfo: async () => ({
      cacheBytes: 0,
      capacityBytes: 192 * 1024 * 1024,
      entries: 0,
      degraded: false,
    }),
    clearReaderCache: async () => 0,
    pageCacheStats: async (): Promise<ReaderPageCacheStatsDto> => ({
      bytes: 0,
      capacityBytes: 1024 * 1024 * 1024,
      entries: 0,
      directory: "",
    }),
    clearPageCache: async () => 0,
    setPageCacheMb: async (mb): Promise<ReaderPageCacheStatsDto> => ({
      bytes: 0,
      capacityBytes: mb * 1024 * 1024,
      entries: 0,
      directory: "",
    }),
    log: async () => undefined,
    libraryCreate: async (request): Promise<LibraryInfoDto> => ({
      name: request.name,
      rootPath: request.path,
      comicCount: 0,
      folderCount: 0,
    }),
    libraryOpen: async (path): Promise<LibraryInfoDto> => ({
      name: path.split("/").pop() ?? path,
      rootPath: path,
      comicCount: 0,
      folderCount: 0,
    }),
    sortPreference: async () => ({ sort: "fileName", direction: "asc" }),
    setSortPreference: async () => undefined,
    navigationState: async () => null,
    setNavigationState: async () => undefined,
    checkThirdParty: async (template) => ({
      configured: (template ?? "").trim() !== "",
      exists: true,
      ...((template ?? "").trim() !== "" ? { program: "/usr/bin/true" } : {}),
    }),
    openThirdParty: async () => undefined,
    scanPaused: async () => false,
    setScanPaused: async (paused) => paused,
    stats: async () => ({
      comics: 0,
      folders: 0,
      sizeBytes: 0,
      pages: 0,
      read: 0,
      unread: 0,
      inProgress: 0,
      favorite: 0,
      byRating: [],
      byPublisher: [],
      byDecade: [],
      recentDays: [],
      largest: [],
      sampled: false,
      sampleStep: 1,
    }),
    registry: async () => [],
    renameRegistryEntry: async () => undefined,
    removeRegistryEntry: async () => undefined,
    relocateRegistryEntry: async () => undefined,
    libraryInfo: async () =>
      mockComics.length > 0
        ? {
            name: "浏览器采样库",
            rootPath: "/mock",
            comicCount: mockComics.length,
            folderCount: mockFolders.length,
          }
        : null,
    libraryScan: async () => ({
      added: 0,
      updated: 0,
      skipped: 0,
      failed: 0,
      missing: 0,
      cancelled: false,
    }),
    importPaths: async (request) => ({
      imported: request.paths.length,
      skipped: [],
      summary: { added: 0, updated: 0, skipped: 0, failed: 0, missing: 0, cancelled: false },
    }),
    startScan: async () => true,
    cancelScan: async () => false,
    libraryComics: async (): Promise<ComicRowDto[]> => mockComics,
    librarySearch: async (): Promise<ComicRowDto[]> => mockComics,
    searchFields: async () => [],
    searchCount: async (): Promise<number> => mockComics.length,
    continueReading: async (limit): Promise<ComicRowDto[]> => mockComics.slice(0, limit),
    folders: async () => mockFolders,
    viewCounts: async () => ({
      all: mockComics.length,
      unread: mockComics.filter((comic) => !comic.read).length,
      inProgress: 0,
      highlyRated: mockComics.filter((comic) => comic.rating >= 4).length,
      recent: mockComics.length,
      missing: 0,
      favorites: mockComics.filter((comic) => comic.favorite).length,
    }),
    comicTaxonomy: async () => ({ labelIds: [], listIds: [], favorite: false }),
    setFavorite: async () => undefined,
    setProgressForComic: async () => undefined,
    setRead: async () => undefined,
    setRating: async () => undefined,
    comicMetadata: async (comicId): Promise<ComicMetadataDto> => {
      const row = mockComics.find((comic) => comic.id === comicId);
      return {
        title: row?.title ?? "",
        series: row?.series ?? "",
        number: row?.number ?? "",
        volume: "",
        alternateSeries: "",
        alternateNumber: "",
        writer: row?.writer ?? "",
        penciller: "",
        inker: "",
        colorist: "",
        letterer: "",
        coverArtist: "",
        editor: "",
        publisher: row?.publisher ?? "",
        genre: "",
        notes: "",
        summary: "",
        edited: false,
        ...(row?.year === null || row?.year === undefined ? {} : { year: row.year }),
      };
    },
    updateMetadata: async (request) => {
      const row = mockComics.find((comic) => comic.id === request.comicId);
      if (!row) throw new Error(`漫画不存在: ${request.comicId}`);
      applyMetadataPatch(row, request.patch);
    },
    updateMetadataBatch: async (request) => {
      for (const comicId of request.comicIds) {
        const row = mockComics.find((comic) => comic.id === comicId);
        if (row) applyMetadataPatch(row, request.patch);
      }
      return request.comicIds.length;
    },
    writebackMetadata: async () => ({
      hashChanged: false,
    }),
    exportMetadata: async (request) => request.comicIds.length,
    organizePreview: async () => [],
    organizeApply: async () => ({ renamed: 0, skipped: 0, failed: 0, failures: [] }),
    organizeUndo: async () => ({ restored: 0, failed: 0, failures: [] }),
    organizeFolderPreview: async () => [],
    organizeFolderApply: async () => ({ renamed: 0, skipped: 0, failed: 0, failures: [] }),
    organizeUnfinished: async () => [],
    assignNumbersPreview: async (request) => ({
      rows: request.comicIds.map((comicId, index) => ({
        comicId,
        comicInfoId: comicId,
        fileName: "",
        series: "",
        oldNumber: "",
        newNumber: String(request.options.start + index * request.options.step),
        status: "will_change",
        detail: "",
      })),
      conflicts: [],
    }),
    assignNumbersApply: async (request) => ({
      assigned: request.rows.filter((row) => row.status === "will_change").length,
      skipped: request.rows.filter((row) => row.status !== "will_change").length,
      failed: 0,
      failures: [],
    }),
    assignNumbersUndo: async () => ({ restored: 0, failed: 0, failures: [] }),
    assignNumbersLast: async () => null,
    duplicates: async () => ({ groups: [], totalWastedBytes: 0, ignoredGroupCount: 0 }),
    duplicatesIgnore: async () => undefined,
    duplicatesDelete: async () => ({ deleted: 0, failures: [] }),
    duplicatesExport: async (request) => `${request.dir}/duplicates.csv`,
    maintenanceBackup: async (kind) => ({
      id: 1,
      filePath: "/comics/.comiclibrarian/backups/mock.db",
      kind,
      sizeBytes: 1024,
      createdAt: 1_800_000_000,
      exists: true,
    }),
    maintenanceBackups: async () => [],
    maintenanceDeleteBackup: async () => undefined,
    maintenanceRestore: async () => ({
      source: "/comics/.comiclibrarian/backups/mock.db",
      versionBefore: 12,
      versionAfter: 12,
    }),
    maintenanceRepair: async (deep) => ({
      ok: true,
      quickCheck: "ok",
      ...(deep ? { integrityCheck: "ok" } : {}),
      actions: [],
      problems: [],
    }),
    maintenanceRebuild: async () => ({
      exportedState: "/comics/.comiclibrarian/rebuilt-state.json",
      comics: 0,
      labelsRelinked: 0,
      listsRelinked: 0,
      favoritesRelinked: 0,
    }),
    maintenanceDiagnose: async (path) => ({
      path,
      dbExists: true,
      ok: true,
      quickCheck: "ok",
      problems: [],
      version: 12,
      comics: 0,
      backups: [],
    }),
    maintenanceRepairPath: async (_path, deep) => ({
      ok: true,
      quickCheck: "ok",
      ...(deep ? { integrityCheck: "ok" } : {}),
      actions: [],
      problems: [],
    }),
    maintenanceRestorePath: async () => ({
      source: "/comics/.comiclibrarian/backups/mock.db",
      versionBefore: 12,
      versionAfter: 12,
    }),
    exportYdb: async (request) => ({
      path: request.path,
      exported: request.comicIds.length,
      labels: 0,
      lists: 0,
    }),
    ydbPreview: async () => ({ total: 0, matched: 0, unmatched: 0, entries: [] }),
    ydbImport: async () => ({
      matched: 0,
      unmatched: 0,
      labelsAdded: 0,
      listsAdded: 0,
    }),
    comicVineSearchVolumes: async () => [],
    comicVineListIssues: async () => [],
    comicVineApply: async () => 0,
    exportCovers: async (request) => ({
      written: request.comicIds.length,
      skipped: 0,
      dir: request.dir,
    }),
    syncReaderState: async () => 0,
    labels: async () => [],
    createLabel: async (name) => ({ id: 1, name, color: "#2F6FEB", comicCount: 0 }),
    deleteLabel: async () => undefined,
    setLabelColor: async () => undefined,
    setLabel: async () => undefined,
    readingLists: async () => [],
    createList: async (name) => ({ id: 1, name, comicCount: 0 }),
    renameLabel: async (labelId, name) => ({ id: labelId, name, color: "#2F6FEB", comicCount: 0 }),
    renameList: async (listId, name) => ({ id: listId, name, comicCount: 0 }),
    reorderList: async () => undefined,
    deleteList: async () => undefined,
    setList: async () => undefined,
    listByFilter: async (): Promise<ComicRowDto[]> => [],
    setCoverPage: async () => undefined,
    setCustomCover: async () => undefined,
    resetCover: async () => undefined,
    revealInFinder: async () => undefined,
    revealFolder: async () => undefined,
    createFolder: async () => 1,
    renameFolder: async () => undefined,
    deleteFolder: async () => 0,
    cacheStats: async () => ({ files: 0, bytes: 0 }),
    clearCache: async () => 0,
    deleteMany: async (comicIds) => comicIds.length,
    purgeMissing: async () => 0,
    missingCount: async () => 0,
    removeComic: async () => undefined,
    rescanComic: async () => undefined,
    deleteMetadata: async () => undefined,
    openInReader: async () => undefined,
    libraryCliPath: async () => null,
  };
  return client;
}
