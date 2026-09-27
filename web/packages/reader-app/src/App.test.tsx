import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createMockClient, type IpcClient } from "@comic-suite/ipc";
import { I18nProvider, createI18n } from "@comic-suite/ui";

import { App } from "./App";
import readerZh from "../locales/zh-CN/reader.json";

// pdf.js 在 jsdom 里无法真正取字节：用假文档替换，验证 PDF 页数/翻页链路
vi.mock("pdfjs-dist", () => {
  const document = {
    numPages: 3,
    getPage: async () => ({
      getViewport: ({ scale }: { scale: number }) => ({
        width: 600 * scale,
        height: 800 * scale,
      }),
      render: () => ({ promise: Promise.resolve(), cancel: () => undefined }),
    }),
    destroy: async () => undefined,
  };
  return {
    GlobalWorkerOptions: { workerSrc: "" },
    getDocument: () => ({ promise: Promise.resolve(document) }),
  };
});

beforeEach(() => {
  const context = {
    setTransform: () => undefined,
    clearRect: () => undefined,
    drawImage: () => undefined,
  } as unknown as CanvasRenderingContext2D;
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context);
});

async function openFixture(): Promise<void> {
  const input = screen.getByLabelText("漫画路径");
  fireEvent.change(input, { target: { value: "/comics/book.cbz" } });
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => {
    expect(screen.getByTestId("spread-label")).toHaveTextContent("第 1 页");
  });
}

