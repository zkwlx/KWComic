import { useCallback, useEffect, useState } from "react";

import {
  createIpcClient,
  createMockClient,
  describeError,
  shouldUseMock,
  type AppInfo,
  type ComicRowDto,
  type IpcClient,
  type LibraryInfoDto,
  type PingResult,
  type LibraryFilter,
  type LibrarySortKey,
  type ScanSummaryDto,
} from "@comic-suite/ipc";
import {
  AppShell,
  ToolbarButton,
  ToolbarField,
  ToolbarGroup,
  ToolbarLabel,
} from "@comic-suite/ui";

import styles from "./library.module.css";

export function createDefaultClient(): IpcClient {
  return shouldUseMock()
    ? createMockClient({ appName: "Comic Library (mock)" })
    : createIpcClient();
}

export interface AppProps {
  client?: IpcClient;
}

/** 书库应用：建库 → 扫描 → 网格（见 docs/05 L1/L2/L7）。 */
export function App({ client }: AppProps) {
  const [ipc] = useState(() => client ?? createDefaultClient());
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [ping, setPing] = useState<PingResult | null>(null);
  const [library, setLibrary] = useState<LibraryInfoDto | null>(null);
  const [comics, setComics] = useState<ComicRowDto[]>([]);
  const [scanSummary, setScanSummary] = useState<ScanSummaryDto | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [activeView, setActiveView] = useState("全部漫画");
  const [sort, setSort] = useState<LibrarySortKey>("fileName");

  /** 唯一写入方：搜索/排序/筛选/扫描后的网格数据都走这里。 */
  const refreshComics = useCallback(
    async (query: string, sortKey: LibrarySortKey, filter: LibraryFilter = "all") => {
      const rows = await ipc.librarySearch({ query, sort: sortKey, filter, limit: 0 });
      setComics(rows);
    },
    [ipc],
  );

  /** 侧栏默认列表 → 后端筛选（见 docs/05 LIB-12/LIB-17）。 */
  const filterForView = (view: string): LibraryFilter =>
    view === "未读"
      ? "unread"
      : view === "在读"
        ? "inProgress"
        : view === "高评分"
          ? "highlyRated"
          : view === "最近添加"
            ? "recent"
            : "all";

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
        if (current) await refreshComics("", "fileName");
      } catch (cause) {
        if (!cancelled) setError(describeError(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc, refreshComics]);

  /** 建库：选目录 → 建库 → 首次扫描（含封面）→ 刷新网格。 */
  const createLibrary = useCallback(async () => {
    setError(null);
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, multiple: false, title: "选择漫画根目录" });
      if (typeof picked !== "string") return;
      const name = picked.split("/").filter(Boolean).pop() ?? "我的漫画";
      setBusy(true);
      const created = await ipc.libraryCreate({ path: picked, name });
      setLibrary(created);
      const summary = await ipc.libraryScan();
      setScanSummary(summary);
      await refreshComics("", "fileName");
      const refreshed = await ipc.libraryInfo();
      if (refreshed) setLibrary(refreshed);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, refreshComics]);

  const openExistingLibrary = useCallback(async () => {
    setError(null);
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, multiple: false, title: "选择已有库目录" });
      if (typeof picked !== "string") return;
      setBusy(true);
      const opened = await ipc.libraryOpen(picked);
      setLibrary(opened);
      await refreshComics("", "fileName");
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, refreshComics]);

  const rescan = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const summary = await ipc.libraryScan();
      setScanSummary(summary);
      await refreshComics(search, sort, filterForView(activeView));
      const refreshed = await ipc.libraryInfo();
      if (refreshed) setLibrary(refreshed);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, refreshComics, search, sort]);

  const openInReader = useCallback(
    async (comicPath: string) => {
      try {
        await ipc.openInReader(comicPath);
      } catch (cause) {
        setError(describeError(cause));
      }
    },
    [ipc],
  );

  /** 命令行/拖放带目录启动时：直接建库并扫描（便于自动化验证与快速上手）。 */
  useEffect(() => {
    void (async () => {
      try {
        const cliPath = await ipc.libraryCliPath();
        if (!cliPath) return;
        const existing = await ipc.libraryInfo();
        if (existing) {
          setLibrary(existing);
          await refreshComics("", "fileName");
          return;
        }
        const name = cliPath.split("/").filter(Boolean).pop() ?? "我的漫画";
        setBusy(true);
        const created = await ipc.libraryCreate({ path: cliPath, name });
        setLibrary(created);
        const summary = await ipc.libraryScan();
        setScanSummary(summary);
        await refreshComics("", "fileName");
        const refreshed = await ipc.libraryInfo();
        if (refreshed) setLibrary(refreshed);
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    })();
  }, [ipc, refreshComics]);

  const visibleComics = comics;

  return (
    <AppShell
      toolbar={
        <>
          <ToolbarGroup>
            <ToolbarButton disabled={busy} onClick={() => void createLibrary()}>
              新建库
            </ToolbarButton>
            <ToolbarButton disabled={busy} onClick={() => void openExistingLibrary()}>
              打开库
            </ToolbarButton>
            <ToolbarButton disabled={busy || !library} shortcut="⌘R" onClick={() => void rescan()}>
              更新库
            </ToolbarButton>
            <ToolbarButton
              disabled={busy || !library}
              onClick={() => {
                void (async () => {
                  const updated = await ipc.syncReaderState();
                  await refreshComics(search, sort, filterForView(activeView));
                  setError(updated > 0 ? null : "阅读器暂无新进度");
                })();
              }}
            >
              同步进度
            </ToolbarButton>
          </ToolbarGroup>
          <ToolbarField
            aria-label="搜索漫画"
            placeholder="按文件名搜索"
            value={search}
            onChange={(event) => {
              setSearch(event.target.value);
              void refreshComics(event.target.value, sort);
            }}
            disabled={!library}
          />
          <ToolbarGroup>
            {(
              [
                ["fileName", "文件名"],
                ["series", "系列"],
                ["year", "年份"],
                ["pageCount", "页数"],
                ["added", "新增"],
              ] as const
            ).map(([key, label]) => (
              <ToolbarButton
                key={key}
                disabled={!library}
                onClick={() => {
                  setSort(key);
                  void refreshComics(search, key);
                }}
              >
                {sort === key ? `▾ ${label}` : label}
              </ToolbarButton>
            ))}
          </ToolbarGroup>
          <ToolbarLabel>
            <span data-testid="backend-status">
              {ping ? `后端就绪 v${ping.version}` : error ? `错误：${error}` : "连接中…"}
            </span>
          </ToolbarLabel>
        </>
      }
      sidebar={
        <nav>
          <section className={styles.sidebarSection}>
            <h2 className={styles.sidebarTitle}>图书馆</h2>
            {["全部漫画", "未读", "在读", "高评分", "最近添加"].map((item) => (
              <button
                key={item}
                type="button"
                onClick={() => {
                  setActiveView(item);
                  void refreshComics(search, sort, filterForView(item));
                }}
                className={`${styles.sidebarItem} ${
                  activeView === item ? styles.sidebarItemActive : ""
                }`}
              >
                {item}
                <span className={styles.sidebarCount}>
                  {item === "全部漫画" ? comics.length : 0}
                </span>
              </button>
            ))}
          </section>
          <section className={styles.sidebarSection}>
            <h2 className={styles.sidebarTitle}>标签</h2>
            <p className={styles.sidebarCount}>M5 提供标签与颜色</p>
          </section>
          <section className={styles.sidebarSection}>
            <h2 className={styles.sidebarTitle}>阅读列表</h2>
            <p className={styles.sidebarCount}>M5 支持拖拽排序</p>
          </section>
        </nav>
      }
      inspector={
        <>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>当前库</div>
            <div className={styles.inspectorValue} data-testid="library-name">
              {library?.name ?? "未创建"}
            </div>
          </div>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>路径</div>
            <div className={styles.inspectorValue}>{library?.rootPath ?? "—"}</div>
          </div>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>漫画 / 目录</div>
            <div className={styles.inspectorValue}>
              {library ? `${library.comicCount} / ${library.folderCount}` : "—"}
            </div>
          </div>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>最近一次扫描</div>
            <div className={styles.inspectorValue}>
              {scanSummary
                ? `新增 ${scanSummary.added} · 跳过 ${scanSummary.skipped} · 失败 ${scanSummary.failed}`
                : "—"}
            </div>
          </div>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>应用</div>
            <div className={styles.inspectorValue} data-testid="app-name">
              {info?.name ?? "加载中…"}
            </div>
          </div>
        </>
      }
      statusBar={
        <>
          <span>{`${comics.length} 部漫画`}</span>
          <span>{busy ? "正在扫描…" : "双击封面用阅读器打开"}</span>
        </>
      }
    >
      <div className={styles.content}>
        <div className={styles.breadcrumb}>{activeView}</div>
        {busy ? <div className={styles.scanningBar}>正在扫描库并生成封面，请稍候…</div> : null}
        {error ? <div className={styles.scanningBar}>{error}</div> : null}
        <div className={styles.gridArea}>
          {comics.length === 0 ? (
            <div className={styles.emptyWrap}>
              <div className={styles.emptyCard}>
                <p className={styles.emptyTitle}>
                  {library ? "这个库还没有漫画" : "还没有库"}
                </p>
                <p className={styles.emptyHint}>
                  选一个漫画根目录建立库，Comic Library 会扫描它的全部子目录与压缩包，
                  <br />
                  生成封面网格与页数信息（不会移动或改名你的文件）。
                </p>
                <button
                  type="button"
                  className={styles.primaryAction}
                  disabled={busy}
                  onClick={() => void createLibrary()}
                >
                  创建库
                </button>
                <button
                  type="button"
                  className={styles.secondaryAction}
                  disabled={busy}
                  onClick={() => void openExistingLibrary()}
                >
                  打开已有库
                </button>
              </div>
            </div>
          ) : (
            <div className={styles.grid}>
              {visibleComics.map((comic) => (
                <button
                  key={comic.id}
                  type="button"
                  className={styles.comicCard}
                  data-testid="comic-card"
                  onDoubleClick={() => void openInReader(comic.path)}
                  title={`${comic.fileName}（双击用阅读器打开）`}
                >
                  {comic.hasCover ? (
                    <img
                      className={styles.comicCover}
                      src={`cover://thumb/${comic.id}`}
                      alt={comic.fileName}
                      loading="lazy"
                    />
                  ) : (
                    <div className={styles.gridCover} />
                  )}
                  <span className={styles.comicTitle}>
                    {comic.series ? `${comic.series}${comic.number ? ` #${comic.number}` : ""}` : comic.fileName}
                  </span>
                  <span className={styles.comicMeta}>
                    {`${comic.pageCount} 页${comic.writer ? ` · ${comic.writer}` : ""}`}
                  </span>
                  <span className={styles.comicMeta}>
                    {comic.read
                      ? "☑ 已读"
                      : comic.currentPage > 1
                        ? `▶ 读到 ${comic.currentPage} 页`
                        : "○ 未读"}
                    {comic.rating > 0 ? ` · ★${comic.rating}` : ""}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
    </AppShell>
  );
}
