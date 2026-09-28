// 书库数据层：库句柄、网格数据、侧栏数据的唯一加载与刷新入口。
// 数据来源：IPC 客户端（Rust 侧 `comic-library-core`）；消费方：`useLibraryCommands` 与 `App`。
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";

import {
  BackendError,
  describeError,
  type AppInfo,
  type ComicRowDto,
  type FolderNodeDto,
  type IpcClient,
  type LabelDto,
  type LibraryDiagnosisDto,
  type CoverCacheStatsDto,
  type ScanProgressDto,
  type LibraryEntryDto,
  type LibrarySortDirection,
  type LibrarySortKey,
  type LibraryInfoDto,
  type PingResult,
  type ReadingListDto,
  type ScanSummaryDto,
  type ViewCountsDto,
} from "@comic-suite/ipc";

import { folderAncestors } from "./folder-tree";
import {
  canGoBack,
  canGoForward,
  currentEntry,
  emptyNavigation,
  goBack,
  goForward,
  parseNavigation,
  pushEntry,
  replaceEntry,
  resolveFolderFallback,
  sameScope,
  sameView,
  serializeNavigation,
  type NavigationSnapshot,
  type NavigationState,
} from "./navigation";
import {
  DEFAULT_VIEW,
  searchRequestFor,
  withDefaultView,
  withFavoritesView,
  withFolderView,
  withLabelView,
  withListView,
  type ViewState,
} from "./library-view";

/** 卡片右键菜单的位置与目标。 */
export interface MenuState {
  comicId: number;
  x: number;
  y: number;
}

const EXPANDED_STORAGE_KEY = "library.folderExpanded";

