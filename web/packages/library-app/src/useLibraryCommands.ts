// 书库动作层：右键菜单、标签/列表分配、批量操作、删除、封面与强制重扫。
// 数据来源：`useLibraryData` 的状态；消费方：`App` 的事件处理。
import { useEffect, useState } from "react";

import {
  describeError,
  subscribe,
  subscribeDragDrop,
  type ComicRowDto,
  type ComicTaxonomyDto,
  type FolderNodeDto,
  type LibrarySortDirection,
  type LibrarySortKey,
  type ReadingListDto,
  type SearchFieldDto,
} from "@comic-suite/ipc";

import { folderPath } from "./folder-tree";
import type { LibraryData } from "./useLibraryData";

/** 动作层对外暴露的操作与派生数据。 */
export interface LibraryCommands {
  menuComic: ComicRowDto | null;
  menuTaxonomy: ComicTaxonomyDto | null;
  activeComic: ComicRowDto | null;
  activeFolder: FolderNodeDto | null;
  activeList: ReadingListDto | null;
  activeTaxonomy: ComicTaxonomyDto | null;
  breadcrumb: FolderNodeDto[];
  /** 语法帮助对话框状态与字段表。 */
  helpOpen: boolean;
  searchFields: SearchFieldDto[];
  openHelp: () => void;
  closeHelp: () => void;
  /** 应用搜索预设（写入搜索框，由数据层去抖后查询）。 */
  applySearchPreset: (query: string) => void;
  clearSearch: () => void;
  syncReaderProgress: () => void;
  /** 启动可取消扫描（有进度事件；返回 false 表示已有扫描在跑）。 */
  startScan: () => void;
  /** 取消正在进行的扫描。 */
  cancelScan: () => void;
  /** 切换到注册表里的另一个库。 */
  switchLibrary: (path: string) => void;
  renameCurrentLibrary: () => void;
  removeCurrentLibrary: () => void;
  relocateCurrentLibrary: () => void;
  setQuery: (query: string) => void;
  setSort: (sort: LibrarySortKey) => void;
  /** 切换升/降序并保存到当前库（LIB-11）。 */
  toggleSortDirection: () => void;
  createLabel: () => void;
  createList: () => void;
  renameLabel: (labelId: number, currentName: string) => void;
  setLabelColor: (labelId: number, color: string) => void;
  renameActiveList: () => void;
  deleteActiveList: () => void;
  openInReader: (comicPath: string) => void;
  openMenu: (comicId: number, x: number, y: number) => void;
  closeMenu: () => void;
  selectComic: (comicId: number) => void;
  toggleMenuLabel: (labelId: number) => void;
  toggleMenuList: (listId: number) => void;
  removeFromCurrentScope: (comicId: number) => void;
  setFavorite: (comicId: number, favorite: boolean) => void;
  deleteMetadata: (comicId: number) => void;
  rescanComic: (comicId: number) => void;
  removeComic: (comicId: number, deleteFile: boolean) => void;
  clearCoverCache: () => void;
  /** 在系统文件管理器中显示（LIB-14）。 */
  revealInFinder: (comicId: number) => void;
  /** 目录操作（LIB-33）：新建 / 重命名 / 删除。 */
  createFolder: (parentId: number | null) => void;
  renameFolder: (folderId: number, currentName: string) => void;
  deleteFolder: (folderId: number, name: string) => void;
  markRead: (comicId: number, read: boolean) => void;
  rateComic: (comicId: number, rating: number) => void;
  toggleSelected: (comicId: number) => void;
  clearSelection: () => void;
  batchMarkRead: (read: boolean) => void;
  batchAssignLabel: (labelId: number) => void;
  batchAssignList: (listId: number) => void;
  /** 设置类型（单条或批量）。 */
  setType: (comicId: number, typeId: number) => void;
  /** 批量设置类型。 */
  batchAssignType: (typeId: number) => void;
  /** 元数据编辑器（LIB-20 / M5-1）：单条或批量的目标。 */
  metadataEditor: { comicId: number | null; batchIds: number[]; fileName: string } | null;
  openMetadataEditor: () => void;
  closeMetadataEditor: () => void;
  /** 导出选中（或右键那一部）的元数据到目录（LIB-21）。 */
  exportMetadata: (comicId: number) => void;
  /** 保存封面为图片（LIB-23）：目标目录由用户选择，重名追加序号。 */
  exportCovers: (comicId: number) => void;
  /** Comic Vine 向导是否打开（LIB-24）；打开时用当前选中（或右键那一部）作为抓取目标。 */
  comicVineOpen: boolean;
  openComicVine: (comicId: number) => void;
  closeComicVine: () => void;
  /** 参与抓取的漫画（向导用）。 */
  comicVineTargets: ComicRowDto[];
  /** 重命名/整理对话框（LIB-26/27）：null = 关闭。 */
  organizeDialog: { mode: "rename" | "folder"; targets: ComicRowDto[] } | null;
  openOrganize: (comicId: number, mode: "rename" | "folder") => void;
  closeOrganize: () => void;
  /** 分配期号对话框（LIB-28）：null = 关闭。 */
  assignNumbersDialog: { targets: ComicRowDto[] } | null;
  openAssignNumbers: (comicId: number) => void;
  closeAssignNumbers: () => void;
  /** 批量评分（0–5）。 */
  batchRate: (rating: number) => void;
  batchDelete: () => void;
  removeSelectedFromScope: () => void;
  reorderList: (orderedIds: number[]) => void;
  setCoverPage: (comicId: number, page: number) => void;
  setCustomCover: (comicId: number) => void;
  resetCover: (comicId: number) => void;
  purgeMissing: () => void;
}