describe("Reader App", () => {
  it("opens a comic and shows the first spread of the default double-page layout", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    const image = screen.getByTestId("page-image");
    expect(image.getAttribute("src")).toContain("comic://page/");
    expect(screen.getByTestId("status-message")).toHaveTextContent("已打开《book.cbz》");
  });

  it("全屏失败只给提示，不把漫画顶掉（2026-09-27 回归）", async () => {
    // jsdom 里既没有 Tauri 窗口 API，也没有 Web Fullscreen API → 一定会走到失败分支
    // 提示文案走 i18n，所以这条用例要装上 Provider
    const i18n = createI18n({
      language: "zh-CN",
      resources: { "zh-CN": { reader: readerZh }, en: {} },
    });
    render(
      <I18nProvider i18n={i18n}>
        <App client={createMockClient({ pageCount: 6 })} />
      </I18nProvider>,
    );
    await openFixture();
    expect(screen.getByTestId("page-image")).toBeInTheDocument();

    // 按钮的可见文案可能带快捷键后缀（如「全屏 F11」），用正则匹配
    fireEvent.click(screen.getByRole("button", { name: /全屏/ }));

    expect(await screen.findByTestId("reader-error")).toHaveTextContent("全屏不可用");
    // 关键：阅读区还在（早前错误分支会把 page-image 整个换掉）
    expect(screen.getByTestId("page-image")).toBeInTheDocument();
  });

  it("交付尺寸按显示框 1:1 计算，且视口变化防抖（2026-09-27 清晰度/卡顿回归）", async () => {
    // 1) w/h 必须等于 <img> 的实际显示框（视口 − 24px 留白）：
    //    交付图比显示框大时 WebKit 会二次重采样，网点与细线发虚（实测边缘能量低 40%）。
    // 2) ResizeObserver 在拖动窗口/全屏动画期间每帧回调：防抖 120ms，只按稳定后的尺寸提交。
    // jsdom 的 dpr=1。
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();
    const viewport = screen.getByTestId("reader-viewport");
    const box = { width: 1280, height: 700 };
    viewport.getBoundingClientRect = () =>
      ({
        x: 0,
        y: 0,
        top: 0,
        left: 0,
        right: box.width,
        bottom: box.height,
        width: box.width,
        height: box.height,
        toJSON: () => ({}),
      }) as DOMRect;

    const srcOf = () => screen.getByTestId("page-image").getAttribute("src") ?? "";
    fireEvent(window, new Event("resize"));
    await waitFor(() => expect(srcOf()).toContain("w=1256&h=676"));
    const settled = srcOf();

    // 只有 2px 的变化同样会走一次新尺寸（1:1 交付优先于缓存命中率），但不卡 UI
    box.height = 702;
    fireEvent(window, new Event("resize"));
    await waitFor(() => expect(srcOf()).toContain("w=1256&h=678"));
    expect(srcOf()).not.toBe(settled);

    // 防抖：全屏动画式的连续变化（900 → 750）只按最后一个尺寸提交，
    // 中间的 900 不应出现（否则每次动画都要重渲染一轮）
    box.height = 900;
    fireEvent(window, new Event("resize"));
    box.height = 750;
    fireEvent(window, new Event("resize"));
    await waitFor(() => expect(srcOf()).toContain("h=726"));
    expect(srcOf()).not.toContain("h=876");

    // 尺寸稳定后（750 → 1024）才换 URL
    box.height = 1024;
    fireEvent(window, new Event("resize"));
    await waitFor(() => expect(srcOf()).toContain("h=1000"));
  });

  it("turns to the next spread with the right arrow key", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(
      () => {
        expect(screen.getByTestId("spread-label")).toHaveTextContent("第 2–3 页");
      },
      { timeout: 3000 },
    );
    expect(screen.getByTestId("page-image").getAttribute("src")).toContain("comic://spread/");

    fireEvent.keyDown(window, { key: "ArrowLeft" });
    await waitFor(() => {
      expect(screen.getByTestId("spread-label")).toHaveTextContent("第 1 页");
    });
  });

  it("快速翻页时不排队预取，停手后才补预取（2026-09-27 跟不上的翻页回归）", async () => {
    // 预取和当前屏抢同一个渲染线程池：连翻时每翻一屏就排 2 个 500 ms 的预取，
    // 当前屏反而排在后面（实测日志里每屏要等 500–690 ms）。
    const created: string[] = [];
    class FakeImage {
      set src(value: string) {
        created.push(value);
      }
    }
    vi.stubGlobal("Image", FakeImage);
    try {
      render(<App client={createMockClient({ pageCount: 20 })} />);
      await openFixture();
      created.length = 0;
      // 连续翻 3 屏，间隔远小于预取延迟（300 ms）
      for (let i = 0; i < 3; i += 1) {
        fireEvent.keyDown(window, { key: "ArrowRight" });
        await waitFor(() => expect(screen.getByTestId("page-image")).toBeInTheDocument());
        // jsdom 不会真的加载图片：手动派发 load，模拟当前屏已渲染完成
        fireEvent.load(screen.getByTestId("page-image"));
      }
      expect(created).toEqual([]);
      // 停手后补预取
      await waitFor(() => expect(created.length).toBeGreaterThan(0), { timeout: 2000 });
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("persists progress after turning a page", async () => {
    const base = createMockClient({ pageCount: 6 });
    const progress: number[] = [];
    const client: IpcClient = {
      ...base,
      setProgress: async (sessionId, page, read) => {
        progress.push(page);
        return base.setProgress(sessionId, page, read);
      },
    };
    render(<App client={client} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "ArrowRight" });

    await waitFor(
      () => {
        expect(progress).toContain(2);
      },
      { timeout: 2500 },
    );
  });

  it("toggles between double and single page", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    // 版式改成了下拉（2026-09-27 UI 整理）
    fireEvent.change(screen.getByLabelText("版式"), { target: { value: "double" } });
    await waitFor(() => {
      expect(screen.getByTestId("page-image").getAttribute("src")).toContain("comic://page/");
    });
    expect(screen.getByLabelText("版式")).toHaveValue("double");
  });

  it("sets a bookmark with the 1 key", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "1" });
    await waitFor(() => {
      expect(screen.getByTestId("status-message")).toHaveTextContent("已设置书签 1");
    });
  });

  it("reports open failures without crashing", async () => {
    const base = createMockClient();
    const client: IpcClient = {
      ...base,
      openComic: async () => {
        throw new Error("文件不存在");
      },
    };
    render(<App client={client} />);

    const input = screen.getByLabelText("漫画路径");
    fireEvent.change(input, { target: { value: "/comics/missing.cbz" } });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() => {
      expect(screen.getByTestId("reader-error")).toHaveTextContent("文件不存在");
    });
  });

  it("explains that the file dialog is desktop-only in browser mode", async () => {
    render(<App client={createMockClient()} />);
    fireEvent.click(screen.getByRole("button", { name: "选择文件…" }));
    await waitFor(() => {
      expect(screen.getByTestId("reader-error")).toHaveTextContent("仅在桌面应用中可用");
    });
  });

  it("opens the range export dialog with the current page as the default range", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(
      () => {
        expect(screen.getByTestId("spread-label")).toHaveTextContent("第 2–3 页");
      },
      { timeout: 3000 },
    );

    // 导出入口收进「更多」菜单
    fireEvent.click(screen.getByTestId("reader-more"));
    fireEvent.click(await screen.findByRole("button", { name: "导出页码范围…" }));
    const dialog = await screen.findByTestId("export-dialog");
    expect(dialog).toBeInTheDocument();
    expect(screen.getByLabelText("页码范围")).toHaveValue("2");
  });

  it("reports that ⌘S saving needs the desktop app in browser mode", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "s", metaKey: true });
    await waitFor(() => {
      expect(screen.getByTestId("reader-error")).toHaveTextContent("保存对话框仅在桌面应用中可用");
    });
  });

  it("switches to the next comic from the queue with ⇧⌘→", async () => {
    const base = createMockClient({ pageCount: 6 });
    const directions: string[] = [];
    const client: IpcClient = {
      ...base,
      queueInfo: async () => ({
        position: 1,
        total: 2,
        hasPrevious: false,
        hasNext: true,
        nextTitle: "第2卷",
      }),
      openAdjacent: async (_sessionId, direction) => {
        directions.push(direction);
        return base.openComic({ path: "/comics/第2卷.cbz" });
      },
    };
    render(<App client={client} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "ArrowRight", metaKey: true, shiftKey: true });
    await waitFor(() => expect(directions).toEqual(["next"]));
    await waitFor(() => {
      expect(screen.getByTestId("status-message")).toHaveTextContent("第2卷.cbz");
    });
    expect(screen.getByRole("button", { name: /^上一部/ })).toBeDisabled();
  });

  it("hints the next comic at the end and needs a second press to switch", async () => {
    const base = createMockClient({ pageCount: 6 });
    const directions: string[] = [];
    const client: IpcClient = {
      ...base,
      queueInfo: async () => ({
        position: 1,
        total: 2,
        hasPrevious: false,
        hasNext: true,
        nextTitle: "第2卷",
      }),
      openAdjacent: async (_sessionId, direction) => {
        directions.push(direction);
        return base.openComic({ path: "/comics/第2卷.cbz" });
      },
    };
    render(<App client={client} />);
    await openFixture();

    for (let step = 0; step < 3; step += 1) {
      fireEvent.keyDown(window, { key: "ArrowRight" });
    }
    await waitFor(() => {
      expect(screen.getByTestId("spread-label")).toHaveTextContent("第 6 页");
    });
    expect(screen.getByTestId("next-comic-hint")).toHaveTextContent("下一部：第2卷");
    expect(directions).toEqual([]);

    // 第一次继续翻页只提示（READ-03：提示"下一部：XXX，按 → 继续"）
    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => {
      expect(screen.getByTestId("status-message")).toHaveTextContent("再按一次继续");
    });
    expect(screen.getByTestId("next-comic-hint")).toHaveTextContent("再按一次 → 继续");
    expect(directions).toEqual([]);

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(directions).toEqual(["next"]));
  });

  it("closes the end-of-comic hint", async () => {
    const base = createMockClient({ pageCount: 4 });
    const client: IpcClient = {
      ...base,
      queueInfo: async () => ({
        position: 1,
        total: 2,
        hasPrevious: false,
        hasNext: true,
        nextTitle: "第2卷",
      }),
    };
    render(<App client={client} />);
    await openFixture();
    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(screen.getByTestId("next-comic-hint")).toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "关闭下一部提示" }));
    await waitFor(() => expect(screen.queryByTestId("next-comic-hint")).not.toBeInTheDocument());
  });

  it("enables webtoon mode from the toolbar and persists the setting", async () => {
    const base = createMockClient({ pageCount: 3 });
    const saved: Array<[string, unknown]> = [];
    const client: IpcClient = {
      ...base,
      settingsSet: async (key, value) => {
        saved.push([key, value]);
        await base.settingsSet(key, value);
      },
    };
    render(<App client={client} />);
    await openFixture();

    fireEvent.click(screen.getByTestId("reader-more"));
    fireEvent.click(await screen.findByRole("button", { name: /^条漫模式/ }));
    await waitFor(() => expect(screen.getByTestId("continuous-view")).toBeInTheDocument());
    expect(saved).toContainEqual(["continuousMode", "webtoon"]);
    expect(screen.getByTestId("webtoon-percent")).toBeInTheDocument();
    expect(screen.getByTestId("status-message")).toHaveTextContent("条漫模式");
  });

  it("opens the shortcut editor with ⌘⌥, and saves a recorded binding", async () => {
    const base = createMockClient({ pageCount: 3 });
    const saved: Array<[string, unknown]> = [];
    const client: IpcClient = {
      ...base,
      settingsSet: async (key, value) => {
        saved.push([key, value]);
        await base.settingsSet(key, value);
      },
    };
    render(<App client={client} />);
    await openFixture();

    fireEvent.keyDown(window, { key: ",", metaKey: true, altKey: true });
    expect(await screen.findByTestId("shortcut-editor")).toBeInTheDocument();
    expect(screen.getByTestId("binding-pageNext")).toHaveTextContent("→");

    fireEvent.click(screen.getByTestId("binding-pageNext"));
    fireEvent.keyDown(window, { key: "j", metaKey: true });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() => expect(saved).toContainEqual(["shortcuts", '{"pageNext":"⌘J"}']));
    expect(screen.getByTestId("status-message")).toHaveTextContent("快捷键已保存");
  });

  it("uses the rebound shortcut instead of the default key", async () => {
    const base = createMockClient({ pageCount: 6 });
    const client: IpcClient = {
      ...base,
      settingsGet: async (key) => (key === "shortcuts" ? '{"pageNext":"⌘J"}' : base.settingsGet(key)),
    };
    render(<App client={client} />);
    await openFixture();

    // 默认键位已让位给 ⌘J：→ 不再翻页
    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(screen.getByTestId("spread-label")).toHaveTextContent("第 1 页");

    fireEvent.keyDown(window, { key: "j", metaKey: true });
    await waitFor(
      () => {
        expect(screen.getByTestId("spread-label")).toHaveTextContent("第 2–3 页");
      },
      { timeout: 3000 },
    );
  });

  it("opens the settings panel with ⌘, and applies the low performance scale", async () => {
    const base = createMockClient({ pageCount: 3 });
    const saved: Array<[string, unknown]> = [];
    const client: IpcClient = {
      ...base,
      settingsSet: async (key, value) => {
        saved.push([key, value]);
        await base.settingsSet(key, value);
      },
    };
    render(<App client={client} />);
    await openFixture();

    fireEvent.keyDown(window, { key: ",", metaKey: true });
    expect(await screen.findByTestId("settings-panel")).toBeInTheDocument();
    expect(screen.getByTestId("settings-group-图像")).toBeInTheDocument();

    const before = screen.getByTestId("page-image").getAttribute("src") ?? "";
    fireEvent.click(screen.getByLabelText("低性能模式"));
    await waitFor(() => expect(saved).toContainEqual(["lowPerformanceMode", true]));
    await waitFor(() => {
      const after = screen.getByTestId("page-image").getAttribute("src") ?? "";
      expect(after).not.toBe(before);
      // 交付宽度降到 70%（面积 49% → 内存峰值下降 ≥ 20%）
      const width = (url: string) => Number(/[?&]w=(\d+)/.exec(url)?.[1] ?? 0);
      expect(width(after)).toBe(Math.round(width(before) * 0.7));
    });
  });

  it("adds the scaling algorithm to render urls", async () => {
    const base = createMockClient({ pageCount: 3 });
    const client: IpcClient = {
      ...base,
      settingsGet: async (key) =>
        key === "imageScaling" ? "nearest" : base.settingsGet(key),
    };
    render(<App client={client} />);
    await openFixture();

    await waitFor(() => {
      expect(screen.getByTestId("page-image").getAttribute("src")).toContain("algo=nearest");
    });
  });

  it("changes zoom with the +/- keys and shows the percentage", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();
    expect(screen.getByTestId("zoom-label")).toHaveTextContent("100%");

    fireEvent.keyDown(window, { key: "+" });
    await waitFor(() => {
      expect(screen.getByTestId("zoom-label")).toHaveTextContent("125%");
    });

    fireEvent.keyDown(window, { key: "-" });
    fireEvent.keyDown(window, { key: "-" });
    await waitFor(() => {
      expect(screen.getByTestId("zoom-label")).toHaveTextContent("75%");
    });
  });

  it("switches theme and fit mode from the toolbar", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.change(screen.getByLabelText("适配"), { target: { value: "width" } });
    await waitFor(() => {
      expect(screen.getByLabelText("适配")).toHaveValue("width");
    });

    fireEvent.click(screen.getByTestId("reader-more"));
    fireEvent.click(await screen.findByRole("button", { name: /主题：dark/ }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /主题：paper/ })).toBeInTheDocument();
    });
    expect(document.documentElement.dataset["theme"]).toBe("light");
  });

  it("switches to continuous scroll with C and renders page images", async () => {
    const base = createMockClient({ pageCount: 6 });
    const layouts: string[] = [];
    const client: IpcClient = {
      ...base,
      setLayout: async (sessionId, layout) => {
        layouts.push(layout.mode);
        return await base.setLayout(sessionId, layout);
      },
      pageInfo: async (sessionId) => await base.pageInfo(sessionId),
    };
    render(<App client={client} />);
    fireEvent.change(screen.getByLabelText("漫画路径"), {
      target: { value: "/comics/a.cbz" },
    });
    fireEvent.click(screen.getByRole("button", { name: /打开/ }));
    await screen.findByTestId("page-image");

    fireEvent.keyDown(window, { key: "c" });

    const view = await screen.findByTestId("continuous-view");
    expect(view).toBeInTheDocument();
    expect(layouts).toContain("continuous");
    const pages = screen.getAllByTestId("continuous-page");
    expect(pages.length).toBeGreaterThan(0);
    expect(pages[0]).toHaveAttribute(
      "src",
      expect.stringContaining("comic://page/"),
    );
  });

  it("shows the memory degraded banner and can release the cache", async () => {
    let cleared = 0;
    const base = createMockClient({ pageCount: 4 });
    const client: IpcClient = {
      ...base,
      memoryInfo: async () => ({
        cacheBytes: 180 * 1024 * 1024,
        capacityBytes: 192 * 1024 * 1024,
        entries: 24,
        degraded: true,
      }),
      clearReaderCache: async () => {
        cleared += 1;
        return 24;
      },
    };
    render(<App client={client} />);
    fireEvent.change(screen.getByLabelText("漫画路径"), {
      target: { value: "/comics/a.cbz" },
    });
    fireEvent.click(screen.getByRole("button", { name: /打开/ }));
    await screen.findByTestId("page-image");

    const banner = await screen.findByTestId("memory-banner");
    expect(banner).toHaveTextContent("内存接近上限");
    expect(banner).toHaveTextContent("已暂停预取");

    fireEvent.click(screen.getByRole("button", { name: "释放缓存" }));
    await waitFor(() => {
      expect(cleared).toBe(1);
    });
  });

  it("renders the PDF with pdf.js and turns pages with the keyboard", async () => {
    const base = createMockClient({ pageCount: 1 });
    const client: IpcClient = {
      ...base,
      openComic: async () => ({
        sessionId: "sess-pdf",
        title: "sample.pdf",
        pageCount: 0,
        currentPage: 1,
        rawOnly: true,
      }),
      readerState: async (sessionId) => ({
        rawOnly: true,
        imageFilters: "",
        rotation: 0,
        pageRotations: {},
        sessionId,
        key: "f:pdfhash:0",
        title: "sample.pdf",
        pageCount: 0,
        currentPage: 1,
        read: false,
        bookmarks: [-1, -1, -1],
        layout: { mode: "single", direction: "leftToRight", coverSingle: true, offset: 0 },
        spreads: [],
      }),
      pageInfo: async () => ({ pageCount: 0, sizes: [] }),
    };
    render(<App client={client} />);
    fireEvent.change(screen.getByLabelText("漫画路径"), {
      target: { value: "/comics/sample.pdf" },
    });
    fireEvent.click(screen.getByRole("button", { name: /打开/ }));

    // pdf.js 画布渲染 + 页数来自文档
    await screen.findByTestId("pdf-canvas");
    await waitFor(() => {
      expect(screen.getByTestId("spread-label")).toHaveTextContent("PDF 1/3");
    });

    // → 翻到第 2 页
    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => {
      expect(screen.getByTestId("spread-label")).toHaveTextContent("PDF 2/3");
    });
  });

  it("opens the magnifier with cmd-Y and follows the cursor", async () => {
    const base = createMockClient({ pageCount: 6 });
    const client: IpcClient = {
      ...base,
      pageInfo: async () => ({
        pageCount: 6,
        sizes: Array.from({ length: 6 }, () => ({ width: 1000, height: 1500 })),
      }),
    };
    render(<App client={client} />);
    fireEvent.change(screen.getByLabelText("漫画路径"), {
      target: { value: "/comics/a.cbz" },
    });
    fireEvent.click(screen.getByRole("button", { name: /打开/ }));
    const image = await screen.findByTestId("page-image");

    // 打桩图片显示框，让光标 → 原始像素的映射可测
    image.getBoundingClientRect = () =>
      ({ left: 100, top: 100, width: 500, height: 750 }) as DOMRect;

    fireEvent.keyDown(window, { key: "y", metaKey: true });
    fireEvent.mouseMove(image.parentElement as HTMLElement, { clientX: 350, clientY: 475 });

    const magnifier = await screen.findByTestId("magnifier");
    expect(magnifier.getAttribute("src")).toContain("comic://tile/");
    expect(magnifier.getAttribute("src")).toContain("scale=2");

    // 再按一次关闭
    fireEvent.keyDown(window, { key: "y", metaKey: true });
    await waitFor(() => {
      expect(screen.queryByTestId("magnifier")).not.toBeInTheDocument();
    });
  });

  it("applies image adjustments and persists them per comic", async () => {
    const saved: Array<[string, string]> = [];
    const base = createMockClient({ pageCount: 4 });
    const client: IpcClient = {
      ...base,
      setFilters: async (sessionId, filters) => {
        saved.push([sessionId, filters]);
        return await base.setFilters(sessionId, filters);
      },
      pageInfo: async () => ({
        pageCount: 4,
        sizes: Array.from({ length: 4 }, () => ({ width: 1000, height: 1500 })),
      }),
    };
    render(<App client={client} />);
    fireEvent.change(screen.getByLabelText("漫画路径"), {
      target: { value: "/comics/a.cbz" },
    });
    fireEvent.click(screen.getByRole("button", { name: /打开/ }));
    await screen.findByTestId("page-image");

    fireEvent.click(screen.getByTestId("reader-more"));
    fireEvent.click(await screen.findByRole("button", { name: "图像调整" }));
    const brightness = await screen.findByLabelText("亮度");
    fireEvent.change(brightness, { target: { value: "20" } });

    // 预览立即反映在 URL 上（g= 参数）
    await waitFor(() => {
      expect(screen.getByTestId("page-image").getAttribute("src")).toContain("g=b20");
    });
    // 松手后落库（400ms 防抖）
    fireEvent.pointerUp(brightness);
    await waitFor(
      () => {
        expect(saved.at(-1)?.[1]).toBe("b20");
      },
      { timeout: 2000 },
    );

    // 重置清掉参数
    fireEvent.click(screen.getByRole("button", { name: "重置" }));
    await waitFor(() => {
      expect(screen.getByTestId("page-image").getAttribute("src")).not.toContain("&g=");
    });
  });

  it("opens the thumbnail flow with cmd-F and jumps to a page", async () => {
    const base = createMockClient({ pageCount: 12 });
    const client: IpcClient = {
      ...base,
      settingsSet: async () => undefined,
    };
    render(<App client={client} />);
    fireEvent.change(screen.getByLabelText("漫画路径"), {
      target: { value: "/comics/a.cbz" },
    });
    fireEvent.click(screen.getByRole("button", { name: /打开/ }));
    await screen.findByTestId("page-image");

    fireEvent.keyDown(window, { key: "f", metaKey: true });
    const strip = await screen.findByTestId("thumbnail-strip");
    expect(strip).toHaveAttribute("data-preset", "stripe");
    expect(strip).toHaveAttribute("data-renderer", "gpu");
    const thumbnails = screen.getAllByTestId("thumbnail-item");
    expect(thumbnails.length).toBeGreaterThan(0);
    expect(thumbnails[0]?.querySelector("img")?.getAttribute("src")).toContain("comic://thumb/");

    // 点击第 5 页跳转（双页模式下第 5 页属于「第 4–5 页」这一屏）
    fireEvent.click(screen.getByRole("button", { name: "第 5 页" }));
    await waitFor(() => {
      expect(screen.getByTestId("spread-label")).toHaveTextContent("第 4–5 页");
    });

    // 切到软件渲染（低性能降级）
    fireEvent.click(screen.getByRole("button", { name: "软件渲染" }));
    await waitFor(() => {
      expect(screen.getByTestId("thumbnail-strip")).toHaveAttribute("data-renderer", "software");
    });

    // Esc 关闭
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.queryByTestId("thumbnail-strip")).not.toBeInTheDocument();
    });
  });
});