function loadExpandedFolders(): number[] {
  try {
    const raw = window.localStorage.getItem(EXPANDED_STORAGE_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed.filter((id): id is number => typeof id === "number") : [];
  } catch {
    return [];
  }
}

/** 数据层对外暴露的状态与刷新入口（动作见 `useLibraryCommands`）。 */
export interface LibraryData {
  ipc: IpcClient;
  info: AppInfo | null;
  ping: PingResult | null;
  library: LibraryInfoDto | null;
  /** 多库注册表（libraries.json）。 */
  registry: LibraryEntryDto[];
  /** 封面缓存占用（LIB-07）。 */
  cacheStats: CoverCacheStatsDto | null;
  /** 当前查询命中的总数（服务端 COUNT，LIB-10）。 */
  resultCount: number | null;
  /** 扫描进度（进行中非 null）。 */
  scanProgress: ScanProgressDto | null;
  /** 继续阅读（LIB-17：在读 + 最近打开倒序，最多 3 部）。 */
  continueReading: ComicRowDto[];
  comics: ComicRowDto[];
  scanSummary: ScanSummaryDto | null;
  busy: boolean;
  error: string | null;
  labels: LabelDto[];
  lists: ReadingListDto[];
  folders: FolderNodeDto[];
  viewCounts: ViewCountsDto | null;
  expandedFolders: number[];
  missingCount: number;
  selected: number[];
  view: ViewState;
  activeView: string;
  activeComicId: number | null;
  menu: MenuState | null;
  menuComicId: number | null;
  /** 搜索框即时值（去抖后提交）。 */
  searchText: string;
  searchError: string | null;
  setError: (message: string | null) => void;
  setBusy: (busy: boolean) => void;
  setSelected: Dispatch<SetStateAction<number[]>>;
  /** 单击卡片：普通点击=单选并设为活动项；⌘/Ctrl=切换；Shift=从锚点范围选择（LIB-08）。 */
  selectComic: (comicId: number, modifiers: { toggle: boolean; range: boolean }) => void;
  /** ⌘A：全选当前网格。 */
  selectAll: () => void;
  setActiveComicId: (comicId: number | null) => void;
  setMenu: (menu: MenuState | null) => void;
  setSearchText: (text: string) => void;
  setViewValue: Dispatch<SetStateAction<ViewState>>;
  setActiveViewValue: (view: string) => void;
  setLibraryInfo: (info: LibraryInfoDto) => void;
  resetView: () => void;
  /** 应用排序偏好（打开库时调用）。 */
  applySortPreference: (sort: LibrarySortKey, direction: LibrarySortDirection) => void;
  setScanSummary: (summary: ScanSummaryDto) => void;
  setScanProgress: (progress: ScanProgressDto | null) => void;
  /** 用本地图片路径设为某漫画封面（拖放出口，LIB-22）。 */
  setCustomCoverPath: (comicId: number, imagePath: string) => void;
  setComics: Dispatch<SetStateAction<ComicRowDto[]>>;
  loadComics: (state: ViewState) => Promise<void>;
  refreshSidebar: () => Promise<void>;
  refreshLibraryInfo: () => Promise<void>;
  refreshRegistry: () => Promise<void>;
  refreshCacheStats: () => Promise<void>;
  selectDefaultView: (item: string) => void;
  selectLabel: (label: LabelDto) => void;
  selectList: (list: ReadingListDto) => void;
  selectFolder: (folderId: number) => void;
  toggleFolder: (folderId: number) => void;
  createLibrary: () => Promise<void>;
  openExistingLibrary: () => Promise<void>;
  /** 「库受损」向导状态（打开的库无法使用时置位，null = 关闭）。 */
  damagedLibrary: { path: string; diagnosis: LibraryDiagnosisDto } | null;
  closeDamagedLibrary: () => void;
  /** 修复/恢复后重试打开同一个库。 */
  retryDamagedLibrary: () => Promise<void>;
  /** 导航栈（LIB-38）：前进/后退与滚动恢复。 */
  canGoBack: boolean;
  canGoForward: boolean;
  goBack: () => void;
  goForward: () => void;
  /** 目录被删/改名后的回退提示（读一次后清空）。 */
  navigationNotice: string | null;
  clearNavigationNotice: () => void;
  /** 网格滚动位置恢复令牌（变化即滚到对应位置）。 */
  restoreScroll: { top: number; token: number } | null;
  /** 网格滚动位置上报（写入当前导航层）。 */
  reportScrollPosition: (top: number) => void;
  rescan: () => Promise<void>;
}

/** 打开库时的初始化 + 视图驱动的网格刷新。 */
export function useLibraryData(ipc: IpcClient): LibraryData {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [ping, setPing] = useState<PingResult | null>(null);
  const [library, setLibrary] = useState<LibraryInfoDto | null>(null);
  const [registry, setRegistry] = useState<LibraryEntryDto[]>([]);
  const [cacheStats, setCacheStats] = useState<CoverCacheStatsDto | null>(null);
  const [resultCount, setResultCount] = useState<number | null>(null);
  const [scanProgress, setScanProgress] = useState<ScanProgressDto | null>(null);
  const [continueReading, setContinueReading] = useState<ComicRowDto[]>([]);
  const [comics, setComics] = useState<ComicRowDto[]>([]);
  const [scanSummary, setScanSummary] = useState<ScanSummaryDto | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<ViewState>(DEFAULT_VIEW);
  const [activeView, setActiveView] = useState("全部漫画");
  const [labels, setLabels] = useState<LabelDto[]>([]);
  const [lists, setLists] = useState<ReadingListDto[]>([]);
  const [folders, setFolders] = useState<FolderNodeDto[]>([]);
  const [viewCounts, setViewCounts] = useState<ViewCountsDto | null>(null);
  const [expandedFolders, setExpandedFolders] = useState<number[]>(loadExpandedFolders);
  const [missingCount, setMissingCount] = useState(0);
  const [selected, setSelected] = useState<number[]>([]);
  /** Shift 多选的范围锚点（上一次单击的漫画）。 */
  const selectionAnchor = useRef<number | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [damagedLibrary, setDamagedLibrary] = useState<{
    path: string;
    diagnosis: LibraryDiagnosisDto;
  } | null>(null);
  /** 导航栈与滚动恢复（LIB-38）：null = 还没有库。 */
  const [navigation, setNavigation] = useState<NavigationState | null>(null);
  const [navigationNotice, setNavigationNotice] = useState<string | null>(null);
  const [restoreScroll, setRestoreScroll] = useState<{ top: number; token: number } | null>(null);
  const navigationRef = useRef<NavigationState | null>(null);
  /** 刚刚由导航层应用的视图：视图变化 effect 用它区分「导航」与「用户操作」。 */
  const pendingRestoreRef = useRef<ViewState | null>(null);
  const restoreTokenRef = useRef(0);
  const foldersRef = useRef<FolderNodeDto[]>([]);
  const [activeComicId, setActiveComicId] = useState<number | null>(null);
  /** 搜索框即时值（去抖 180ms 后提交为 `view.query`，见 LIB-10）。 */
  const [searchText, setSearchText] = useState("");
  /** 搜索语法错误（显示在搜索框下方；出错时保留上一次结果）。 */
  const [searchError, setSearchError] = useState<string | null>(null);

  const loadComics = useCallback(
    async (state: ViewState) => {
      const request = searchRequestFor(state);
      const rows = await ipc.librarySearch(request);
      setComics(rows);
      // 命中总数（服务端 COUNT + 5 秒缓存，LIB-10）；失败时退回已加载行数
      try {
        setResultCount(await ipc.searchCount(request));
      } catch {
        setResultCount(rows.length);
      }
      // 继续阅读横幅（LIB-17：在读 + 最近打开倒序）
      try {
        setContinueReading(await ipc.continueReading(3));
      } catch {
        setContinueReading([]);
      }
    },
    [ipc],
  );

  /** 侧栏数据：标签 / 阅读列表 / 目录树 / 计数（失败不阻塞网格）。 */
  const refreshSidebar = useCallback(async () => {
    try {
      const [nextLabels, nextLists, nextFolders, nextCounts, nextMissing] = await Promise.all([
        ipc.labels(),
        ipc.readingLists(),
        ipc.folders(),
        ipc.viewCounts(),
        ipc.missingCount(),
      ]);
      setLabels(nextLabels);
      setLists(nextLists);
      setFolders(nextFolders);
      setViewCounts(nextCounts);
      setMissingCount(nextMissing);
    } catch (cause) {
      // 侧栏数据加载失败不阻塞网格，但必须让用户与日志能看见（禁止静默失败）
      setError(describeError(cause));
    }
  }, [ipc]);

  /** 封面缓存占用（失败时保留上一次结果）。 */
  const refreshCacheStats = useCallback(async () => {
    try {
      setCacheStats(await ipc.cacheStats());
    } catch {
      // 没有库时保持空值
    }
  }, [ipc]);

  /** 多库注册表（失败时保留上一次结果）。 */
  const refreshRegistry = useCallback(async () => {
    try {
      setRegistry(await ipc.registry());
    } catch (cause) {
      setError(describeError(cause));
    }
  }, [ipc]);

  const refreshLibraryInfo = useCallback(async () => {
    const refreshed = await ipc.libraryInfo();
    if (refreshed) setLibrary(refreshed);
  }, [ipc]);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [appInfo, pingResult, current] = await Promise.all([
          ipc.appInfo(),
          ipc.ping(),
          ipc.libraryInfo(),
        ]);
        if (cancelled) return;
        setInfo(appInfo);
        setPing(pingResult);
        setLibrary(current);
        await refreshRegistry();
        if (current) {
          await refreshSidebar();
          await refreshCacheStats();
          // 排序偏好按库记忆（LIB-11）
          try {
            const preference = await ipc.sortPreference();
            setView((currentView) => ({
              ...currentView,
              sort: preference.sort,
              direction: preference.direction,
            }));
          } catch {
            // 偏好读取失败时保持默认排序
          }
        }
      } catch (cause) {
        if (!cancelled) setError(describeError(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc, refreshRegistry, refreshSidebar]);

  // 视图状态是网格数据的唯一来源：变化即重新查询
  useEffect(() => {
    if (searchText === view.query) return;
    const timer = setTimeout(() => {
      setView((current) => ({ ...current, query: searchText }));
    }, 180);
    return () => clearTimeout(timer);
  }, [searchText, view.query]);

  // 导航（LIB-38）：目录 id → 相对路径（目录被删/改名后按路径回退）
  useEffect(() => {
    foldersRef.current = folders;
  }, [folders]);

  /** 全新的导航层（默认视图）。 */
  const freshSnapshot = useCallback(
    (): NavigationSnapshot => ({
      view: DEFAULT_VIEW,
      selected: [],
      activeComicId: null,
      scrollTop: 0,
      folderPath: null,
    }),
    [],
  );

  /** 应用一层导航：目录不存在时回退到最近可用父目录并提示。 */
  const applySnapshot = useCallback((entry: NavigationSnapshot) => {
    const fallback = resolveFolderFallback(foldersRef.current, entry.folderPath);
    if (fallback.missing) {
      setNavigationNotice(
        fallback.folderPath === null
          ? "原目录已不存在，已回到「全部漫画」"
          : `原目录已不存在，已回到 ${fallback.folderPath}`,
      );
    }
    const nextView: ViewState = { ...entry.view, folderId: fallback.folderId };
    pendingRestoreRef.current = nextView;
    setView(nextView);
    setSelected(entry.selected);
    setActiveComicId(entry.activeComicId);
    restoreTokenRef.current += 1;
    setRestoreScroll({ top: entry.scrollTop, token: restoreTokenRef.current });
  }, []);

  useEffect(() => {
    navigationRef.current = navigation;
  }, [navigation]);

  /** 目录 id → 相对路径（导航层的目录回退依据）。 */
  const folderPathOf = useCallback((folderId: number | null): string | null => {
    if (folderId === null) return null;
    return foldersRef.current.find((folder) => folder.id === folderId)?.path ?? null;
  }, []);

  // 打开库（或切换库）时恢复上次的导航位置；没有记录就从默认视图开始
  const libraryPath = library?.rootPath ?? null;
  useEffect(() => {
    if (libraryPath === null) {
      navigationRef.current = null;
      setNavigation(null);
      return;
    }
    let cancelled = false;
    void (async () => {
      try {
        if (foldersRef.current.length === 0) {
          // 目录树还没加载时先补齐，否则目录回退会误判成「目录已不存在」
          await refreshSidebar();
        }
        const stored = parseNavigation(await ipc.navigationState());
        if (cancelled) return;
        if (stored !== null) {
          navigationRef.current = stored;
          setNavigation(stored);
          applySnapshot(currentEntry(stored));
          return;
        }
      } catch {
        // 读不到/解析失败都回落到默认视图
      }
      if (cancelled) return;
      const fresh = emptyNavigation(freshSnapshot());
      navigationRef.current = fresh;
      setNavigation(fresh);
    })();
    return () => {
      cancelled = true;
    };
  }, [applySnapshot, freshSnapshot, ipc, libraryPath, refreshSidebar]);

  // 视图变化 → 范围变化压栈、搜索/排序就地替换（浏览器语义）
  useEffect(() => {
    if (library === null) return;
    const pending = pendingRestoreRef.current;
    const fromRestore = pending !== null && sameView(pending, view);
    pendingRestoreRef.current = null;
    setNavigation((current) => {
      if (current === null || fromRestore) return current;
      const entry = currentEntry(current);
      if (sameScope(entry.view, view)) {
        return replaceEntry(current, { ...entry, view });
      }
      return pushEntry(current, {
        view,
        selected: [],
        activeComicId: null,
        scrollTop: 0,
        folderPath: folderPathOf(view.folderId),
      });
    });
  }, [folderPathOf, library, view]);

  // 选中项 / 活动漫画写入当前层（不产生新层）
  useEffect(() => {
    setNavigation((current) => {
      if (current === null) return current;
      const entry = currentEntry(current);
      const sameSelection =
        entry.selected.length === selected.length &&
        entry.selected.every((id, index) => id === selected[index]);
      if (sameSelection && entry.activeComicId === activeComicId) return current;
      return replaceEntry(current, { ...entry, selected, activeComicId });
    });
  }, [activeComicId, selected]);

  // 导航栈持久化（去抖 500 ms；滚动也会触发，所以不能每次滚动都写盘）
  useEffect(() => {
    if (library === null || navigation === null) return;
    const timer = setTimeout(() => {
      void ipc.setNavigationState(serializeNavigation(navigation)).catch(() => undefined);
    }, 500);
    return () => clearTimeout(timer);
  }, [ipc, library, navigation]);

  // 目录回退提示 6 秒后自动消失（信息性提示，不用用户手动关）
  useEffect(() => {
    if (navigationNotice === null) return;
    const timer = setTimeout(() => setNavigationNotice(null), 6_000);
    return () => clearTimeout(timer);
  }, [navigationNotice]);

  useEffect(() => {
    if (!library) return;
    void loadComics(view).then(
      () => setSearchError(null),
      (cause: unknown) => {
        const message = describeError(cause);
        // 语法错误只提示搜索框，不清空网格（见 LIB-10 语义规则 8）
        if (cause instanceof BackendError && cause.code === "invalidInput") {
          setSearchError(message);
        } else {
          setError(message);
        }
      },
    );
  }, [library, loadComics, view]);

  useEffect(() => {
    try {
      window.localStorage.setItem(EXPANDED_STORAGE_KEY, JSON.stringify(expandedFolders));
    } catch {
      // 隐私模式下 localStorage 不可写：展开状态仅在本次会话有效
    }
  }, [expandedFolders]);

  // 定时更新（LIB-03 的“周期性更新”）：应用打开时每 10 分钟做一次增量扫描
  useEffect(() => {
    if (!library) return;
    const timer = setInterval(() => {
      void (async () => {
        try {
          // 暂停自动更新时不扫描（LIB-35：托盘与界面共用同一开关）
          if (await ipc.scanPaused()) return;
          setScanSummary(await ipc.libraryScan());
          await refreshSidebar();
          await loadComics(view);
        } catch {
          // 定时扫描失败不打扰用户；手动点“更新库”可看具体错误
        }
      })();
    }, 10 * 60 * 1000);
    return () => clearInterval(timer);
  }, [ipc, library, loadComics, refreshSidebar, view]);

  // 命令行/拖放带目录启动时：直接建库并扫描（便于自动化验证与快速上手）
  useEffect(() => {
    void (async () => {
      try {
        const cliPath = await ipc.libraryCliPath();
        if (!cliPath) return;
        const existing = await ipc.libraryInfo();
        if (existing) {
          setLibrary(existing);
          await refreshSidebar();
          return;
        }
        const name = cliPath.split("/").filter(Boolean).pop() ?? "我的漫画";
        setBusy(true);
        setLibrary(await ipc.libraryCreate({ path: cliPath, name }));
        setScanSummary(await ipc.libraryScan());
        await refreshSidebar();
        await refreshLibraryInfo();
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    })();
  }, [ipc, refreshLibraryInfo, refreshSidebar]);

  /** 卡片单击：单选 / ⌘ 切换 / Shift 范围（锚点为上一次单击）。 */
  const selectComic = (comicId: number, modifiers: { toggle: boolean; range: boolean }) => {
    setActiveComicId(comicId);
    if (modifiers.range && selectionAnchor.current !== null) {
      const ids = comics.map((comic) => comic.id);
      const from = ids.indexOf(selectionAnchor.current);
      const to = ids.indexOf(comicId);
      if (from >= 0 && to >= 0) {
        const [start, end] = from <= to ? [from, to] : [to, from];
        setSelected(ids.slice(start, end + 1));
        return;
      }
    }
    selectionAnchor.current = comicId;
    if (modifiers.toggle) {
      setSelected((current) =>
        current.includes(comicId)
          ? current.filter((id) => id !== comicId)
          : [...current, comicId],
      );
      return;
    }
    setSelected([comicId]);
  };

  /** ⌘A 全选当前网格。 */
  const selectAll = () => setSelected(comics.map((comic) => comic.id));

  const selectDefaultView = (item: string) => {
    setActiveView(item);
    setView((current) =>
      item === "收藏" ? withFavoritesView(current) : withDefaultView(current, item),
    );
  };

  const selectLabel = (label: LabelDto) => {
    setActiveView(`标签：${label.name}`);
    setView((current) => withLabelView(current, label.id));
  };

  const selectList = (list: ReadingListDto) => {
    setActiveView(`列表：${list.name}`);
    setView((current) => withListView(current, list.id));
  };

  const selectFolder = (folderId: number) => {
    const folder = folders.find((node) => node.id === folderId);
    setActiveView(folder ? `文件夹：${folder.name}` : "全部漫画");
    setExpandedFolders((current) => [
      ...new Set([...current, ...folderAncestors(folders, folderId)]),
    ]);
    setView((current) => withFolderView(current, folderId));
  };

  const toggleFolder = (folderId: number) =>
    setExpandedFolders((current) =>
      current.includes(folderId)
        ? current.filter((id) => id !== folderId)
        : [...current, folderId],
    );

  /** 建库：选目录 → 建库 → 首次扫描（含封面）→ 刷新。 */
  const createLibrary = useCallback(async () => {
    setError(null);
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, multiple: false, title: "选择漫画根目录" });
      if (typeof picked !== "string") return;
      const name = picked.split("/").filter(Boolean).pop() ?? "我的漫画";
      setBusy(true);
      setLibrary(await ipc.libraryCreate({ path: picked, name }));
      setScanSummary(await ipc.libraryScan());
      setView(DEFAULT_VIEW);
      await refreshSidebar();
      await refreshLibraryInfo();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, refreshLibraryInfo, refreshSidebar]);

  const openExistingLibrary = useCallback(async () => {
    setError(null);
    let pickedPath: string | null = null;
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, multiple: false, title: "选择已有库目录" });
      if (typeof picked !== "string") return;
      pickedPath = picked;
      setBusy(true);
      setLibrary(await ipc.libraryOpen(picked));
      setView(DEFAULT_VIEW);
      setActiveView("全部漫画");
      await refreshSidebar();
    } catch (cause) {
      // 数据库打不开 → 进入「库受损」向导（LIB-30）
      if (
        cause instanceof BackendError &&
        cause.code === "databaseCorrupt" &&
        pickedPath !== null
      ) {
        try {
          setDamagedLibrary({
            path: pickedPath,
            diagnosis: await ipc.maintenanceDiagnose(pickedPath),
          });
        } catch (diagnosisCause) {
          setError(describeError(diagnosisCause));
        }
      } else {
        setError(describeError(cause));
      }
    } finally {
      setBusy(false);
    }
  }, [ipc, refreshSidebar]);

  /** 修复/恢复后重试打开同一个库；成功则关闭向导。 */
  const retryDamagedLibrary = useCallback(async () => {
    if (damagedLibrary === null) return;
    setBusy(true);
    try {
      setLibrary(await ipc.libraryOpen(damagedLibrary.path));
      setDamagedLibrary(null);
      setView(DEFAULT_VIEW);
      setActiveView("全部漫画");
      await refreshSidebar();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [damagedLibrary, ipc, refreshSidebar]);

  const rescan = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      setScanSummary(await ipc.libraryScan());
      await refreshSidebar();
      await loadComics(view);
      await refreshLibraryInfo();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, loadComics, refreshLibraryInfo, refreshSidebar, view]);

  return {
    ipc,
    info,
    ping,
    library,
    registry,
    cacheStats,
    resultCount,
    scanProgress,
    continueReading,
    comics,
    scanSummary,
    busy,
    error,
    labels,
    lists,
    folders,
    viewCounts,
    expandedFolders,
    missingCount,
    selected,
    view,
    activeView,
    activeComicId,
    menu,
    menuComicId: menu === null ? null : menu.comicId,
    searchText,
    searchError,
    setError,
    setBusy,
    setSelected,
    setActiveComicId,
    selectComic,
    selectAll,
    setMenu,
    setSearchText,
    setViewValue: setView,
    setActiveViewValue: setActiveView,
    setLibraryInfo: setLibrary,
    applySortPreference: (sort, direction) =>
      setView((current) => ({ ...current, sort, direction })),
    resetView: () => setView(DEFAULT_VIEW),
    setScanSummary,
    setScanProgress,
    setCustomCoverPath: (comicId, imagePath) => {
      void (async () => {
        try {
          await ipc.setCustomCover(comicId, imagePath);
          await loadComics(view);
        } catch (cause) {
          setError(describeError(cause));
        }
      })();
    },
    setComics,
    loadComics,
    refreshSidebar,
    refreshLibraryInfo,
    refreshRegistry,
    refreshCacheStats,
    selectDefaultView,
    selectLabel,
    selectList,
    selectFolder,
    toggleFolder,
    createLibrary,
    openExistingLibrary,
    damagedLibrary,
    closeDamagedLibrary: () => setDamagedLibrary(null),
    retryDamagedLibrary,
    canGoBack: navigation !== null && canGoBack(navigation),
    canGoForward: navigation !== null && canGoForward(navigation),
    goBack: () => {
      const current = navigationRef.current;
      if (current === null || !canGoBack(current)) return;
      const next = goBack(current);
      navigationRef.current = next;
      setNavigation(next);
      applySnapshot(currentEntry(next));
    },
    goForward: () => {
      const current = navigationRef.current;
      if (current === null || !canGoForward(current)) return;
      const next = goForward(current);
      navigationRef.current = next;
      setNavigation(next);
      applySnapshot(currentEntry(next));
    },
    navigationNotice,
    clearNavigationNotice: () => setNavigationNotice(null),
    restoreScroll,
    reportScrollPosition: (top) => {
      setNavigation((current) => {
        if (current === null) return current;
        const entry = currentEntry(current);
        if (entry.scrollTop === top) return current;
        return replaceEntry(current, { ...entry, scrollTop: top });
      });
    },
    rescan,
  };
}
