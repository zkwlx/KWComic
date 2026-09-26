// 浏览器开发模式（VITE_IPC_MOCK=1）与前端单测使用的内存实现。
import type { IpcClient } from "./client";
import type {
  ComicRowDto,
  AppInfo,
  LibraryInfoDto,
  OpenComicResult,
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
}

const DEFAULTS: Record<SettingKey, SettingValue> = {
  language: "zh-CN",
  themeMode: "dark",
  backgroundColor: "#202020",
  prefetchPages: 2,
  memoryBudgetMb: 768,
};

export function createMockClient(options: MockOptions = {}): IpcClient {
  const appName = options.appName ?? "Comic Suite (mock)";
  const version = options.version ?? "0.1.0-mock";
  const settings: Record<SettingKey, SettingValue> = { ...DEFAULTS, ...options.settings };
  const sessions = new Map<string, ReaderStateDto>();
  const recents: RecentComicDto[] = [];
  let nextSession = 1;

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

  return {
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
      const state: ReaderStateDto = {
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
    libraryInfo: async () => null,
    libraryScan: async () => ({ added: 0, updated: 0, skipped: 0, failed: 0, missing: 0 }),
    libraryComics: async (): Promise<ComicRowDto[]> => [],
    librarySearch: async (): Promise<ComicRowDto[]> => [],
    searchFields: async () => [],
    folders: async () => [],
    viewCounts: async () => ({
      all: 0,
      unread: 0,
      inProgress: 0,
      highlyRated: 0,
      recent: 0,
      missing: 0,
      favorites: 0,
    }),
    comicTaxonomy: async () => ({ labelIds: [], listIds: [], favorite: false }),
    setFavorite: async () => undefined,
    setProgressForComic: async () => undefined,
    setRead: async () => undefined,
    setRating: async () => undefined,
    syncReaderState: async () => 0,
    labels: async () => [],
    createLabel: async (name) => ({ id: 1, name, color: "#2F6FEB", comicCount: 0 }),
    deleteLabel: async () => undefined,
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
    deleteMany: async (comicIds) => comicIds.length,
    purgeMissing: async () => 0,
    missingCount: async () => 0,
    removeComic: async () => undefined,
    rescanComic: async () => undefined,
    deleteMetadata: async () => undefined,
    openInReader: async () => undefined,
    libraryCliPath: async () => null,
  };
}
