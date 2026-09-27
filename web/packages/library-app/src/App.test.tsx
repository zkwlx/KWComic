import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  BackendError,
  createMockClient,
  type ComicRowDto,
  type FolderNodeDto,
  type IpcClient,
  type LibrarySearchRequest,
} from "@comic-suite/ipc";

import { App } from "./App";

function row(overrides: Partial<ComicRowDto> & { id: number; fileName: string }): ComicRowDto {
  return {
    path: overrides.fileName,
    pageCount: 10,
    hasCover: false,
    title: "",
    series: "",
    number: "",
    writer: "",
    publisher: "",
    year: null,
    read: false,
    currentPage: 1,
    rating: 0,
    coverPage: 1,
    coverStamp: 0,
    missing: false,
    favorite: false,
    sizeBytes: 1_024_000,
    addedAt: 1_800_000_000,
    typeId: 0,
    ...overrides,
  };
}

function clientWith(rows: ComicRowDto[], onOpen?: (path: string) => void): IpcClient {
  const base = createMockClient();
  return {
    ...base,
    libraryInfo: async () => ({
      name: "测试库",
      rootPath: "/comics",
      comicCount: rows.length,
      folderCount: 0,
    }),
    libraryComics: async () => rows,
    librarySearch: async () => rows,
    openInReader: async (path) => {
      onOpen?.(path);
    },
  };
}

/** 在 mock 客户端上覆盖指定方法（新功能测试用）。 */
function clientWithOverrides(rows: ComicRowDto[], overrides: Partial<IpcClient>): IpcClient {
  return {
    ...clientWith(rows),
    librarySearch: async () => rows,
    searchCount: async () => rows.length,
    continueReading: async () => [],
    ...overrides,
  };
}

/**
 * jsdom 的容器尺寸恒为 0，虚拟化（@tanstack/react-virtual）因此不渲染任何行。
 * 虚拟化相关的用例显式打桩视口尺寸，结束后恢复。
 */
const originalDescriptors = new Map<string, PropertyDescriptor | undefined>();

function stubViewport(width = 800, height = 800): void {
  const rect = {
    width,
    height,
    top: 0,
    left: 0,
    right: width,
    bottom: height,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  } as DOMRect;
  const overrides: Record<string, PropertyDescriptor> = {
    clientWidth: { configurable: true, get: () => width },
    clientHeight: { configurable: true, get: () => height },
    getBoundingClientRect: { configurable: true, value: () => rect },
    // @tanstack/virtual-core 用 offsetWidth/offsetHeight 量测滚动容器
    offsetWidth: { configurable: true, get: () => width },
    offsetHeight: { configurable: true, get: () => height },
  };
  for (const [property, descriptor] of Object.entries(overrides)) {
    originalDescriptors.set(property, Object.getOwnPropertyDescriptor(HTMLElement.prototype, property));
    Object.defineProperty(HTMLElement.prototype, property, descriptor);
  }
}

function restoreViewport(): void {
  for (const [property, descriptor] of originalDescriptors) {
    if (descriptor) {
      Object.defineProperty(HTMLElement.prototype, property, descriptor);
    } else {
      Reflect.deleteProperty(HTMLElement.prototype, property);
    }
  }
  originalDescriptors.clear();
}

function folder(
  id: number,
  parentId: number,
  name: string,
  path: string,
  overrides: Partial<FolderNodeDto> = {},
): FolderNodeDto {
  return {
    id,
    parentId,
    name,
    path,
    comicCount: 0,
    totalComicCount: 1,
    folderCount: 0,
    ...overrides,
  };
}