/** 把数据层状态包装成可直接绑定到界面的事件处理。 */
export function useLibraryCommands(data: LibraryData): LibraryCommands {
  const [menuTaxonomy, setMenuTaxonomy] = useState<ComicTaxonomyDto | null>(null);
  const [activeTaxonomy, setActiveTaxonomy] = useState<ComicTaxonomyDto | null>(null);
  const [helpOpen, setHelpOpen] = useState(false);
  const [metadataEditor, setMetadataEditor] = useState<{
    comicId: number | null;
    batchIds: number[];
    fileName: string;
  } | null>(null);
  const [comicVineTargets, setComicVineTargets] = useState<ComicRowDto[]>([]);
  const [comicVineOpen, setComicVineOpen] = useState(false);
  const [organizeDialog, setOrganizeDialog] = useState<{
    mode: "rename" | "folder";
    targets: ComicRowDto[];
  } | null>(null);
  const [assignNumbersDialog, setAssignNumbersDialog] = useState<{
    targets: ComicRowDto[];
  } | null>(null);
  const [searchFields, setSearchFields] = useState<SearchFieldDto[]>([]);
  const { ipc, view } = data;
  const menuComicId = data.menuComicId;

  // 右键菜单打开时读取该漫画的标签/列表归属（勾选态）
  useEffect(() => {
    if (menuComicId === null) {
      setMenuTaxonomy(null);
      return;
    }
    let cancelled = false;
    void (async () => {
      try {
        const taxonomy = await ipc.comicTaxonomy(menuComicId);
        if (!cancelled) setMenuTaxonomy(taxonomy);
      } catch {
        if (!cancelled) setMenuTaxonomy({ labelIds: [], listIds: [], favorite: false });
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc, menuComicId]);

  // 信息面板的归属显示（选中变化时刷新）
  useEffect(() => {
    const comicId = data.activeComicId;
    if (comicId === null) {
      setActiveTaxonomy(null);
      return;
    }
    let cancelled = false;
    void (async () => {
      try {
        const taxonomy = await ipc.comicTaxonomy(comicId);
        if (!cancelled) setActiveTaxonomy(taxonomy);
      } catch {
        if (!cancelled) setActiveTaxonomy(null);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [data.activeComicId, ipc]);

  // 阅读器写进度后会通过本机通道通知书库：立即增量同步并刷新网格（M3 门槛 ≤300 ms）
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const stop = await subscribe<string>("library-progress", () => {
          void (async () => {
            try {
              await ipc.syncReaderState();
              await data.refreshSidebar();
              await data.loadComics(data.view);
            } catch (cause) {
              data.setError(describeError(cause));
            }
          })();
        });
        if (cancelled) stop();
        else unlisten = stop;
      } catch {
        // 浏览器模式 / 单测没有 Tauri 事件总线：忽略
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
    // data/ipc 每次渲染都会变，事件监听只装一次即可（回调里读到的 data 是安装时的快照，
    // 但 syncReaderState/refreshSidebar/loadComics 都只依赖 ipc 与传入的 view，行为等价）
  }, [ipc]);

  // 拖入导入 / 拖图片设封面（LIB-08）：由前端判断落点，再调用对应命令
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const stop = await subscribeDragDrop((payload) => {
          if (payload.type !== "drop" || payload.paths.length === 0) return;
          const target = document.elementFromPoint(payload.x, payload.y) as HTMLElement | null;
          const card = target?.closest<HTMLElement>('[data-testid="comic-card"]');
          const comicId =
            card === null || card === undefined
              ? null
              : (() => {
                  const index = Number(card.dataset["comicIndex"] ?? Number.NaN);
                  return Number.isNaN(index) ? null : (data.comics[index]?.id ?? null);
                })();
          const isImage = (path: string) => /\.(jpe?g|png|webp)$/i.test(path);
          if (comicId !== null && payload.paths.length === 1 && isImage(payload.paths[0]!)) {
            // 拖图片到卡片 = 设为该漫画的自定义封面
            data.setCustomCoverPath(comicId, payload.paths[0]!);
            return;
          }
          run(async () => {
            const result = await ipc.importPaths({
              paths: payload.paths,
              ...(data.view.folderId !== null ? { folderId: data.view.folderId } : {}),
            });
            await data.refreshSidebar();
            await data.loadComics(data.view);
            await data.refreshLibraryInfo();
            data.setError(
              result.skipped.length > 0
                ? `导入 ${result.imported} 个文件，跳过 ${result.skipped.length} 个（${result.skipped[0]}）`
                : null,
            );
          });
        });
        if (cancelled) stop();
        else unlisten = stop;
      } catch {
        // 浏览器模式 / 单测没有 Tauri 拖放 API：忽略
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [ipc]);

  // 扫描进度与完成事件（M3-3：分阶段、可取消）
  useEffect(() => {
    let cancelled = false;
    const stops: Array<() => void> = [];
    void (async () => {
      try {
        const stopProgress = await subscribe<{
          scanned: number;
          total: number;
          added: number;
          updated: number;
          skipped: number;
          failed: number;
        }>("library-scan-progress", (progress) => {
          data.setScanProgress({
            scanned: progress.scanned,
            total: progress.total,
            added: progress.added,
            updated: progress.updated,
            skipped: progress.skipped,
            failed: progress.failed,
          });
        });
        const stopDone = await subscribe<{
          added: number;
          updated: number;
          skipped: number;
          failed: number;
          missing: number;
          cancelled: boolean;
        }>("library-scan-done", (summary) => {
          data.setScanProgress(null);
          data.setBusy(false);
          data.setScanSummary(summary);
          void (async () => {
            try {
              await data.refreshSidebar();
              await data.loadComics(data.view);
              await data.refreshLibraryInfo();
              await data.refreshCacheStats();
            } catch (cause) {
              data.setError(describeError(cause));
            }
          })();
        });
        const stopFailed = await subscribe<string>("library-scan-failed", (message) => {
          data.setScanProgress(null);
          data.setBusy(false);
          data.setError(message);
        });
        if (cancelled) {
          stopProgress();
          stopDone();
          stopFailed();
        } else {
          stops.push(stopProgress, stopDone, stopFailed);
        }
      } catch {
        // 浏览器模式 / 单测没有 Tauri 事件总线：忽略
      }
    })();
    return () => {
      cancelled = true;
      for (const stop of stops) stop();
    };
  }, [ipc]);

  // 文件系统监听触发的库变化：刷新网格与侧栏（M3-15；失败由轮询兜底）
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const stop = await subscribe<unknown>("library-changed", () => {
          void (async () => {
            try {
              await data.refreshSidebar();
              await data.loadComics(data.view);
              await data.refreshLibraryInfo();
            } catch (cause) {
              data.setError(describeError(cause));
            }
          })();
        });
        if (cancelled) stop();
        else unlisten = stop;
      } catch {
        // 浏览器模式 / 单测没有 Tauri 事件总线：忽略
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [ipc]);

  // 语法帮助打开时拉取字段白名单（后端是唯一来源，未接入字段也在表里）
  useEffect(() => {
    if (!helpOpen || searchFields.length > 0) return;
    let cancelled = false;
    void (async () => {
      try {
        const fields = await ipc.searchFields();
        if (!cancelled) setSearchFields(fields);
      } catch (cause) {
        if (!cancelled) data.setError(describeError(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [data, helpOpen, ipc, searchFields.length]);

  const runBatch = async (action: (comicId: number) => Promise<unknown>) => {
    for (const comicId of data.selected) {
      await action(comicId);
    }
    await data.refreshSidebar();
    await data.loadComics(data.view);
  };

  /** 统一执行异步动作：失败一律变成可见错误（禁止静默失败，见 docs/10 第 8 节）。 */
  const setFavorite = async (comicId: number, favorite: boolean) => {
    await ipc.setFavorite(comicId, favorite);
    await data.refreshSidebar();
    await data.loadComics(data.view);
  };

  /** ⌘D：收藏/取消收藏当前选中项（无选中时作用于信息面板里的漫画）。 */
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "d") return;
      const targetIds = data.selected.length > 0 ? data.selected : data.activeComicId !== null ? [data.activeComicId] : [];
      if (targetIds.length === 0) return;
      event.preventDefault();
      const allFavorite = targetIds.every(
        (comicId) => data.comics.find((comic) => comic.id === comicId)?.favorite ?? false,
      );
      run(async () => {
        for (const comicId of targetIds) {
          await setFavorite(comicId, !allFavorite);
        }
      });
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  });

  const run = (action: () => Promise<unknown>) => {
    void action().catch((cause: unknown) => data.setError(describeError(cause)));
  };

  return {
    menuComic: data.comics.find((comic) => comic.id === data.menuComicId) ?? null,
    menuTaxonomy,
    activeComic: data.comics.find((comic) => comic.id === data.activeComicId) ?? null,
    activeFolder: data.folders.find((folder) => folder.id === view.folderId) ?? null,
    activeList:
      view.scope.kind === "list"
        ? (data.lists.find((list) => list.id === view.scope.id) ?? null)
        : null,
    activeTaxonomy,
    breadcrumb: folderPath(data.folders, view.folderId),
    helpOpen,
    searchFields,
    openHelp: () => setHelpOpen(true),
    closeHelp: () => setHelpOpen(false),
    metadataEditor,
    // ⌘E / 信息面板：选中多部时进批量模式（只提交触碰过的字段）
    openMetadataEditor: () => {
      const selected = data.selected;
      if (selected.length > 1) {
        setMetadataEditor({ comicId: null, batchIds: selected, fileName: "" });
        return;
      }
      const target = data.comics.find((comic) => comic.id === data.activeComicId);
      if (!target) return;
      setMetadataEditor({ comicId: target.id, batchIds: [], fileName: target.fileName });
    },
    closeMetadataEditor: () => setMetadataEditor(null),
    exportMetadata: (comicId) => {
      run(async () => {
        const { open } = await import("@tauri-apps/plugin-dialog");
        const dir = await open({ directory: true, multiple: false });
        if (typeof dir !== "string") return;
        const targets =
          data.selected.length > 1 && data.selected.includes(comicId)
            ? data.selected
            : [comicId];
        const written = await ipc.exportMetadata({ comicIds: targets, dir });
        data.setActiveViewValue(`已导出 ${written} 份 ComicInfo.xml`);
      });
    },
    exportCovers: (comicId) => {
      run(async () => {
        const { open } = await import("@tauri-apps/plugin-dialog");
        const dir = await open({ directory: true, multiple: false });
        if (typeof dir !== "string") return;
        const targets =
          data.selected.length > 1 && data.selected.includes(comicId)
            ? data.selected
            : [comicId];
        const summary = await ipc.exportCovers({
          comicIds: targets,
          dir,
          format: "jpg",
          maxSize: 2000,
        });
        data.setActiveViewValue(
          `已导出 ${summary.written} 张封面${summary.skipped > 0 ? `（跳过 ${summary.skipped}）` : ""} → ${summary.dir}`,
        );
      });
    },
    comicVineOpen,
    comicVineTargets,
    openComicVine: (comicId) => {
      // 多选且包含右键那一部 → 批量抓取；否则只抓这一部
      const selected = data.selected.includes(comicId) ? data.selected : [comicId];
      const targets = data.comics.filter((comic) => selected.includes(comic.id));
      if (targets.length === 0) return;
      setComicVineTargets(targets);
      setComicVineOpen(true);
    },
    closeComicVine: () => setComicVineOpen(false),
    organizeDialog,
    openOrganize: (comicId, mode) => {
      const selected = data.selected.includes(comicId) ? data.selected : [comicId];
      const targets = data.comics.filter((comic) => selected.includes(comic.id));
      if (targets.length === 0) return;
      setOrganizeDialog({ mode, targets });
    },
    closeOrganize: () => setOrganizeDialog(null),
    assignNumbersDialog,
    // 多选时按当前视图顺序取选中项（顺序即分配顺序），未选中则只处理右键那一部
    openAssignNumbers: (comicId) => {
      const selected = data.selected.includes(comicId) ? data.selected : [comicId];
      const targets = data.comics.filter((comic) => selected.includes(comic.id));
      if (targets.length === 0) return;
      setAssignNumbersDialog({ targets });
    },
    closeAssignNumbers: () => setAssignNumbersDialog(null),
    applySearchPreset: (query) => data.setSearchText(query),
    clearSearch: () => data.setSearchText(""),

    switchLibrary: (path) => {
      run(async () => {
        const opened = await ipc.libraryOpen(path);
        data.setLibraryInfo(opened);
        data.resetView();
        data.setActiveViewValue("全部漫画");
        await data.refreshSidebar();
        await data.refreshRegistry();
      });
    },
    renameCurrentLibrary: () => {
      const current = data.library;
      if (!current) return;
      const name = window.prompt("库名称", current.name);
      if (!name || name === current.name) return;
      run(async () => {
        await ipc.renameRegistryEntry(current.rootPath, name);
        data.setLibraryInfo({ ...current, name });
        await data.refreshRegistry();
      });
    },
    removeCurrentLibrary: () => {
      const current = data.library;
      if (!current) return;
      if (!window.confirm(`把《${current.name}》从库列表移除？磁盘上的库文件会保留。`)) return;
      run(async () => {
        await ipc.removeRegistryEntry(current.rootPath);
        await data.refreshRegistry();
      });
    },
    relocateCurrentLibrary: () => {
      const current = data.library;
      if (!current) return;
      run(async () => {
        const { open } = await import("@tauri-apps/plugin-dialog");
        const picked = await open({ directory: true, multiple: false, title: "选择库的新位置" });
        if (typeof picked !== "string") return;
        await ipc.relocateRegistryEntry(current.rootPath, picked);
        const opened = await ipc.libraryOpen(picked);
        data.setLibraryInfo(opened);
        await data.refreshSidebar();
        await data.refreshRegistry();
      });
    },
    startScan: () => {
      if (!data.library) return;
      data.setBusy(true);
      data.setError(null);
      run(async () => {
        const started = await ipc.startScan();
        if (!started) {
          data.setError("已有扫描在进行中");
          data.setBusy(false);
        }
      });
    },
    cancelScan: () => {
      run(async () => {
        await ipc.cancelScan();
      });
    },
    syncReaderProgress: () => {
      run(async () => {
        const updated = await ipc.syncReaderState();
        await data.loadComics(data.view);
        data.setError(updated > 0 ? null : "阅读器暂无新进度");
      });
    },
    setQuery: (query) => data.setViewValue((current) => ({ ...current, query })),
    setSort: (sort) => {
      data.setViewValue((current) => ({ ...current, sort }));
      run(() =>
        ipc.setSortPreference({
          sort: data.view.sort === sort ? data.view.sort : sort,
          direction: data.view.direction,
        }),
      );
    },
    toggleSortDirection: () => {
      const direction: LibrarySortDirection = data.view.direction === "asc" ? "desc" : "asc";
      data.setViewValue((current) => ({ ...current, direction }));
      run(() => ipc.setSortPreference({ sort: data.view.sort, direction }));
    },

    createLabel: () => {
      const name = window.prompt("新标签名称");
      if (!name) return;
      run(async () => {
        await ipc.createLabel(name);
        await data.refreshSidebar();
      });
    },
    renameLabel: (labelId, currentName) => {
      const name = window.prompt("标签名称", currentName);
      if (!name || name === currentName) return;
      run(async () => {
        await ipc.renameLabel(labelId, name);
        await data.refreshSidebar();
      });
    },
    setLabelColor: (labelId, color) => {
      run(async () => {
        await ipc.setLabelColor(labelId, color);
        await data.refreshSidebar();
      });
    },
    createList: () => {
      const name = window.prompt("新阅读列表名称");
      if (!name) return;
      run(async () => {
        await ipc.createList(name);
        await data.refreshSidebar();
      });
    },
    renameActiveList: () => {
      const activeList =
        view.scope.kind === "list"
          ? (data.lists.find((list) => list.id === view.scope.id) ?? null)
          : null;
      if (!activeList) return;
      const name = window.prompt("重命名阅读列表", activeList.name);
      if (!name || name === activeList.name) return;
      run(async () => {
        await ipc.renameList(activeList.id, name);
        data.setActiveViewValue(`列表：${name}`);
        await data.refreshSidebar();
      });
    },
    deleteActiveList: () => {
      const activeList =
        view.scope.kind === "list"
          ? (data.lists.find((list) => list.id === view.scope.id) ?? null)
          : null;
      if (!activeList) return;
      if (!window.confirm(`删除阅读列表《${activeList.name}》？漫画与磁盘文件都会保留。`)) return;
      run(async () => {
        await ipc.deleteList(activeList.id);
        data.setActiveViewValue("全部漫画");
        data.resetView();
        await data.refreshSidebar();
      });
    },

    openInReader: (comicPath) => {
      run(() => ipc.openInReader(comicPath));
    },
    openMenu: (comicId, x, y) => data.setMenu({ comicId, x, y }),
    closeMenu: () => data.setMenu(null),
    selectComic: (comicId) => data.setActiveComicId(comicId),

    toggleMenuLabel: (labelId) => {
      const comicId = data.menuComicId;
      if (comicId === null || !menuTaxonomy) return;
      const assigned = menuTaxonomy.labelIds.includes(labelId);
      run(async () => {
        await ipc.setLabel(comicId, labelId, !assigned);
        setMenuTaxonomy(await ipc.comicTaxonomy(comicId));
        await data.refreshSidebar();
        await data.loadComics(data.view);
      });
    },
    toggleMenuList: (listId) => {
      const comicId = data.menuComicId;
      if (comicId === null || !menuTaxonomy) return;
      const assigned = menuTaxonomy.listIds.includes(listId);
      run(async () => {
        await ipc.setList(comicId, listId, !assigned);
        setMenuTaxonomy(await ipc.comicTaxonomy(comicId));
        await data.refreshSidebar();
        await data.loadComics(data.view);
      });
    },

    setFavorite: (comicId, favorite) => run(async () => setFavorite(comicId, favorite)),
    deleteMetadata: (comicId) => {
      if (
        !window.confirm(
          "只清空元数据（标题/系列/作者等），保留阅读进度、评分、标签与封面。继续？",
        )
      ) {
        return;
      }
      run(async () => {
        await ipc.deleteMetadata(comicId);
        await data.loadComics(data.view);
      });
    },

    removeFromCurrentScope: (comicId) => {
      const { scope } = view;
      if (scope.kind === "list" && scope.id !== undefined) {
        const listId = scope.id;
        run(async () => {
          await ipc.setList(comicId, listId, false);
          await data.refreshSidebar();
          await data.loadComics(data.view);
        });
      } else if (scope.kind === "label" && scope.id !== undefined) {
        const labelId = scope.id;
        run(async () => {
          await ipc.setLabel(comicId, labelId, false);
          await data.refreshSidebar();
          await data.loadComics(data.view);
        });
      }
    },

    rescanComic: (comicId) => {
      data.setBusy(true);
      run(async () => {
        try {
          await ipc.rescanComic(comicId);
          await data.loadComics(data.view);
        } finally {
          data.setBusy(false);
        }
      });
    },

    revealInFinder: (comicId) => run(() => ipc.revealInFinder(comicId)),

    createFolder: (parentId) => {
      const name = window.prompt("新文件夹名称");
      if (!name) return;
      run(async () => {
        const id = await ipc.createFolder(parentId, name);
        await data.refreshSidebar();
        await data.loadComics(data.view);
        data.selectFolder(id);
      });
    },
    renameFolder: (folderId, currentName) => {
      const name = window.prompt("重命名文件夹", currentName);
      if (!name || name === currentName) return;
      run(async () => {
        await ipc.renameFolder(folderId, name);
        await data.refreshSidebar();
        await data.loadComics(data.view);
      });
    },
    deleteFolder: (folderId, name) => {
      // 强确认：要求输入目录名（LIB-18 的目录删除语义）
      const typed = window.prompt(
        `将把《${name}》及其全部内容移入废纸篓（可恢复），并从库中移除记录。\n请输入目录名确认：`,
      );
      if (typed !== name) return;
      run(async () => {
        await ipc.deleteFolder(folderId);
        await data.refreshSidebar();
        await data.loadComics(data.view);
        await data.refreshLibraryInfo();
      });
    },

    clearCoverCache: () => {
      const stats = data.cacheStats;
      const size = stats ? `${(stats.bytes / 1024 / 1024).toFixed(1)} MB` : "";
      if (!window.confirm(`清理封面缓存（${size}）？下次扫描会重新生成。`)) return;
      run(async () => {
        await ipc.clearCache();
        await data.refreshCacheStats();
        await data.loadComics(data.view);
      });
    },

    removeComic: (comicId, deleteFile) => {
      const fileName = data.comics.find((comic) => comic.id === comicId)?.fileName ?? `#${comicId}`;
      const message = deleteFile
        ? `将把《${fileName}》移入废纸篓（可恢复），并从库中移除。继续？`
        : `只会把《${fileName}》从库中移除，磁盘文件保留。继续？`;
      if (!window.confirm(message)) return;
      run(async () => {
        await ipc.removeComic(comicId, deleteFile);
        data.setSelected((current) => current.filter((id) => id !== comicId));
        await data.refreshSidebar();
        await data.loadComics(data.view);
        await data.refreshLibraryInfo();
      });
    },

    markRead: (comicId, read) => {
      run(async () => {
        await ipc.setRead(comicId, read);
        await data.loadComics(data.view);
      });
    },
    rateComic: (comicId, rating) => {
      run(async () => {
        await ipc.setRating(comicId, rating);
        await data.loadComics(data.view);
      });
    },
    toggleSelected: (comicId) =>
      data.setSelected((current) =>
        current.includes(comicId) ? current.filter((id) => id !== comicId) : [...current, comicId],
      ),
    clearSelection: () => data.setSelected([]),
    batchMarkRead: (read) => run(() => runBatch((id) => ipc.setRead(id, read))),
    batchAssignLabel: (labelId) => run(() => runBatch((id) => ipc.setLabel(id, labelId, true))),
    batchAssignList: (listId) => run(() => runBatch((id) => ipc.setList(id, listId, true))),
    setType: (comicId, typeId) =>
      run(async () => {
        await ipc.setType(comicId, typeId);
        await data.loadComics(data.view);
      }),
    batchAssignType: (typeId) => run(() => runBatch((id) => ipc.setType(id, typeId))),
    batchRate: (rating) => run(() => runBatch((id) => ipc.setRating(id, rating))),
    batchDelete: () => {
      if (!window.confirm(`将把 ${data.selected.length} 部漫画移入废纸篓（可恢复）。继续？`)) return;
      run(async () => {
        await ipc.deleteMany(data.selected, true);
        data.setSelected([]);
        await data.refreshSidebar();
        await data.loadComics(data.view);
        await data.refreshLibraryInfo();
      });
    },
    removeSelectedFromScope: () => {
      const scope = view.scope;
      if (scope.kind === "list" && scope.id !== undefined) {
        const listId = scope.id;
        run(() => runBatch((comicId) => ipc.setList(comicId, listId, false)));
      } else if (scope.kind === "label" && scope.id !== undefined) {
        const labelId = scope.id;
        run(() => runBatch((comicId) => ipc.setLabel(comicId, labelId, false)));
      }
    },

    reorderList: (orderedIds) => {
      const listId = view.scope.kind === "list" ? view.scope.id : undefined;
      if (listId === undefined) return;
      data.setComics((current) =>
        [...current].sort((a, b) => orderedIds.indexOf(a.id) - orderedIds.indexOf(b.id)),
      );
      run(async () => {
        try {
          await ipc.reorderList(listId, orderedIds);
        } finally {
          await data.loadComics(data.view);
        }
      });
    },

    setCoverPage: (comicId, page) => {
      run(async () => {
        await ipc.setCoverPage(comicId, page);
        await data.loadComics(data.view);
      });
    },
    setCustomCover: (comicId) => {
      run(async () => {
        const { open } = await import("@tauri-apps/plugin-dialog");
        const picked = await open({
          multiple: false,
          filters: [{ name: "图片", extensions: ["jpg", "jpeg", "png", "webp"] }],
        });
        if (typeof picked !== "string") return;
        await ipc.setCustomCover(comicId, picked);
        await data.loadComics(data.view);
      });
    },
    resetCover: (comicId) => {
      run(async () => {
        await ipc.resetCover(comicId);
        await data.loadComics(data.view);
      });
    },
    purgeMissing: () => {
      if (!window.confirm(`将清理 ${data.missingCount} 条缺失记录（磁盘上已无文件）。继续？`)) return;
      run(async () => {
        const purged = await ipc.purgeMissing();
        await data.refreshSidebar();
        await data.loadComics(data.view);
        await data.refreshLibraryInfo();
        data.setError(purged > 0 ? null : "没有可清理的缺失记录");
      });
    },
  };
}
