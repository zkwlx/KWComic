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
  type LabelDto,
  type LibraryFilter,
  type ReadingListDto,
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
  const [labels, setLabels] = useState<LabelDto[]>([]);
  const [lists, setLists] = useState<ReadingListDto[]>([]);
  const [scope, setScope] = useState<{ kind: "all" | "label" | "list"; id?: number }>({
    kind: "all",
  });
  /** 多选集合（批量操作的输入；唯一写入方是本组件）。 */
  const [selected, setSelected] = useState<number[]>([]);
  /** 卡片右键菜单（相对窗口坐标）。 */
  const [menu, setMenu] = useState<{ comicId: number; x: number; y: number } | null>(null);
  /** 信息面板当前展示的漫画（单击卡片设置）。 */
  const [activeComicId, setActiveComicId] = useState<number | null>(null);
  const activeComic = comics.find((comic) => comic.id === activeComicId) ?? null;

  /** 唯一写入方：搜索/排序/筛选/扫描后的网格数据都走这里。 */
  const refreshComics = useCallback(
    async (
      query: string,
      sortKey: LibrarySortKey,
      filter: LibraryFilter = "all",
      currentScope: { kind: "all" | "label" | "list"; id?: number } = { kind: "all" },
    ) => {
      const rows = await ipc.librarySearch({
        query,
        sort: sortKey,
        filter,
        limit: 0,
        ...(currentScope.kind === "label" && currentScope.id ? { labelId: currentScope.id } : {}),
        ...(currentScope.kind === "list" && currentScope.id ? { listId: currentScope.id } : {}),
      });
      setComics(rows);
    },
    [ipc],
  );

  /** 标签与阅读列表（侧栏数据）。 */
  const refreshTaxonomy = useCallback(async () => {
    try {
      const [nextLabels, nextLists] = await Promise.all([ipc.labels(), ipc.readingLists()]);
      setLabels(nextLabels);
      setLists(nextLists);
    } catch {
      // 标签加载失败不影响网格
    }
  }, [ipc]);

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
        if (current) {
          await refreshComics("", "fileName");
          // 打开已有库时也要加载标签/列表，否则侧栏与批量操作是空的
          await refreshTaxonomy();
        }
      } catch (cause) {
        if (!cancelled) setError(describeError(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc, refreshComics, refreshTaxonomy]);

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

  // 定时更新（LIB-03 的"周期性更新"）：应用打开时每 10 分钟做一次增量扫描
  useEffect(() => {
    if (!library) return;
    const timer = setInterval(() => {
      void (async () => {
        try {
          const summary = await ipc.libraryScan();
          setScanSummary(summary);
          await refreshComics(search, sort, filterForView(activeView), scope);
        } catch {
          // 定时扫描失败不打扰用户；手动点"更新库"可看具体错误
        }
      })();
    }, 10 * 60 * 1000);
    return () => clearInterval(timer);
  }, [activeView, ipc, library, refreshComics, scope, search, sort]);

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
        await refreshTaxonomy();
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

  /** 删除/移除：先确认，再按语义调用后端（废纸篓 或 仅移除记录）。 */
  const removeComic = async (comicId: number, deleteFile: boolean) => {
    const fileName = comics.find((comic) => comic.id === comicId)?.fileName ?? `#${comicId}`;
    const message = deleteFile
      ? `将把《${fileName}》移入废纸篓（可恢复），并从库中移除。继续？`
      : `只会把《${fileName}》从库中移除，磁盘文件保留。继续？`;
    if (!window.confirm(message)) return;
    try {
      await ipc.removeComic(comicId, deleteFile);
      setSelected((current) => current.filter((id) => id !== comicId));
      await refreshComics(search, sort, filterForView(activeView), scope);
      await refreshTaxonomy();
    } catch (cause) {
      setError(describeError(cause));
    }
  };

  const toggleSelected = (comicId: number) =>
    setSelected((current) =>
      current.includes(comicId) ? current.filter((id) => id !== comicId) : [...current, comicId],
    );

  /** 对选中项批量执行（空选中时不做任何事）。 */
  const runBatch = async (action: (comicId: number) => Promise<unknown>) => {
    for (const comicId of selected) {
      await action(comicId);
    }
    await refreshComics(search, sort, filterForView(activeView), scope);
    await refreshTaxonomy();
  };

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
            {labels.length === 0 ? (
              <p className={styles.sidebarCount}>还没有标签</p>
            ) : (
              labels.map((label) => (
                <button
                  key={label.id}
                  type="button"
                  data-testid="label-item"
                  onClick={() => {
                    const next = { kind: "label" as const, id: label.id };
                    setScope(next);
                    setActiveView(`标签：${label.name}`);
                    void refreshComics(search, sort, "all", next);
                  }}
                  className={`${styles.sidebarItem} ${
                    scope.kind === "label" && scope.id === label.id ? styles.sidebarItemActive : ""
                  }`}
                >
                  <span style={{ color: label.color }}>● {label.name}</span>
                  <span className={styles.sidebarCount}>{label.comicCount}</span>
                </button>
              ))
            )}
            <button
              type="button"
              className={styles.sidebarItem}
              disabled={!library}
              onClick={() => {
                const name = window.prompt("新标签名称");
                if (!name) return;
                void (async () => {
                  await ipc.createLabel(name);
                  await refreshTaxonomy();
                })();
              }}
            >
              ＋ 新建标签
            </button>
          </section>
          <section className={styles.sidebarSection}>
            <h2 className={styles.sidebarTitle}>阅读列表</h2>
            {lists.length === 0 ? (
              <p className={styles.sidebarCount}>还没有列表</p>
            ) : (
              lists.map((list) => (
                <button
                  key={list.id}
                  type="button"
                  data-testid="list-item"
                  onClick={() => {
                    const next = { kind: "list" as const, id: list.id };
                    setScope(next);
                    setActiveView(`列表：${list.name}`);
                    void refreshComics(search, sort, "all", next);
                  }}
                  className={`${styles.sidebarItem} ${
                    scope.kind === "list" && scope.id === list.id ? styles.sidebarItemActive : ""
                  }`}
                >
                  <span>{list.name}</span>
                  <span className={styles.sidebarCount}>{list.comicCount}</span>
                </button>
              ))
            )}
            <button
              type="button"
              className={styles.sidebarItem}
              disabled={!library}
              onClick={() => {
                const name = window.prompt("新阅读列表名称");
                if (!name) return;
                void (async () => {
                  await ipc.createList(name);
                  await refreshTaxonomy();
                })();
              }}
            >
              ＋ 新建列表
            </button>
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
                ? `新增 ${scanSummary.added} · 更新 ${scanSummary.updated} · 跳过 ${scanSummary.skipped} · 失败 ${scanSummary.failed}${
                    scanSummary.missing > 0 ? ` · 缺失 ${scanSummary.missing}` : ""
                  }`
                : "—"}
            </div>
          </div>
          {activeComic ? (
            <>
              <div className={styles.inspectorBlock}>
                <div className={styles.inspectorLabel}>选中漫画</div>
                <div className={styles.inspectorValue} data-testid="active-comic">
                  {activeComic.series
                    ? `${activeComic.series}${activeComic.number ? ` #${activeComic.number}` : ""}`
                    : activeComic.fileName}
                </div>
              </div>
              {(
                [
                  ["标题", activeComic.title],
                  ["文件名", activeComic.fileName],
                  ["作者", activeComic.writer],
                  ["出版社", activeComic.publisher],
                  ["年份", activeComic.year ? String(activeComic.year) : ""],
                  ["页数", `${activeComic.pageCount}`],
                  ["封面页", `第 ${activeComic.coverPage} 页`],
                  [
                    "阅读状态",
                    activeComic.read
                      ? "已读"
                      : activeComic.currentPage > 1
                        ? `读到第 ${activeComic.currentPage} 页`
                        : "未读",
                  ],
                  ["评分", activeComic.rating > 0 ? `${activeComic.rating} 星` : "未评分"],
                ] as const
              ).map(([label, value]) =>
                value ? (
                  <div key={label} className={styles.inspectorBlock}>
                    <div className={styles.inspectorLabel}>{label}</div>
                    <div className={styles.inspectorValue}>{value}</div>
                  </div>
                ) : null,
              )}
              <div className={styles.inspectorBlock}>
                <div className={styles.inspectorLabel}>封面</div>
                <button
                  type="button"
                  className={styles.sidebarItem}
                  onClick={() => {
                    const input = window.prompt("设为第几页？", String(activeComic.coverPage));
                    const page = Number(input);
                    if (!page || page < 1) return;
                    void (async () => {
                      await ipc.setCoverPage(activeComic.id, page);
                      await refreshComics(search, sort, filterForView(activeView), scope);
                    })();
                  }}
                >
                 设为封面页…
                </button>
                <button
                  type="button"
                  className={styles.sidebarItem}
                  onClick={() => {
                    void (async () => {
                      const { open } = await import("@tauri-apps/plugin-dialog");
                      const picked = await open({
                        multiple: false,
                        filters: [{ name: "图片", extensions: ["jpg", "jpeg", "png", "webp"] }],
                      });
                      if (typeof picked !== "string") return;
                      await ipc.setCustomCover(activeComic.id, picked);
                      await refreshComics(search, sort, filterForView(activeView), scope);
                    })();
                  }}
                >
                  自定义封面…
                </button>
                <button
                  type="button"
                  className={styles.sidebarItem}
                  onClick={() => {
                    void (async () => {
                      await ipc.resetCover(activeComic.id);
                      await refreshComics(search, sort, filterForView(activeView), scope);
                    })();
                  }}
                >
                  重置封面
                </button>
              </div>
            </>
          ) : null}
          {scanSummary && scanSummary.missing > 0 ? (
            <div className={styles.inspectorBlock}>
              <div className={styles.inspectorLabel}>缺失记录</div>
              <div className={styles.inspectorValue}>{`${scanSummary.missing} 条`}</div>
              <button
                type="button"
                className={styles.sidebarItem}
                onClick={() => {
                  if (!window.confirm(`将清理 ${scanSummary.missing} 条缺失记录（磁盘上已无文件）。继续？`)) return;
                  void (async () => {
                    const purged = await ipc.purgeMissing();
                    await refreshComics(search, sort, filterForView(activeView), scope);
                    const summary = await ipc.libraryScan();
                    setScanSummary(summary);
                    setError(purged > 0 ? null : "没有可清理的缺失记录");
                  })();
                }}
              >
                清理缺失记录
              </button>
            </div>
          ) : null}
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
      <div className={styles.content} onClick={() => setMenu(null)}>
        <div className={styles.breadcrumb}>{activeView}</div>
        {menu ? (
          <div
            data-testid="comic-menu"
            className={styles.recentPanel ?? ""}
            style={{
              position: "fixed",
              top: menu.y,
              left: menu.x,
              zIndex: 50,
              minWidth: 168,
              padding: 6,
              border: "1px solid var(--cs-border)",
              borderRadius: 8,
              background: "var(--cs-surface)",
              boxShadow: "0 10px 30px rgb(0 0 0 / 35%)",
            }}
            onClick={(event) => event.stopPropagation()}
          >
            {(
              [
                ["用阅读器打开", () => void openInReader(comics.find((c) => c.id === menu.comicId)?.path ?? "")],
                ["标记已读", () => void ipc.setRead(menu.comicId, true).then(() => refreshComics(search, sort, filterForView(activeView), scope))],
                ["标记未读", () => void ipc.setRead(menu.comicId, false).then(() => refreshComics(search, sort, filterForView(activeView), scope))],
                ["移入废纸篓…", () => void removeComic(menu.comicId, true)],
                ["从库中移除…", () => void removeComic(menu.comicId, false)],
              ] as const
            ).map(([label, action]) => (
              <button
                key={label}
                type="button"
                className={styles.sidebarItem}
                onClick={() => {
                  setMenu(null);
                  action();
                }}
              >
                {label}
              </button>
            ))}
          </div>
        ) : null}
        {selected.length > 0 ? (
          <div className={styles.scanningBar} data-testid="batch-bar">
            {`已选 ${selected.length} 部：`}
            <button
              type="button"
              className={styles.secondaryAction}
              onClick={() => void runBatch((id) => ipc.setRead(id, true))}
            >
              标记已读
            </button>
            <button
              type="button"
              className={styles.secondaryAction}
              onClick={() => void runBatch((id) => ipc.setRead(id, false))}
            >
              标记未读
            </button>
            <select
              aria-label="批量打标签"
              defaultValue=""
              onChange={(event) => {
                const labelId = Number(event.target.value);
                if (!labelId) return;
                void runBatch((id) => ipc.setLabel(id, labelId, true));
                event.target.value = "";
              }}
            >
              <option value="">加入标签…</option>
              {labels.map((label) => (
                <option key={label.id} value={label.id}>
                  {label.name}
                </option>
              ))}
            </select>
            <select
              aria-label="批量加入列表"
              defaultValue=""
              onChange={(event) => {
                const listId = Number(event.target.value);
                if (!listId) return;
                void runBatch((id) => ipc.setList(id, listId, true));
                event.target.value = "";
              }}
            >
              <option value="">加入列表…</option>
              {lists.map((list) => (
                <option key={list.id} value={list.id}>
                  {list.name}
                </option>
              ))}
            </select>
            <button
              type="button"
              className={styles.secondaryAction}
              onClick={() => {
                if (!window.confirm(`将把 ${selected.length} 部漫画移入废纸篓（可恢复）。继续？`)) return;
                void (async () => {
                  await ipc.deleteMany(selected, true);
                  setSelected([]);
                  await refreshComics(search, sort, filterForView(activeView), scope);
                  await refreshTaxonomy();
                })();
              }}
            >
              移入废纸篓…
            </button>
            <button
              type="button"
              className={styles.secondaryAction}
              onClick={() => setSelected([])}
            >
              清除选择
            </button>
          </div>
        ) : null}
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
                  onClick={() => setActiveComicId(comic.id)}
                  onDoubleClick={() => void openInReader(comic.path)}
                  onContextMenu={(event) => {
                    event.preventDefault();
                    setMenu({ comicId: comic.id, x: event.clientX, y: event.clientY });
                  }}
                  title={`${comic.fileName}（双击用阅读器打开）`}
                >
                  <label
                    className={styles.comicMeta}
                    onClick={(event) => event.stopPropagation()}
                    onDoubleClick={(event) => event.stopPropagation()}
                  >
                    <input
                      type="checkbox"
                      aria-label={`选择 ${comic.fileName}`}
                      checked={selected.includes(comic.id)}
                      onChange={() => toggleSelected(comic.id)}
                    />
                    {` ${comic.pageCount} 页`}
                  </label>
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
                  <span
                    className={styles.comicMeta}
                    onClick={(event) => event.stopPropagation()}
                    onDoubleClick={(event) => event.stopPropagation()}
                  >
                    {[1, 2, 3, 4, 5].map((star) => (
                      <button
                        key={star}
                        type="button"
                        aria-label={`评 ${star} 星`}
                        data-testid={`rate-${star}`}
                        onClick={() => {
                          void (async () => {
                            await ipc.setRating(comic.id, comic.rating === star ? 0 : star);
                            await refreshComics(search, sort, filterForView(activeView), scope);
                          })();
                        }}
                        style={{
                          border: "none",
                          background: "transparent",
                          cursor: "pointer",
                          color: comic.rating >= star ? "var(--cs-warning)" : "var(--cs-border)",
                          padding: 0,
                          fontSize: 12,
                        }}
                      >
                        ★
                      </button>
                    ))}
                  </span>
                  {comic.missing ? (
                    <span className={styles.comicMeta} style={{ color: "var(--cs-danger)" }}>
                      ⚠ 文件缺失
                    </span>
                  ) : null}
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