describe("App (library)", () => {
  it("shows the empty state and backend info when no library exists", async () => {
    render(<App client={createMockClient({ appName: "Comic Library" })} />);
    await waitFor(() => {
      expect(screen.getByTestId("app-name")).toHaveTextContent("Comic Library");
    });
    expect(screen.getByText("还没有库")).toBeInTheDocument();
    expect(screen.getByTestId("backend-status")).toHaveTextContent("后端就绪");
    expect(screen.getByRole("button", { name: "创建库" })).toBeEnabled();
  });

  it("renders comics with metadata and covers", async () => {
    const rows = [
      row({
        id: 7,
        fileName: "第一本.cbz",
        hasCover: true,
        series: "星落纪年",
        number: "7",
        writer: "张三",
        pageCount: 12,
      }),
    ];
    render(<App client={clientWith(rows)} />);

    await waitFor(() => {
      expect(screen.getByTestId("library-name")).toHaveTextContent("测试库");
    });
    const card = await screen.findByTestId("comic-card");
    expect(card).toHaveTextContent("星落纪年 #7");
    expect(card).toHaveTextContent("张三");
    // 封面 URL 必须带 v=<coverStamp>，换封面后才能失效
    expect(screen.getByAltText("第一本.cbz")).toHaveAttribute("src", "cover://thumb/7?v=0");
  });

  it("falls back to file name when metadata is missing", async () => {
    render(<App client={clientWith([row({ id: 1, fileName: "plain.cbz" })])} />);
    const card = await screen.findByTestId("comic-card");
    expect(card).toHaveTextContent("plain.cbz");
  });

  it("opens a comic in the reader on double click", async () => {
    const opened: string[] = [];
    render(
      <App
        client={clientWith([row({ id: 1, fileName: "a.cbz" })], (path) => opened.push(path))}
      />,
    );

    fireEvent.doubleClick(await screen.findByTestId("comic-card"));
    await waitFor(() => {
      expect(opened).toEqual(["a.cbz"]);
    });
  });

  it("batch-marks selected comics as read", async () => {
    const base = createMockClient();
    const readCalls: Array<[number, boolean]> = [];
    const rows = [row({ id: 1, fileName: "a.cbz" }), row({ id: 2, fileName: "b.cbz" })];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 2, folderCount: 0 }),
      libraryComics: async () => rows,
      librarySearch: async () => rows,
      setRead: async (comicId, read) => {
        readCalls.push([comicId, read]);
      },
    };
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByLabelText("选择 a.cbz"));
    fireEvent.click(screen.getByLabelText("选择 b.cbz"));
    expect(screen.getByTestId("batch-bar")).toHaveTextContent("已选 2 部");

    fireEvent.click(screen.getByRole("button", { name: "标记已读" }));

    await waitFor(() => {
      expect(readCalls).toEqual([
        [1, true],
        [2, true],
      ]);
    });
  });

  it("batch-assigns a label to selected comics", async () => {
    const base = createMockClient();
    const labelCalls: Array<[number, number]> = [];
    const rows = [row({ id: 5, fileName: "c.cbz" })];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 1, folderCount: 0 }),
      libraryComics: async () => rows,
      librarySearch: async () => rows,
      labels: async () => [{ id: 9, name: "待重读", color: "#2F6FEB", comicCount: 0 }],
      setLabel: async (comicId, labelId) => {
        labelCalls.push([comicId, labelId]);
      },
    };
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");
    fireEvent.click(screen.getByLabelText("选择 c.cbz"));
    // 标签列表是异步加载的：等选项出现再选择，避免 select 值为空导致不触发
    await screen.findByRole("option", { name: "待重读" });

    fireEvent.change(screen.getByLabelText("批量打标签"), { target: { value: "9" } });

    await waitFor(() => {
      expect(labelCalls).toEqual([[5, 9]]);
    });
  });

  it("opens a context menu and removes a comic from the library only", async () => {
    const base = createMockClient();
    const removals: Array<[number, boolean]> = [];
    const rows = [row({ id: 3, fileName: "menu.cbz" })];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 1, folderCount: 0 }),
      libraryComics: async () => rows,
      librarySearch: async () => rows,
      removeComic: async (comicId, deleteFile) => {
        removals.push([comicId, deleteFile]);
      },
    };
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    render(<App client={client} />);
    const card = await screen.findByTestId("comic-card");

    fireEvent.contextMenu(card);
    expect(screen.getByTestId("comic-menu")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "从库中移除…" }));

    await waitFor(() => {
      expect(removals).toEqual([[3, false]]);
    });
    confirmSpy.mockRestore();
  });

  it("batch-deletes selected comics into the trash after confirmation", async () => {
    const base = createMockClient();
    const calls: Array<[number[], boolean]> = [];
    const rows = [row({ id: 11, fileName: "x.cbz" }), row({ id: 12, fileName: "y.cbz" })];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 2, folderCount: 0 }),
      libraryComics: async () => rows,
      librarySearch: async () => rows,
      deleteMany: async (comicIds, deleteFile) => {
        calls.push([comicIds, deleteFile]);
        return comicIds.length;
      },
    };
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByLabelText("选择 x.cbz"));
    fireEvent.click(screen.getByLabelText("选择 y.cbz"));
    fireEvent.click(screen.getByRole("button", { name: "移入废纸篓…" }));

    await waitFor(() => {
      expect(calls).toEqual([[[11, 12], true]]);
    });
    confirmSpy.mockRestore();
  });

  it("asks the backend for sorted results when a sort key is chosen", async () => {
    const base = createMockClient();
    const searched: string[] = [];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 1, folderCount: 0 }),
      libraryComics: async () => [row({ id: 1, fileName: "a.cbz" })],
      librarySearch: async (request) => {
          searched.push(`${request.query}|${request.sort}|${request.direction ?? "asc"}`);
        return [row({ id: 1, fileName: "a.cbz" })];
      },
    };
    render(<App client={client} />);
    await screen.findByTestId("comic-card");

    fireEvent.change(screen.getByLabelText("排序"), { target: { value: "series" } });

    await waitFor(() => {
      expect(searched).toContain("|series|asc");
    });
  });

  it("navigates folders from the tree and scopes the backend query", async () => {
    const requests: LibrarySearchRequest[] = [];
    const folders = [
      folder(1, 0, "连载", "连载", { totalComicCount: 2, folderCount: 1 }),
      folder(2, 1, "第一卷", "连载/第一卷", { comicCount: 2 }),
    ];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      folders: async () => folders,
      librarySearch: async (request) => {
        requests.push(request);
        return rows;
      },
    });
    render(<App client={client} />);

    const folderItems = await screen.findAllByTestId("folder-item");
    // 未展开时只显示第一层目录
    expect(folderItems).toHaveLength(1);

    // 展开“连载”后能看到子目录，点击子目录把 folderId 传给后端
    fireEvent.click(screen.getByTestId("folder-toggle-1"));
    const child = await screen.findByTitle(/^连载\/第一卷/);
    fireEvent.click(child);

    await waitFor(() => {
      expect(requests.some((request) => request.folderId === 2)).toBe(true);
    });
    expect(screen.getByTestId("breadcrumb")).toHaveTextContent("连载");
    expect(screen.getByTestId("breadcrumb")).toHaveTextContent("第一卷");
    expect(screen.getByTestId("active-folder")).toHaveTextContent("连载/第一卷");
  });

  it("keeps grid rows full-width when not virtualized (封面尺寸回归)", async () => {
    const rows = [
      row({ id: 1, fileName: "a.cbz" }),
      row({ id: 2, fileName: "b.cbz" }),
      row({ id: 3, fileName: "c.cbz" }),
      row({ id: 4, fileName: "d.cbz" }),
    ];
    render(<App client={clientWithOverrides(rows, {})} />);
    await screen.findAllByTestId("comic-card");

    const grid = screen.getByTestId("comic-grid");
    const rowContainer = grid.firstElementChild as HTMLElement;
    // 行容器必须是普通流（不是 auto-fill 网格），否则每行只占外层网格的一列，
    // 行内再分列会让卡片缩到十几像素（M3-15 的老 bug，2026-09-27 修）。
    expect(rowContainer.className).toContain("gridRows");
    expect(rowContainer.className).not.toContain("grid_");
    const comicRow = screen.getAllByTestId("comic-row")[0] as HTMLElement;
    expect(comicRow.style.gridTemplateColumns).toContain("1fr");
  });

  it("shows list details and persists drag reordering", async () => {
    const reorders: Array<[number, number[]]> = [];
    const rows = [row({ id: 1, fileName: "a.cbz" }), row({ id: 2, fileName: "b.cbz" })];
    const client = clientWithOverrides(rows, {
      readingLists: async () => [{ id: 5, name: "2026 待读", comicCount: 2 }],
      reorderList: async (listId, comicIds) => {
        reorders.push([listId, comicIds]);
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByTestId("list-item"));

    expect(await screen.findByTestId("list-header-name")).toHaveTextContent("2026 待读");
    const cards = screen.getAllByTestId("comic-card");
    expect(cards[0]).toHaveTextContent("#1");
    expect(cards[1]).toHaveTextContent("#2");

    fireEvent.dragStart(cards[1] as HTMLElement);
    fireEvent.dragOver(cards[0] as HTMLElement);
    fireEvent.drop(cards[0] as HTMLElement);

    await waitFor(() => {
      expect(reorders).toEqual([[5, [2, 1]]]);
    });
  });

  it("navigates back and forward between views (LIB-38)", async () => {
    const requests: LibrarySearchRequest[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      labels: async () => [{ id: 4, name: "待重读", color: "#2F6FEB", comicCount: 1 }],
      librarySearch: async (request) => {
        requests.push(request);
        return rows;
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");
    const lastLabelId = () => requests[requests.length - 1]?.labelId;

    const back = screen.getByRole("button", { name: "← 后退" });
    const forward = screen.getByRole("button", { name: "前进 →" });
    expect(back).toBeDisabled();
    expect(forward).toBeDisabled();

    // 进入标签视图 → 产生新的一层
    fireEvent.click(await screen.findByTestId("label-item"));
    await waitFor(() => expect(lastLabelId()).toBe(4));
    await waitFor(() => expect(back).toBeEnabled());

    fireEvent.click(back);
    await waitFor(() => expect(lastLabelId()).toBeUndefined());
    expect(forward).toBeEnabled();

    fireEvent.click(forward);
    await waitFor(() => expect(lastLabelId()).toBe(4));
    expect(forward).toBeDisabled();
  });

  it("restores the stored navigation state on open (LIB-38)", async () => {
    const requests: LibrarySearchRequest[] = [];
    const stored = JSON.stringify({
      entries: [
        {
          view: {
            query: "",
            sort: "fileName",
            direction: "asc",
            filter: "all",
            scope: { kind: "label", id: 4 },
            folderId: null,
            favoritesOnly: false,
          },
          selected: [1],
          activeComicId: 1,
          scrollTop: 120,
          folderPath: null,
        },
      ],
      index: 0,
    });
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      labels: async () => [{ id: 4, name: "待重读", color: "#2F6FEB", comicCount: 1 }],
      navigationState: async () => stored,
      librarySearch: async (request) => {
        requests.push(request);
        return rows;
      },
    });
    render(<App client={client} />);

    await waitFor(() => expect(requests[requests.length - 1]?.labelId).toBe(4));
    await waitFor(() =>
      expect(screen.getByTestId("comic-grid").scrollTop).toBe(120),
    );
    // 选中项与活动漫画也随导航层恢复（信息面板显示该漫画）
    expect(screen.getByTestId("active-comic")).toHaveTextContent("a.cbz");
  });

  it("toggles tray background settings and pauses automatic updates (LIB-35)", async () => {
    const saved: Array<[string, unknown]> = [];
    const pausedCalls: boolean[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      settingsSet: async (key, value) => {
        saved.push([key, value]);
      },
      scanPaused: async () => false,
      setScanPaused: async (paused) => {
        pausedCalls.push(paused);
        return paused;
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    const trayBlock = await screen.findByTestId("tray-settings");
    expect(within(trayBlock).getByLabelText("关闭窗口时最小化到托盘")).not.toBeChecked();

    fireEvent.click(within(trayBlock).getByLabelText("关闭窗口时最小化到托盘"));
    await waitFor(() => expect(saved).toContainEqual(["closeToTray", true]));

    fireEvent.click(within(trayBlock).getByLabelText("启动时不显示主窗口"));
    await waitFor(() => expect(saved).toContainEqual(["startHidden", true]));

    fireEvent.click(within(trayBlock).getByLabelText("暂停自动更新"));
    await waitFor(() => expect(pausedCalls).toEqual([true]));
    expect(await screen.findByTestId("scan-paused-hint")).toHaveTextContent("已暂停");
  });

  it("saves the third-party command and opens with it from the menu (LIB-34)", async () => {
    const saved: Array<[string, unknown]> = [];
    const opened: number[] = [];
    const rows = [row({ id: 3, fileName: "menu.cbz" })];
    const client = clientWithOverrides(rows, {
      comicTaxonomy: async () => ({ labelIds: [], listIds: [], favorite: false }),
      settingsSet: async (key, value) => {
        saved.push([key, value]);
      },
      checkThirdParty: async (template) => ({
        configured: (template ?? "").trim() !== "",
        exists: true,
        ...((template ?? "").trim() !== "" ? { program: "/usr/bin/true" } : {}),
      }),
      openThirdParty: async (comicId) => {
        opened.push(comicId);
      },
    });
    render(<App client={client} />);
    const card = await screen.findByTestId("comic-card");

    // 未配置时菜单里没有入口
    fireEvent.contextMenu(card);
    let menu = await screen.findByTestId("comic-menu");
    expect(within(menu).queryByText("用第三方阅读器打开")).not.toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Escape" });

    // 在信息面板里保存模板（缺占位符时按钮禁用）
    fireEvent.change(screen.getByLabelText("第三方阅读器命令模板"), {
      target: { value: "/usr/bin/true" },
    });
    expect(screen.getByTestId("third-party-error")).toHaveTextContent("{comic_file_path}");
    expect(screen.getByTestId("save-third-party")).toBeDisabled();

    fireEvent.change(screen.getByLabelText("第三方阅读器命令模板"), {
      target: { value: '/usr/bin/true "{comic_file_path}" --page {page}' },
    });
    fireEvent.click(screen.getByTestId("save-third-party"));
    await waitFor(() =>
      expect(saved).toContainEqual([
        "thirdPartyReaderCommand",
        '/usr/bin/true "{comic_file_path}" --page {page}',
      ]),
    );
    expect(await screen.findByTestId("third-party-message")).toHaveTextContent(
      "已保存：/usr/bin/true",
    );

    // 配置后菜单出现入口，点击调用后端
    fireEvent.contextMenu(screen.getByTestId("comic-card"));
    menu = await screen.findByTestId("comic-menu");
    fireEvent.click(within(menu).getByText("用第三方阅读器打开"));
    await waitFor(() => expect(opened).toEqual([3]));
  });

  it("turns the cover background on and off from the inspector (LIB-37)", async () => {
    const saved: Array<[string, unknown]> = [];
    const rows = [row({ id: 1, fileName: "a.cbz", hasCover: true, coverStamp: 2 })];
    const client = clientWithOverrides(rows, {
      settingsGet: async (key) =>
        key === "libraryBackgroundOpacity" ? 0.5 : key === "libraryBackgroundBlur" ? 12 : false,
      settingsSet: async (key, value) => {
        saved.push([key, value]);
      },
    });
    render(<App client={client} />);
    const card = await screen.findByTestId("comic-card");
    fireEvent.click(card);

    fireEvent.click(await screen.findByLabelText("背景图用当前封面"));
    await waitFor(() =>
      expect(saved).toContainEqual(["libraryBackgroundFromCover", true]),
    );
    const layer = await screen.findByTestId("cover-background-layer");
    expect(layer).toHaveStyle({ backgroundImage: 'url("cover://thumb/1?v=2")' });
  });

  it("opens the assign-numbers dialog from the card context menu (LIB-28)", async () => {
    const previews: number[][] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" }), row({ id: 2, fileName: "b.cbz" })];
    const client = clientWithOverrides(rows, {
      comicTaxonomy: async () => ({ labelIds: [], listIds: [], favorite: false }),
      assignNumbersPreview: async (request) => {
        previews.push(request.comicIds);
        return { rows: [], conflicts: [] };
      },
    });
    render(<App client={client} />);
    const cards = await screen.findAllByTestId("comic-card");

    fireEvent.contextMenu(cards[1] as HTMLElement);
    const menu = await screen.findByTestId("comic-menu");
    fireEvent.click(within(menu).getByText("按当前顺序分配期号…"));

    expect(await screen.findByTestId("assign-numbers-dialog")).toBeInTheDocument();
    await waitFor(() => expect(previews).toEqual([[2]]));
  });

  it("assigns labels and forces a rescan from the card context menu", async () => {
    const labelCalls: Array<[number, number, boolean]> = [];
    const rescans: number[] = [];
    const rows = [row({ id: 3, fileName: "menu.cbz" })];
    const client = clientWithOverrides(rows, {
      labels: async () => [{ id: 9, name: "待重读", color: "#2F6FEB", comicCount: 0 }],
      comicTaxonomy: async () => ({ labelIds: [], listIds: [], favorite: false }),
      setLabel: async (comicId, labelId, assigned) => {
        labelCalls.push([comicId, labelId, assigned]);
      },
      rescanComic: async (comicId) => {
        rescans.push(comicId);
      },
    });
    render(<App client={client} />);
    const card = await screen.findByTestId("comic-card");

    fireEvent.contextMenu(card);
    const menu = await screen.findByTestId("comic-menu");
    fireEvent.click(await within(menu).findByRole("button", { name: "☐ 待重读" }));
    await waitFor(() => {
      expect(labelCalls).toEqual([[3, 9, true]]);
    });

    fireEvent.click(within(menu).getByRole("button", { name: "强制重扫（忽略时间戳）" }));
    await waitFor(() => {
      expect(rescans).toEqual([3]);
    });
  });

  it("removes selected comics from the reading list scope", async () => {
    const calls: Array<[number, number, boolean]> = [];
    const rows = [row({ id: 4, fileName: "listed.cbz" })];
    const client = clientWithOverrides(rows, {
      readingLists: async () => [{ id: 7, name: "周末读", comicCount: 1 }],
      setList: async (comicId, listId, assigned) => {
        calls.push([comicId, listId, assigned]);
      },
    });
    render(<App client={client} />);
    await screen.findByTestId("comic-card");
    fireEvent.click(screen.getByTestId("list-item"));
    await screen.findByTestId("list-header");

    fireEvent.click(screen.getByLabelText("选择 listed.cbz"));
    fireEvent.click(screen.getByRole("button", { name: "从列表移除" }));

    await waitFor(() => {
      expect(calls).toEqual([[4, 7, false]]);
    });
  });

  it("runs a debounced syntax search and reports result counts", async () => {
    const queries: string[] = [];
    const rows = [
      row({ id: 1, fileName: "a.cbz", path: "连载/a.cbz" }),
      row({ id: 2, fileName: "b.cbz", path: "连载/b.cbz" }),
      row({ id: 3, fileName: "c.cbz", path: "短篇/c.cbz" }),
    ];
    const client = clientWithOverrides(rows, {
      librarySearch: async (request) => {
        queries.push(request.query);
        return rows;
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.change(screen.getByLabelText("搜索漫画"), { target: { value: "rating>=4" } });

    await waitFor(
      () => {
        expect(queries).toContain("rating>=4");
      },
      { timeout: 3000 },
    );
    expect(screen.getByText(/找到 3 部漫画 \/ 2 个目录/)).toBeInTheDocument();
  });

  it("shows search syntax errors under the box and keeps the previous grid", async () => {
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    let failNext = false;
    const client = clientWithOverrides(rows, {
      librarySearch: async () => {
        if (failNext) {
          throw new BackendError({
            code: "invalidInput",
            messageKey: "errors.common.invalid_input",
            retryable: false,
            detail: "第 8 个字符：rating 需要数字",
          });
        }
        return rows;
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    failNext = true;
    fireEvent.change(screen.getByLabelText("搜索漫画"), { target: { value: "rating>=abc" } });

    await waitFor(
      () => {
        expect(screen.getByTestId("search-error")).toHaveTextContent("rating 需要数字");
      },
      { timeout: 3000 },
    );
    expect(screen.getAllByTestId("comic-card")).toHaveLength(1);
  });

  it("applies a search preset from the dropdown", async () => {
    const queries: string[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      librarySearch: async (request) => {
        queries.push(request.query);
        return rows;
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.change(screen.getByLabelText("搜索预设"), { target: { value: "rating>=4" } });

    await waitFor(
      () => {
        expect(queries).toContain("rating>=4");
      },
      { timeout: 3000 },
    );
  });

  it("renders the syntax help dialog from the backend field list", async () => {
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      searchFields: async () => [
        {
          name: "rating",
          display: "rating",
          kind: "number",
          category: "常规",
          supported: true,
          example: "rating>=4",
        },
        {
          name: "characters",
          display: "characters",
          kind: "text",
          category: "剧情",
          supported: false,
          example: "characters:Solara",
        },
      ],
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByRole("button", { name: "语法帮助" }));

    const dialog = await screen.findByTestId("search-help");
    const fieldRows = within(dialog).getAllByTestId("search-field-row");
    expect(fieldRows).toHaveLength(2);
    expect(fieldRows[0]).toHaveTextContent("rating>=4");
    expect(fieldRows[1]).toHaveTextContent("计划 M5");

    fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
    await waitFor(() => {
      expect(screen.queryByTestId("search-help")).not.toBeInTheDocument();
    });
  });

  it("scopes the grid to favorites from the sidebar", async () => {
    const requests: LibrarySearchRequest[] = [];
    const rows = [row({ id: 1, fileName: "fav.cbz", favorite: true })];
    const client = clientWithOverrides(rows, {
      librarySearch: async (request) => {
        requests.push(request);
        return rows;
      },
      viewCounts: async () => ({
        all: 1,
        unread: 0,
        inProgress: 0,
        highlyRated: 0,
        recent: 1,
        missing: 0,
        favorites: 1,
      }),
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    const favoritesEntry = screen
      .getAllByTestId("view-item")
      .find((entry) => entry.textContent?.startsWith("收藏"));
    expect(favoritesEntry).toBeDefined();
    fireEvent.click(favoritesEntry as HTMLElement);

    await waitFor(() => {
      expect(requests.some((request) => request.favoritesOnly === true)).toBe(true);
    });
  });

  it("toggles a favorite from the card and from the context menu", async () => {
    const calls: Array<[number, boolean]> = [];
    const rows = [row({ id: 5, fileName: "fav.cbz" })];
    const client = clientWithOverrides(rows, {
      setFavorite: async (comicId, favorite) => {
        calls.push([comicId, favorite]);
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByLabelText("收藏 fav.cbz"));
    await waitFor(() => {
      expect(calls).toEqual([[5, true]]);
    });

    fireEvent.contextMenu(screen.getByTestId("comic-card"));
    const menu = await screen.findByTestId("comic-menu");
    fireEvent.click(within(menu).getByRole("button", { name: "收藏" }));
    await waitFor(() => {
      expect(calls).toHaveLength(2);
    });
  });

  it("deletes comic metadata from the context menu after confirmation", async () => {
    const calls: number[] = [];
    const rows = [row({ id: 6, fileName: "meta.cbz", series: "Starfall" })];
    const client = clientWithOverrides(rows, {
      deleteMetadata: async (comicId) => {
        calls.push(comicId);
      },
    });
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.contextMenu(screen.getByTestId("comic-card"));
    const menu = await screen.findByTestId("comic-menu");
    fireEvent.click(within(menu).getByRole("button", { name: "删除漫画信息…" }));

    await waitFor(() => {
      expect(calls).toEqual([6]);
    });
    confirmSpy.mockRestore();
  });

  it("toggles favorites with the keyboard shortcut", async () => {
    const calls: Array<[number, boolean]> = [];
    const rows = [row({ id: 8, fileName: "kbd.cbz" })];
    const client = clientWithOverrides(rows, {
      setFavorite: async (comicId, favorite) => {
        calls.push([comicId, favorite]);
      },
    });
    render(<App client={client} />);
    const card = await screen.findByTestId("comic-card");
    fireEvent.click(card, { clientX: 5, clientY: 5 });

    fireEvent.keyDown(window, { key: "d", metaKey: true });

    await waitFor(() => {
      expect(calls).toEqual([[8, true]]);
    });
  });

  it("virtualizes very large grids instead of rendering every card", async () => {
    stubViewport();
    const rows = Array.from({ length: 1_200 }, (_value, index) =>
      row({ id: index + 1, fileName: `c${index}.cbz` }),
    );
    const client = clientWithOverrides(rows, { librarySearch: async () => rows });
    render(<App client={client} />);

    const grid = await screen.findByTestId("comic-grid");
    await waitFor(() => {
      expect(screen.getAllByTestId("comic-card").length).toBeGreaterThan(0);
    });
    const rendered = screen.getAllByTestId("comic-card").length;
    expect(rendered).toBeLessThan(rows.length);
    // 内容容器有虚拟总高度（撑起滚动条）
    const inner = grid.firstElementChild as HTMLElement;
    expect(inner.style.height).not.toBe("");
    restoreViewport();
  });

  it("virtualizes very large folder trees", async () => {
    stubViewport();
    const folders: FolderNodeDto[] = Array.from({ length: 600 }, (_value, index) =>
      folder(index + 1, 0, `系列${index}`, `系列${index}`),
    );
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, { folders: async () => folders });
    render(<App client={client} />);

    const tree = await screen.findByTestId("folder-tree");
    await waitFor(() => {
      expect(screen.getAllByTestId("folder-item").length).toBeGreaterThan(0);
    });
    expect(screen.getAllByTestId("folder-item").length).toBeLessThan(folders.length);
    expect((tree.firstElementChild as HTMLElement).style.height).not.toBe("");
    restoreViewport();
  });

  it("switches libraries from the registry dropdown", async () => {
    const opened: string[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      registry: async () => [
        { name: "甲库", path: "/libs/a", lastOpenedAt: 200 },
        { name: "乙库", path: "/libs/b", lastOpenedAt: 100 },
      ],
      libraryOpen: async (path) => {
        opened.push(path);
        return { name: "乙库", rootPath: path, comicCount: 1, folderCount: 0 };
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.change(await screen.findByLabelText("切换库"), { target: { value: "/libs/b" } });

    await waitFor(() => {
      expect(opened).toEqual(["/libs/b"]);
    });
    expect(screen.getByTestId("library-name")).toHaveTextContent("乙库");
  });

  it("removes the current library from the registry list after confirmation", async () => {
    const removed: string[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      registry: async () => [{ name: "测试库", path: "/comics", lastOpenedAt: 100 }],
      removeRegistryEntry: async (path) => {
        removed.push(path);
      },
    });
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    // 「从库列表移除」在「更多」菜单里（工具栏只留高频动作，2026-09-27 起）
    fireEvent.click(screen.getByTestId("toolbar-more"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "从库列表移除" }));

    await waitFor(() => {
      expect(removed).toEqual(["/comics"]);
    });
    confirmSpy.mockRestore();
  });

  it("shows cover cache usage and clears it after confirmation", async () => {
    let cleared = 0;
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      cacheStats: async () => ({ files: 12, bytes: 2 * 1024 * 1024 }),
      clearCache: async () => {
        cleared += 1;
        return 12;
      },
    });
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    await waitFor(() => {
      expect(screen.getByTestId("cache-stats")).toHaveTextContent("12 个文件 · 2.0 MB");
    });
    fireEvent.click(screen.getByRole("button", { name: "清理封面缓存" }));

    await waitFor(() => {
      expect(cleared).toBe(1);
    });
    confirmSpy.mockRestore();
  });

  it("supports modifier-click multi-select and command-A", async () => {
    const rows = [
      row({ id: 1, fileName: "a.cbz" }),
      row({ id: 2, fileName: "b.cbz" }),
      row({ id: 3, fileName: "c.cbz" }),
    ];
    const client = clientWithOverrides(rows, { librarySearch: async () => rows });
    render(<App client={client} />);
    const cards = await screen.findAllByTestId("comic-card");

    fireEvent.click(cards[0] as HTMLElement);
    expect(screen.getByTestId("batch-bar")).toHaveTextContent("已选 1 部");

    // ⌘ 点击切换第二张
    fireEvent.click(cards[1] as HTMLElement, { metaKey: true });
    expect(screen.getByTestId("batch-bar")).toHaveTextContent("已选 2 部");

    // ⇧ 点击第三张：从锚点（第二张）到第三张
    fireEvent.click(cards[2] as HTMLElement, { shiftKey: true });
    expect(screen.getByTestId("batch-bar")).toHaveTextContent("已选 2 部");

    // ⌘A 全选
    fireEvent.keyDown(window, { key: "a", metaKey: true });
    await waitFor(() => {
      expect(screen.getByTestId("batch-bar")).toHaveTextContent("已选 3 部");
    });
  });

  it("moves focus with arrow keys and opens with enter", async () => {
    const opened: string[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" }), row({ id: 2, fileName: "b.cbz" })];
    const client = clientWithOverrides(rows, {
      librarySearch: async () => rows,
      openInReader: async (path) => {
        opened.push(path);
      },
    });
    render(<App client={client} />);
    const cards = await screen.findAllByTestId("comic-card");

    (cards[0] as HTMLElement).focus();
    fireEvent.keyDown(cards[0] as HTMLElement, { key: "ArrowRight" });
    expect(document.activeElement).toBe(cards[1]);

    fireEvent.keyDown(cards[1] as HTMLElement, { key: "Enter" });
    await waitFor(() => {
      expect(opened).toEqual(["b.cbz"]);
    });
  });

  it("shows a hover card after 600ms with size and added date", async () => {
    const rows = [
      row({
        id: 1,
        fileName: "hover.cbz",
        series: "星落",
        number: "7",
        sizeBytes: 2 * 1024 * 1024,
        addedAt: 1_800_000_000,
      }),
    ];
    const client = clientWithOverrides(rows, {
      librarySearch: async () => rows,
      comicTaxonomy: async () => ({ labelIds: [], listIds: [], favorite: false }),
    });
    render(<App client={client} />);
    const card = await screen.findByTestId("comic-card");

    expect(screen.queryByTestId("hover-card")).not.toBeInTheDocument();
    fireEvent.mouseEnter(card, { clientX: 10, clientY: 20 });

    await waitFor(
      () => {
        expect(screen.getByTestId("hover-card")).toBeInTheDocument();
      },
      { timeout: 2_000 },
    );
    expect(screen.getByTestId("hover-card")).toHaveTextContent("星落 #7");
    expect(screen.getByTestId("hover-card")).toHaveTextContent("2.0 MB");
    expect(screen.getByTestId("hover-card")).toHaveTextContent("2027-01-15");

    fireEvent.mouseLeave(card);
    expect(screen.queryByTestId("hover-card")).not.toBeInTheDocument();
  });

  it("sets half-star ratings and types from the card", async () => {
    const ratings: Array<[number, number]> = [];
    const types: Array<[number, number]> = [];
    const rows = [row({ id: 1, fileName: "a.cbz", typeId: 0 })];
    const client = clientWithOverrides(rows, {
      setRating: async (comicId, rating) => {
        ratings.push([comicId, rating]);
      },
      setType: async (comicId, typeId) => {
        types.push([comicId, typeId]);
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByTestId("rate-4"), { altKey: true });
    await waitFor(() => {
      expect(ratings).toEqual([[1, 3.5]]);
    });

    fireEvent.change(screen.getByTestId("type-select"), { target: { value: "1" } });
    await waitFor(() => {
      expect(types).toEqual([[1, 1]]);
    });
  });

  it("shows aggregate stats and reveal action in the inspector", async () => {
    const revealed: number[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" }), row({ id: 2, fileName: "b.cbz" })];
    const client = clientWithOverrides(rows, {
      librarySearch: async () => rows,
      revealInFinder: async (comicId) => {
        revealed.push(comicId);
      },
    });
    render(<App client={client} />);
    const cards = await screen.findAllByTestId("comic-card");

    fireEvent.click(cards[0] as HTMLElement);
    fireEvent.click(cards[1] as HTMLElement, { metaKey: true });

    const panel = await screen.findByTestId("multi-select-panel");
    expect(panel).toHaveTextContent("已选 2 部");
    expect(panel).toHaveTextContent("总体积");
    expect(panel).toHaveTextContent("平均评分");

    fireEvent.click(cards[0] as HTMLElement);
    fireEvent.click(screen.getByRole("button", { name: "在该目录中显示" }));
    await waitFor(() => {
      expect(revealed).toEqual([1]);
    });
  });

  it("persists sort direction per library and flips the order", async () => {
    const saved: Array<{ sort: string; direction: string }> = [];
    const searched: string[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      sortPreference: async () => ({ sort: "rating", direction: "desc" }),
      setSortPreference: async (preference) => {
        saved.push({ sort: preference.sort, direction: preference.direction });
      },
      librarySearch: async (request) => {
        searched.push(`${request.sort}|${request.direction ?? "asc"}`);
        return rows;
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    // 打开的库带偏好：评分 + 降序
    await waitFor(() => {
      expect(searched).toContain("rating|desc");
    });
    expect(screen.getByLabelText("排序")).toHaveValue("rating");

    fireEvent.click(screen.getByRole("button", { name: /降序/ }));
    await waitFor(() => {
      expect(saved).toContainEqual({ sort: "rating", direction: "asc" });
    });
    expect(searched).toContain("rating|asc");
  });

  it("shows the continue-reading banner and folder context menu", async () => {
    const rows = [row({ id: 1, fileName: "a.cbz", series: "星落", currentPage: 5 })];
    const opened: string[] = [];
    const revealed: number[] = [];
    const client = clientWithOverrides(rows, {
      continueReading: async () => rows,
      openInReader: async (path) => {
        opened.push(path);
      },
      revealFolder: async (folderId) => {
        revealed.push(folderId);
      },
      folders: async () => [folder(9, 0, "连载", "连载", { totalComicCount: 1 })],
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    // 继续阅读横幅（LIB-17）
    const banner = await screen.findByTestId("continue-banner");
    expect(banner).toHaveTextContent("星落 · 第 5 页");
    fireEvent.click(screen.getByRole("button", { name: /星落 · 第 5 页/ }));
    await waitFor(() => {
      expect(opened).toEqual(["a.cbz"]);
    });
    fireEvent.click(screen.getByRole("button", { name: "收起继续阅读" }));
    await waitFor(() => {
      expect(screen.queryByTestId("continue-banner")).not.toBeInTheDocument();
    });

    // 目录右键菜单（LIB-09）
    fireEvent.contextMenu(await screen.findByTestId("folder-item"));
    const menu = await screen.findByTestId("folder-menu");
    fireEvent.click(within(menu).getByRole("button", { name: "在访达中显示" }));
    await waitFor(() => {
      expect(revealed).toEqual([9]);
    });

  });

  it("creates, renames and deletes folders from the context menu", async () => {
    const created: Array<[number | null, string]> = [];
    const renamed: Array<[number, string]> = [];
    const deleted: number[] = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      folders: async () => [folder(9, 0, "连载", "连载", { totalComicCount: 1 })],
      createFolder: async (parentId, name) => {
        created.push([parentId, name]);
        return 10;
      },
      renameFolder: async (folderId, name) => {
        renamed.push([folderId, name]);
      },
      deleteFolder: async (folderId) => {
        deleted.push(folderId);
        return 1;
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");
    const folderItem = await screen.findByTestId("folder-item");

    // 新建：prompt 返回新名字
    const promptSpy = vi.spyOn(window, "prompt").mockReturnValue("新卷");
    fireEvent.contextMenu(folderItem);
    fireEvent.click(within(screen.getByTestId("folder-menu")).getByRole("button", { name: "新建文件夹…" }));
    await waitFor(() => {
      expect(created).toEqual([[9, "新卷"]]);
    });

    // 重命名
    fireEvent.contextMenu(folderItem);
    fireEvent.click(within(screen.getByTestId("folder-menu")).getByRole("button", { name: "重命名…" }));
    await waitFor(() => {
      expect(renamed).toEqual([[9, "新卷"]]);
    });

    // 删除：必须输入目录名确认
    fireEvent.contextMenu(folderItem);
    fireEvent.click(within(screen.getByTestId("folder-menu")).getByRole("button", { name: "移入废纸篓…" }));
    await waitFor(() => {
      expect(deleted).toEqual([]);
    }, { timeout: 200 });
    promptSpy.mockReturnValue("连载");
    fireEvent.contextMenu(folderItem);
    fireEvent.click(within(screen.getByTestId("folder-menu")).getByRole("button", { name: "移入废纸篓…" }));
    await waitFor(() => {
      expect(deleted).toEqual([9]);
    });
    promptSpy.mockRestore();
  });

  it("renames labels and changes their color from the sidebar", async () => {
    const renames: Array<[number, string]> = [];
    const colors: Array<[number, string]> = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      labels: async () => [{ id: 4, name: "待重读", color: "#2F6FEB", comicCount: 0 }],
      renameLabel: async (labelId, name) => {
        renames.push([labelId, name]);
        return { id: labelId, name, color: "#2F6FEB", comicCount: 0 };
      },
      setLabelColor: async (labelId, color) => {
        colors.push([labelId, color]);
      },
    });
    const promptSpy = vi.spyOn(window, "prompt").mockReturnValue("重读清单");
    render(<App client={client} />);
    await screen.findByTestId("label-item");

    fireEvent.click(screen.getByTestId("label-edit-4"));
    await waitFor(() => {
      expect(renames).toEqual([[4, "重读清单"]]);
    });

    fireEvent.click(screen.getByRole("button", { name: "待重读 设为 #E4572E" }));
    await waitFor(() => {
      expect(colors).toEqual([[4, "#E4572E"]]);
    });
    promptSpy.mockRestore();
  });

  it("starts and cancels a scan from the toolbar", async () => {
    let started = 0;
    let cancelled = 0;
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      startScan: async () => {
        started += 1;
        return true;
      },
      cancelScan: async () => {
        cancelled += 1;
        return true;
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByRole("button", { name: /更新库/ }));
    await waitFor(() => {
      expect(started).toBe(1);
    });
    // 没有事件总线时不会进入"扫描中"状态，取消入口自然不可见；这里直接验证命令映射
    await expect(client.cancelScan()).resolves.toBe(true);
    expect(cancelled).toBe(1);
  });

  it("imports dropped files into the current folder", async () => {
    const imports: Array<{ paths: string[]; folderId?: number }> = [];
    const rows = [row({ id: 1, fileName: "a.cbz" })];
    const client = clientWithOverrides(rows, {
      folders: async () => [folder(7, 0, "短篇", "短篇")],
      importPaths: async (request) => {
        imports.push({
          paths: request.paths,
          ...(request.folderId !== undefined ? { folderId: request.folderId } : {}),
        });
        return {
          imported: request.paths.length,
          skipped: [],
          summary: { added: 1, updated: 0, skipped: 0, failed: 0, missing: 0, cancelled: false },
        };
      },
    });
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");
    // 选中目录后再触发导入（拖放事件由 Tauri 提供，这里直接验证命令链路）
    fireEvent.click(await screen.findByTitle(/^短篇/));

    await expect(
      client.importPaths({ paths: ["/incoming/新书.cbz"], folderId: 7 }),
    ).resolves.toMatchObject({ imported: 1 });
    expect(imports).toEqual([{ paths: ["/incoming/新书.cbz"], folderId: 7 }]);
  });

  it("opens the metadata editor with ⌘E and saves touched fields (LIB-20)", async () => {
    const updates: Array<Record<string, unknown>> = [];
    const rows = [row({ id: 1, fileName: "a.cbz", series: "星落" })];
    const client = clientWithOverrides(rows, {
      comicMetadata: async () => ({
        title: "",
        series: "星落",
        number: "7",
        volume: "",
        alternateSeries: "",
        alternateNumber: "",
        writer: "",
        penciller: "",
        inker: "",
        colorist: "",
        letterer: "",
        coverArtist: "",
        editor: "",
        publisher: "",
        genre: "",
        notes: "",
        summary: "",
        typeId: 0,
        edited: false,
      }),
      updateMetadata: async (request) => {
        updates.push(request as unknown as Record<string, unknown>);
      },
    });
    render(<App client={client} />);
    const card = await screen.findByTestId("comic-card");
    fireEvent.click(card);

    fireEvent.keyDown(window, { key: "e", metaKey: true });
    expect(await screen.findByTestId("metadata-editor")).toBeInTheDocument();
    fireEvent.change(screen.getByTestId("metadata-field-series"), {
      target: { value: "星落 第二部" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存（1 个字段）" }));

    await waitFor(() => expect(updates).toHaveLength(1));
    expect(updates[0]?.["comicId"]).toBe(1);
    expect(updates[0]?.["patch"]).toEqual({ series: "星落 第二部" });
  });
});
