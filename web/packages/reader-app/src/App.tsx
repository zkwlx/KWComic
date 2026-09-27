import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import {
  createIpcClient,
  createMockClient,
  describeError,
  shouldUseMock,
  subscribe,
  type IpcClient,
  type OpenComicResult,
  type PageProblemDto,
  type ReaderMemoryDto,
  type ReaderQueueDto,
  type ReaderStateDto,
  type RecentComicDto,
  type SettingKey,
  type SettingValue,
} from "@comic-suite/ipc";
import {
  AppShell,
  ShortcutEditor,
  ToolbarButton,
  ToolbarField,
  ToolbarGroup,
  ToolbarLabel,
  ToolbarMenu,
  useI18n,
  parseShortcutMap,
  serializeShortcutMap,
  type ShortcutMap,
} from "@comic-suite/ui";

import {
  adjustSpeed,
  applyScrollStep,
  DEFAULT_AUTO_SCROLL,
  isAutoScrollAllowed,
  nextDirection,
  secondaryDirection,
  type AutoScrollOptions,
} from "./auto-scroll";
import { ContinuousView } from "./ContinuousView";
import { ExportPagesDialog, type ExportPreset } from "./ExportPagesDialog";
import { FiltersPanel } from "./FiltersPanel";
import { ThumbnailStrip, type ThumbnailPreset } from "./ThumbnailStrip";
import { Magnifier } from "./Magnifier";
import { PdfView } from "./PdfView";
import { createPrefetchQueue, loadImageInBackground, type PrefetchQueue } from "./prefetch";
import { ProblemsPanel } from "./ProblemsPanel";
import { SettingsPanel } from "./SettingsPanel";
import {
  READER_SHORTCUTS,
  useReaderShortcuts,
  type ReaderShortcutHandlers,
} from "./reader-shortcuts";
import styles from "./reader.module.css";
import {
  applyZoomDelta,
  applyPerformanceScale,
  currentSpread,
  cursorToSource,
  decodeFilters,
  DEFAULT_FILTERS,
  defaultExportName,
  directoryOf,
  encodeFilters,
  exportFormatFromPath,
  exportNamePrefix,
  fileNameOf,
  type ContinuousMode,
  type ScalingAlgorithmKey,
  DEFAULT_MAGNIFIER,
  MAGNIFIER_FACTOR_STEP,
  MAGNIFIER_SIZE_STEP,
  magnifierPlacement,
  moveSpread,
  previewTarget,
  rotationForPage,
  nextFit,
  resizeMagnifier,
  spreadIndexOfPage,
  spreadUrl,
  targetForFit,
  TILE_ZOOM_THRESHOLD,
  tileUrlForPage,
  withScaling,
  zoomMagnifier,
  type FitMode,
  type ImageFilters,
  type MagnifierSpec,
  type ThemeMode,
} from "./reader-view";

export function createDefaultClient(): IpcClient {
  return shouldUseMock() ? createMockClient({ appName: "Comic Reader (mock)" }) : createIpcClient();
}

/** 视口尺寸防抖（ms）：全屏动画/拖动窗口时只在尺寸稳定后换目标像素。 */
const VIEWPORT_DEBOUNCE_MS = 120;

/** 阅读区四周留白（CSS px）：页图的实际显示框 = 视口 − 这个值（须与 target 计算一致）。 */
const READER_PAGE_INSET = 24;

/**
 * 预取延迟（ms）：翻页后先让当前屏独占渲染线程池，停手 300 ms 再预取后几屏。
 * 连翻时预取既追不上、又会把当前屏挤在队列后面（见预取 effect 注释）。
 */
const PREFETCH_DEBOUNCE_MS = 300;

export interface AppProps {
  /** 允许测试注入客户端；默认按运行环境选择真实或 mock 后端。 */
  client?: IpcClient;
}

/** 阅读器主界面：默认左到右双页（见 docs/06 READ-04/05）。 */
export function App({ client }: AppProps) {
  const { t } = useI18n();
  const [ipc] = useState(() => client ?? createDefaultClient());
  const [session, setSession] = useState<ReaderStateDto | null>(null);
  const [spreadIndex, setSpreadIndex] = useState(0);
  const [pathInput, setPathInput] = useState("");
  const [status, setStatus] = useState<string>("拖入漫画文件，或输入路径后按回车");
  const [error, setError] = useState<string | null>(null);
  /** 是否处于原生全屏（全屏时隐藏常规工具栏，只留自动隐藏的悬浮条）。 */
  const [fullscreen, setFullscreen] = useState(false);
  const [loading, setLoading] = useState(false);
  /**
   * 真正上屏的页图 URL（`onLoad` 触发的那一张）。
   *
   * 预取只在这之后开始：`loading` 在打开流程里会先 true 后 false（会话加载完就 false，
   * 但页图还没渲染），拿它当门会把预取排到当前屏前面、抢走渲染线程池（2026-09-27 实测：
   * 当前屏和预取并行时，两边各慢一倍）。
   */
  const [shownUrl, setShownUrl] = useState<string | null>(null);
  const [recent, setRecent] = useState<RecentComicDto[]>([]);
  const [backendVersion, setBackendVersion] = useState<string>("");
  /** 阅读区实际可用尺寸（由 ResizeObserver 测量，不再用 `innerHeight - 96` 估算）。 */
  const [viewport, setViewport] = useState({ width: 0, height: 0 });
  const [fit, setFit] = useState<FitMode>("contain");
  const [zoom, setZoom] = useState(1);
  const [theme, setTheme] = useState<ThemeMode>("dark");
  const [chromeHidden, setChromeHidden] = useState(false);
  const [recentOpen, setRecentOpen] = useState(false);
  const [pageInfo, setPageInfo] = useState<Record<number, { width: number; height: number }>>({});
  /** 内存快照（M2-15：占用接近预算时提示并暂停预取）。 */
  const [memory, setMemory] = useState<ReaderMemoryDto | null>(null);
  /** PDF 页码与总页数（raw-only 会话由 pdf.js 提供，M2-14）。 */
  const [pdfPage, setPdfPage] = useState(1);
  const [pdfPageCount, setPdfPageCount] = useState(0);
  /** 图像调整（READ-19）：来自会话，改动后防抖写回。 */
  const [filters, setFilters] = useState<ImageFilters>(DEFAULT_FILTERS);
  const [filtersDragging, setFiltersDragging] = useState(false);
  const [filtersPanelOpen, setFiltersPanelOpen] = useState(false);
  const filtersTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** 单页/双页模式的预取队列：并发 1，永远给当前屏留一个空闲渲染 worker。 */
  const prefetchQueue = useRef<PrefetchQueue | null>(null);
  if (prefetchQueue.current === null) {
    prefetchQueue.current = createPrefetchQueue(loadImageInBackground, 1);
  }
  /** 自动滚动（READ-21）：null = 暂停/未启动。 */
  const [autoScroll, setAutoScroll] = useState<AutoScrollOptions>(DEFAULT_AUTO_SCROLL);
  const [autoScrollRunning, setAutoScrollRunning] = useState(false);
  const autoScrollFrame = useRef<number | null>(null);
  const viewportRef = useRef<HTMLDivElement | null>(null);
  /** 缩略图流（READ-13）：开关、渲染方式与预设（后两者持久化到设置）。 */
  const [thumbnailOpen, setThumbnailOpen] = useState(false);
  const [thumbnailSoftware, setThumbnailSoftware] = useState(false);
  const [thumbnailPreset, setThumbnailPreset] = useState<ThumbnailPreset>("stripe");
  /** 条漫模式（READ-28）：持久化到 `continuous.mode`，工具栏可切换。 */
  const [continuousMode, setContinuousMode] = useState<ContinuousMode>("normal");
  /** 快捷键覆盖（M4-9）：来自设置 JSON；空对象表示全部用默认值。 */
  const [shortcuts, setShortcuts] = useState<ShortcutMap>({});
  const [shortcutEditorOpen, setShortcutEditorOpen] = useState(false);
  /** 文件问题（READ-30）：渲染失败的页清单与面板开关。 */
  const [problems, setProblems] = useState<PageProblemDto[]>([]);
  const [problemsOpen, setProblemsOpen] = useState(false);
  /** 设置面板（M4-12）：⌘, 打开；值来自设置，改动立即生效。 */
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [imageScaling, setImageScaling] = useState<ScalingAlgorithmKey>("lanczos3");
  const [imageVsync, setImageVsync] = useState(true);
  const [lowPerformanceMode, setLowPerformanceMode] = useState(false);
  /** M8-3：内置解压失败时退到系统 7z/unrar。 */
  const [externalArchiveFallback, setExternalArchiveFallback] = useState(false);
  const [backgroundColor, setBackgroundColor] = useState("#202020");
  const [prefetchPages, setPrefetchPages] = useState(2);
  const [memoryBudgetMb, setMemoryBudgetMb] = useState(768);
  /** 磁盘交付缓存上限（MB，0 = 关闭；READ-31）。 */
  const [pageCacheMb, setPageCacheMb] = useState(1024);
  const [filtersDefault, setFiltersDefault] = useState("");

  /** 设置面板改动：只改本地状态，持久化由面板自己负责（M4-12）。 */
  const applySettingChange = useCallback(
    (key: SettingKey, value: SettingValue) => {
      switch (key) {
        case "themeMode":
          if (value === "system" || value === "light" || value === "dark" || value === "paper") {
            setTheme(value);
          }
          break;
        case "backgroundColor":
          if (typeof value === "string") setBackgroundColor(value);
          break;
        case "prefetchPages":
          if (typeof value === "number") setPrefetchPages(value);
          break;
        case "memoryBudgetMb":
          if (typeof value === "number") setMemoryBudgetMb(value);
          break;
        case "pageCacheMb":
          if (typeof value === "number") setPageCacheMb(value);
          break;
        case "imageFiltersDefault":
          if (typeof value === "string") setFiltersDefault(value);
          break;
        case "imageScaling":
          if (value === "nearest" || value === "bilinear" || value === "lanczos3") {
            setImageScaling(value);
            // 切换缩放算法需清空交付缓存（docs/06 渲染设置）
            void ipc.clearReaderCache().catch(() => undefined);
          }
          break;
        case "imageVsync":
          if (typeof value === "boolean") setImageVsync(value);
          break;
        case "lowPerformanceMode":
          if (typeof value === "boolean") setLowPerformanceMode(value);
          break;
        case "externalArchiveFallback":
          if (typeof value === "boolean") setExternalArchiveFallback(value);
          break;
        case "continuousMode":
          if (value === "normal" || value === "webtoon") setContinuousMode(value);
          break;
        case "thumbnailFlowSoftware":
          if (typeof value === "boolean") setThumbnailSoftware(value);
          break;
        case "thumbnailFlowPreset":
          if (value === "stripe" || value === "overlapped") setThumbnailPreset(value);
          break;
        default:
          break;
      }
    },
    [ipc],
  );
  /** 放大镜（READ-20）：null = 关闭。 */
  const [magnifier, setMagnifier] = useState<MagnifierSpec | null>(null);
  /** 导出（READ-22）：null = 关闭；`save` = ⌘S 另存当前页，`range` = 导出页码范围…。 */
  const [exportPreset, setExportPreset] = useState<ExportPreset | null>(null);
  /** 阅读队列（READ-03）：上一部 / 下一部与末尾提示。 */
  const [queue, setQueue] = useState<ReaderQueueDto | null>(null);
  /** 末尾提示：`armed` = 已提示过一次（再翻一次才切换）；`dismissed` = 用户关闭了横幅。 */
  const [nextHintArmed, setNextHintArmed] = useState(false);
  const [nextHintDismissed, setNextHintDismissed] = useState(false);
  /** 同上，用 ref 供键盘回调读取，避免依赖 state 造成的闭包过期。 */
  const nextHintArmedRef = useRef(false);
  const armNextHint = useCallback((armed: boolean) => {
    nextHintArmedRef.current = armed;
    setNextHintArmed(armed);
  }, []);
  /** 条漫滚动时临时隐藏工具栏（READ-28）的复位定时器。 */
  const chromeTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** 条漫模式滚动中隐藏工具栏，停手 900ms 后恢复（READ-28）。 */
  const handleScrollActivity = useCallback(() => {
    if (continuousMode !== "webtoon") return;
    setChromeHidden(true);
    if (chromeTimer.current) clearTimeout(chromeTimer.current);
    chromeTimer.current = setTimeout(() => setChromeHidden(false), 900);
  }, [continuousMode]);
  /** 光标位置：client 坐标用于摆放，source 坐标（原始像素）用于取图。 */
  const [magnifierCursor, setMagnifierCursor] = useState<{
    clientX: number;
    clientY: number;
    source: { x: number; y: number };
  } | null>(null);
  const progressTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  // 自动滚动（READ-21）：rAF 驱动，滚轮/按键暂停，到末尾自动停止
  useEffect(() => {
    if (!autoScrollRunning) return;
    const lowPerformance = memory?.degraded ?? false;
    if (!isAutoScrollAllowed(autoScroll, lowPerformance)) {
      setAutoScrollRunning(false);
      setStatus("自动滚动在低性能模式下被禁用（可在设置里强制开启）");
      return;
    }
    const step = (): void => {
      const container =
        viewportRef.current?.querySelector<HTMLElement>("[data-testid='continuous-view']") ??
        viewportRef.current;
      if (container) {
        const result = applyScrollStep(
          {
            scrollLeft: container.scrollLeft,
            scrollTop: container.scrollTop,
            scrollWidth: container.scrollWidth,
            scrollHeight: container.scrollHeight,
            clientWidth: container.clientWidth,
            clientHeight: container.clientHeight,
          },
          autoScroll,
        );
        if (result.atEnd) {
          const next = secondaryDirection(autoScroll.direction, autoScroll.axisOrder);
          if (next) {
            setAutoScroll((current) => ({ ...current, direction: next }));
          } else {
            setAutoScrollRunning(false);
            setStatus("已到末尾，自动滚动停止");
            return;
          }
        } else {
          container.scrollLeft = result.nextLeft;
          container.scrollTop = result.nextTop;
        }
      }
      autoScrollFrame.current = requestAnimationFrame(step);
    };
    autoScrollFrame.current = requestAnimationFrame(step);
    return () => {
      if (autoScrollFrame.current !== null) cancelAnimationFrame(autoScrollFrame.current);
      autoScrollFrame.current = null;
    };
  }, [autoScroll, autoScrollRunning, memory?.degraded]);

  /** 图像调整落库（400ms 防抖；读取时忽略失败，避免打断阅读）。 */
  useEffect(() => {
    if (!session) return;
    if (filtersTimer.current) clearTimeout(filtersTimer.current);
    const signature = encodeFilters(filters);
    if (signature === session.imageFilters) return;
    filtersTimer.current = setTimeout(() => {
      void ipc
        .setFilters(session.sessionId, signature)
        .then((updated) => setSession(updated))
        .catch(() => undefined);
    }, 400);
    return () => {
      if (filtersTimer.current) clearTimeout(filtersTimer.current);
    };
  }, [filters, ipc, session]);

  const spread = useMemo(
    () => (session ? currentSpread(session, spreadIndex) : null),
    [session, spreadIndex],
  );
  const currentPage = spread?.pages[0] ?? 1;
  const currentPageSize = pageInfo[currentPage] ?? null;
  /** 是否停在最后一屏（READ-03 的末尾提示条件）。 */
  const atLastSpread =
    session !== null && session.spreads.length > 0 && spreadIndex === session.spreads.length - 1;
  const dpr = typeof window === "undefined" ? 1 : window.devicePixelRatio || 1;
  const target = targetForFit(
    fit,
    // 传 <img> 的**实际显示框**（视口减四周留白）而不是整个视口：
    // 服务端 contain 适配后交付的像素与显示框 1:1，浏览器不再二次缩放（否则网点发虚）。
    // 首帧还没测到尺寸时给一个保守值，避免请求 0 像素。
    {
      width: Math.max(300, viewport.width - READER_PAGE_INSET) * dpr,
      height: Math.max(200, viewport.height - READER_PAGE_INSET) * dpr,
    },
    currentPageSize,
    zoom,
  );
  const filtersSignature = encodeFilters(filters);
  // 拖动滑杆时用 ≤1200px 的低分辨率预览（READ-19）；松手后回到正常尺寸/质量
  // 低性能模式（M4-12）再降 30% 交付分辨率
  const performanceTarget = applyPerformanceScale(target, lowPerformanceMode);
  const effectiveTarget = filtersDragging ? previewTarget(performanceTarget) : performanceTarget;
  const effectiveQuality = filtersDragging ? 60 : 88;
  const pageRotation = session ? rotationForPage(session, currentPage) : 0;
  const imageUrl =
    session && spread
      ? withScaling(
          zoom > TILE_ZOOM_THRESHOLD
            ? tileUrlForPage(
                session,
                currentPage,
                currentPageSize,
                zoom,
                filtersSignature,
                pageRotation,
              )
            : spreadUrl(
                session,
                spread.pages,
                effectiveTarget,
                effectiveQuality,
                filtersSignature,
                pageRotation,
              ),
          imageScaling,
        )
      : null;

  // 预取下一屏（见 docs/06 M2-8）
  //
  // 2026-09-27 修「翻到没缓存的屏跟不上手速」：预取和当前屏抢同一个渲染线程池（2 个 worker），
  // 连翻时每翻一屏就排 2 个 500 ms 的预取，当前屏反而排在后面（实测日志每屏要等 500–690 ms）。
  // 现在：① 当前屏还在加载时不预取；② 停手 300 ms 才调度；③ 预取队列并发 = 1，
  // 永远给当前屏留一个空闲 worker。
  // 注意：依赖必须用原始值，不能用每次渲染都新建的对象（否则会变成无限预取循环）
  const targetWidth = target.width;
  const targetHeight = target.height;
  useEffect(() => {
    if (!session || session.rawOnly || !spread || zoom > TILE_ZOOM_THRESHOLD || typeof Image === "undefined")
      return;
    // 当前屏还没上屏（或 URL 已变）：先让它独占线程池
    if (shownUrl !== imageUrl) return;
    // 内存降级：暂停预取，避免把预算顶满（M2-15）
    if (memory?.degraded) return;
    const queue = prefetchQueue.current;
    const urls: string[] = [];
    // 预取页数来自设置（M4-12：性能分组），0 = 关闭预取
    for (let offset = 1; offset <= prefetchPages; offset += 1) {
      const nextIndex = Math.min(spreadIndex + offset, session.spreads.length - 1);
      const pages = session.spreads[nextIndex];
      if (!pages || nextIndex === spreadIndex) continue;
      const nextPage = pages[0] ?? 1;
      // 与主视图用同一 URL（含调整、旋转、缩放算法），命中同一份服务端缓存
      urls.push(
        withScaling(
          spreadUrl(
            session,
            pages,
            { width: targetWidth, height: targetHeight },
            88,
            filtersSignature,
            rotationForPage(session, nextPage),
          ),
          imageScaling,
        ),
      );
    }
    if (urls.length === 0) return;
    const timer = window.setTimeout(() => {
      queue?.schedule(urls);
    }, PREFETCH_DEBOUNCE_MS);
    return () => {
      window.clearTimeout(timer);
      // 丢掉还没开始的预取（已经在渲染的让它跑完，结果仍会进交付缓存）
      queue?.cancel();
    };
  }, [
    session,
    spread,
    spreadIndex,
    targetWidth,
    targetHeight,
    zoom,
    shownUrl,
    imageUrl,
    memory?.degraded,
    filtersSignature,
    imageScaling,
    prefetchPages,
  ]);

  // 图片地址变化时进入加载态，避免"空白窗口 + 无反馈"
  useEffect(() => {
    if (imageUrl) setLoading(true);
  }, [imageUrl]);

  // 主题与阅读背景（见 docs/07 第 6 节）
  useEffect(() => {
    const root = document.documentElement;
    const prefersDark =
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-color-scheme: dark)").matches;
    const resolved =
      theme === "system" ? (prefersDark ? "dark" : "light") : theme === "paper" ? "light" : theme;
    root.dataset["theme"] = resolved;
    if (theme === "paper") {
      root.style.setProperty("--cs-reader-bg", "#f0e6d2");
    } else if (backgroundColor.trim().length > 0) {
      // 设置面板里的阅读区背景（M4-12）
      root.style.setProperty("--cs-reader-bg", backgroundColor);
    } else {
      root.style.removeProperty("--cs-reader-bg");
    }
    void ipc.settingsSet("themeMode", theme).catch(() => undefined);
  }, [backgroundColor, ipc, theme]);

  // 全屏 + 工具栏自动隐藏（见 docs/06 READ-14）
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | null = null;
    const onMove = () => {
      setChromeHidden(false);
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => setChromeHidden(true), 2500);
    };
    window.addEventListener("mousemove", onMove);
    return () => {
      window.removeEventListener("mousemove", onMove);
      if (timer) clearTimeout(timer);
    };
  }, []);

  const toggleFullscreen = useCallback(async () => {
    // 桌面端走 Tauri 的原生窗口全屏（WKWebView 不提供 Web Fullscreen API）；
    // 浏览器/mock 模式回落到 Web 全屏，两者都不支持时只提示，不影响阅读区。
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const window = getCurrentWindow();
      const isFullscreen = await window.isFullscreen();
      await window.setFullscreen(!isFullscreen);
      setFullscreen(!isFullscreen);
      return;
    } catch {
      // 不是桌面环境（浏览器 / 单测）→ 试 Web 全屏
    }
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else {
        await document.documentElement.requestFullscreen();
      }
    } catch {
      setError(t("reader.fullscreen.unavailable"));
    }
  }, [t]);

  // 全屏状态可能被系统（Esc / 绿灯）改变：订阅窗口尺寸变化并重新查询
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const window = getCurrentWindow();
        setFullscreen(await window.isFullscreen());
        const stop = await window.onResized(() => {
          void window.isFullscreen().then((value) => {
            if (!cancelled) setFullscreen(value);
          });
        });
        if (cancelled) stop();
        else unlisten = stop;
      } catch {
        // 浏览器 / 单测没有窗口 API：保持非全屏
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const refreshRecent = useCallback(async () => {
    try {
      setRecent(await ipc.recent(10));
    } catch {
      // 最近列表失败不影响阅读
    }
  }, [ipc]);

  useEffect(() => {
    void refreshRecent();
  }, [refreshRecent]);

  // 缩略图流偏好（READ-13：降级开关与预设重启后保持）
  useEffect(() => {
    void (async () => {
      try {
        const software = await ipc.settingsGet("thumbnailFlowSoftware");
        if (typeof software === "boolean") setThumbnailSoftware(software);
        const preset = await ipc.settingsGet("thumbnailFlowPreset");
        if (preset === "stripe" || preset === "overlapped") setThumbnailPreset(preset);
        // 条漫模式偏好（READ-28：重启后保持）
        const mode = await ipc.settingsGet("continuousMode");
        if (mode === "normal" || mode === "webtoon") setContinuousMode(mode);
        // 快捷键覆盖（M4-9：非法项忽略并记日志，避免坏设置让快捷键全失效）
        const rawShortcuts = await ipc.settingsGet("shortcuts");
        if (typeof rawShortcuts === "string") {
          const parsed = parseShortcutMap(rawShortcuts, READER_SHORTCUTS);
          setShortcuts(parsed.map);
          if (parsed.rejected.length > 0) {
            void ipc.log("warn", `快捷键设置已忽略非法项：${parsed.rejected.join("、")}`);
          }
        }
        // 渲染设置（M4-12）
        const scaling = await ipc.settingsGet("imageScaling");
        if (scaling === "nearest" || scaling === "bilinear" || scaling === "lanczos3") {
          setImageScaling(scaling);
        }
        const vsync = await ipc.settingsGet("imageVsync");
        if (typeof vsync === "boolean") setImageVsync(vsync);
        const lowPerformance = await ipc.settingsGet("lowPerformanceMode");
        if (typeof lowPerformance === "boolean") setLowPerformanceMode(lowPerformance);
        const externalFallback = await ipc.settingsGet("externalArchiveFallback");
        if (typeof externalFallback === "boolean") setExternalArchiveFallback(externalFallback);
        const background = await ipc.settingsGet("backgroundColor");
        if (typeof background === "string") setBackgroundColor(background);
        const prefetch = await ipc.settingsGet("prefetchPages");
        if (typeof prefetch === "number") setPrefetchPages(prefetch);
        const budget = await ipc.settingsGet("memoryBudgetMb");
        if (typeof budget === "number") setMemoryBudgetMb(budget);
        const pageCache = await ipc.settingsGet("pageCacheMb");
        if (typeof pageCache === "number") setPageCacheMb(pageCache);
        const defaultFilters = await ipc.settingsGet("imageFiltersDefault");
        if (typeof defaultFilters === "string") setFiltersDefault(defaultFilters);
      } catch {
        // 设置读取失败时用默认值
      }
    })();
  }, [ipc]);

  // 启动探测：既是健康检查，也让日志留下“前端已连接”的证据（见 docs/dev-setup.md）
  useEffect(() => {
    void (async () => {
      try {
        const info = await ipc.appInfo();
        setBackendVersion(`${info.name} v${info.version}`);
      } catch (cause) {
        setError(describeError(cause));
      }
    })();
  }, [ipc]);

  /** 打开结果 → 界面状态（`openPath` 与上一部/下一部共用）。 */
  const applyOpened = useCallback(
    async (opened: OpenComicResult): Promise<ReaderStateDto> => {
      const state = await ipc.readerState(opened.sessionId);
      setSession(state);
      setFilters(decodeFilters(state.imageFilters));
      setSpreadIndex(spreadIndexOfPage(state.currentPage, state.spreads));
      nextHintArmedRef.current = false;
      setNextHintArmed(false);
      setNextHintDismissed(false);
      // 连续滚动与"原始尺寸"需要逐页尺寸；失败不阻塞阅读
      try {
        const info = await ipc.pageInfo(opened.sessionId);
        const sizes: Record<number, { width: number; height: number }> = {};
        info.sizes.forEach((size, index) => {
          if (size) sizes[index + 1] = size;
        });
        setPageInfo(sizes);
      } catch {
        setPageInfo({});
      }
      try {
        setQueue(await ipc.queueInfo(opened.sessionId));
      } catch {
        setQueue(null);
      }
      // 换书后清空上一本的问题清单（READ-30）
      setProblems([]);
      setProblemsOpen(false);
      return state;
    },
    [ipc],
  );

  /** 刷新文件问题清单（渲染失败或用户点开面板时）。 */
  const refreshProblems = useCallback(
    async (sessionId: string) => {
      try {
        setProblems(await ipc.problems(sessionId));
      } catch {
        // 问题清单拿不到不影响阅读
      }
    },
    [ipc],
  );

  /** 打开队列里的上一部 / 下一部（READ-03）；失败或到达两端时保持当前漫画。 */
  const openAdjacent = useCallback(
    async (direction: "previous" | "next") => {
      if (!session) return;
      const previousSessionId = session.sessionId;
      try {
        const opened = await ipc.openAdjacent(previousSessionId, direction);
        if (!opened) {
          setStatus(direction === "next" ? "已经是队列里的最后一部" : "已经是队列里的第一部");
          return;
        }
        const state = await applyOpened(opened);
        setStatus(`已打开《${state.title}》 · ${state.pageCount} 页`);
        // 切换成功后关闭旧会话，避免连续阅读时堆积压缩包句柄
        void ipc.closeSession(previousSessionId).catch(() => undefined);
        await refreshRecent();
      } catch (cause) {
        const message = describeError(cause);
        setError(message);
        setStatus(`切换失败：${message}`);
      }
    },
    [applyOpened, ipc, refreshRecent, session],
  );

  const openPath = useCallback(
    async (path: string, queuePaths?: string[]) => {
      const trimmed = path.trim();
      if (!trimmed) return;
      setLoading(true);
      setError(null);
      try {
        const opened = await ipc.openComic(
          queuePaths && queuePaths.length > 1 ? { path: trimmed, queue: queuePaths } : { path: trimmed },
        );
        const state = await applyOpened(opened);
        setStatus(`已打开《${state.title}》 · ${state.pageCount} 页`);
        await refreshRecent();
      } catch (cause) {
        const message = describeError(cause);
        setError(message);
        setStatus(`打开失败：${message}`);
      } finally {
        setLoading(false);
      }
    },
    [applyOpened, ipc, refreshRecent],
  );

  /** 通过系统文件对话框打开（仅桌面应用可用）。 */
  const openViaDialog = useCallback(async () => {
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({
        multiple: true,
        directory: false,
        filters: [
          {
            name: "漫画文件",
            extensions: ["cbz", "cbr", "cb7", "cbt", "zip", "rar", "7z", "tar", "pdf", "epub"],
          },
        ],
      });
      // 多选时按选择顺序建立阅读队列（READ-03）
      const paths = typeof picked === "string" ? [picked] : (picked ?? []);
      const first = paths[0];
      if (!first) return;
      setPathInput(first);
      await openPath(first, paths.length > 1 ? paths : undefined);
    } catch {
      setError("文件对话框仅在桌面应用中可用；浏览器模式请手动输入路径");
    }
  }, [openPath]);

  /** 支持把文件/目录直接拖进窗口打开（Tauri 桌面端）。 */
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const { getCurrentWebview } = await import("@tauri-apps/api/webview");
        unlisten = await getCurrentWebview().onDragDropEvent((event) => {
          if (event.payload.type === "drop" && event.payload.paths.length > 0) {
            const first = event.payload.paths[0];
            if (first) {
              setPathInput(first);
              // 拖入多个文件时按拖入顺序建立阅读队列（READ-03）
              void openPath(
                first,
                event.payload.paths.length > 1 ? event.payload.paths : undefined,
              );
            }
          }
        });
      } catch {
        // 浏览器/mock 模式下没有 Tauri API：忽略
      }
    })();
    return () => {
      if (unlisten) unlisten();
    };
  }, [openPath]);

  /** 双击文件 / 命令行带路径启动时，自动打开该漫画。 */
  useEffect(() => {
    void (async () => {
      try {
        const cliPath = await ipc.cliPath();
        if (cliPath) {
          setPathInput(cliPath);
          await openPath(cliPath);
        }
      } catch {
        // 无启动参数或浏览器模式：忽略
      }
    })();
  }, [ipc, openPath]);

  /**
   * 书库通过本机打开通道（socket）发来的打开请求，见 docs/08 M3-14。
   * 事件可能比前端挂载更早到达，因此挂载后先取一次待打开路径兜底。
   */
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const stop = await subscribe<string>("reader-open-request", (payload) => {
          setPathInput(payload);
          void openPath(payload);
        });
        if (cancelled) {
          stop();
        } else {
          unlisten = stop;
        }
      } catch {
        // 浏览器模式 / 单测没有 Tauri 事件总线：忽略
      }
      try {
        const pending = await ipc.takePendingPath();
        if (pending && !cancelled) {
          setPathInput(pending);
          await openPath(pending);
        }
      } catch {
        // 取待打开路径失败（例如浏览器模式）：忽略
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [ipc, openPath]);

  /** 内存快照轮询（M2-15）：10 秒一次，失败静默（不影响阅读）。 */
  useEffect(() => {
    let cancelled = false;
    const poll = async () => {
      try {
        const info = await ipc.memoryInfo();
        if (!cancelled) setMemory(info);
      } catch {
        // 浏览器模式 / 后端未就绪：忽略
      }
    };
    void poll();
    const timer = setInterval(() => void poll(), 10_000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [ipc]);

  /** 翻屏；防抖 800ms 后写回进度。 */
  const goToSpread = useCallback(
    (index: number) => {
      if (!session) return;
      const last = Math.max(0, session.spreads.length - 1);
      // 越过末尾（按阅读方向）：提示下一部，再翻一次才切换（READ-03）
      const beyondEnd = session.layout.direction === "leftToRight" ? index > last : index < 0;
      if (beyondEnd) {
        if (!queue?.hasNext) return;
        if (nextHintArmedRef.current) {
          void openAdjacent("next");
          return;
        }
        armNextHint(true);
        setStatus(`已到末尾 · 下一部：${queue.nextTitle ?? "未知"}，再按一次继续（⇧⌘→ 直接打开）`);
        return;
      }
      armNextHint(false);
      const clamped = moveSpread(session, index, 0);
      setSpreadIndex(clamped);

      const pages = session.spreads[clamped] ?? [1];
      const page = pages[0] ?? 1;
      if (progressTimer.current) clearTimeout(progressTimer.current);
      progressTimer.current = setTimeout(() => {
        void ipc
          .setProgress(session.sessionId, page, false)
          .then((updated) => setSession(updated))
          .catch(() => undefined);
      }, 800);
    },
    [armNextHint, ipc, openAdjacent, queue, session],
  );

  /** 跳过损坏页：后端标记占位交付，前端跳到下一可读页（READ-30）。 */
  const skipProblem = useCallback(
    async (page: number) => {
      if (!session) return;
      try {
        const next = await ipc.skipProblem({ sessionId: session.sessionId, page });
        await refreshProblems(session.sessionId);
        if (next === null) {
          setStatus(`第 ${page} 页已跳过（后面没有可读页）`);
          return;
        }
        goToSpread(spreadIndexOfPage(next, session.spreads));
        setStatus(`第 ${page} 页已跳过，继续从第 ${next} 页阅读`);
      } catch (cause) {
        setError(describeError(cause));
      }
    },
    [goToSpread, ipc, refreshProblems, session],
  );

  /** 切换版式：D 在单页/双页之间切换；C 直接进连续滚动（docs/07 快捷键表）。 */
  const switchMode = useCallback(
    async (mode: "single" | "double" | "continuous") => {
      if (!session) return;
      if (session.layout.mode === mode) return;
      try {
        const updated = await ipc.setLayout(session.sessionId, { ...session.layout, mode });
        setSession(updated);
        setSpreadIndex(spreadIndexOfPage(updated.currentPage, updated.spreads));
        setStatus(
          mode === "double" ? "双页模式" : mode === "continuous" ? "连续滚动" : "单页模式",
        );
      } catch (cause) {
        setError(describeError(cause));
      }
    },
    [ipc, session],
  );

  const toggleMode = useCallback(async () => {
    if (!session) return;
    const next = session.layout.mode === "double" ? "single" : "double";
    await switchMode(next);
  }, [session, switchMode]);

  /** ⌘S 保存当前页（READ-22）：系统保存对话框确认路径与格式，导出原始分辨率。 */
  const saveCurrentPage = useCallback(async () => {
    if (!session || session.rawOnly) return;
    const fileName = defaultExportName(session.title, currentPage, "jpg");
    try {
      const { save } = await import("@tauri-apps/plugin-dialog");
      let defaultPath = fileName;
      try {
        const { pictureDir, join } = await import("@tauri-apps/api/path");
        defaultPath = await join(await pictureDir(), fileName);
      } catch {
        // 没有路径权限（浏览器模式）时只给文件名，由系统对话框决定目录
      }
      const picked = await save({
        defaultPath,
        filters: [
          { name: "JPEG", extensions: ["jpg", "jpeg"] },
          { name: "PNG", extensions: ["png"] },
          { name: "WebP（无损）", extensions: ["webp"] },
        ],
      });
      if (typeof picked !== "string") return;
      const format = exportFormatFromPath(picked);
      setExportPreset({
        mode: "save",
        range: String(currentPage),
        dir: directoryOf(picked),
        format,
        quality: 90,
        // 「保存当前页」导出原始页面；需要套用调整请在「导出页码范围…」里勾选
        applyFilters: false,
        naming: { kind: "exact", fileName: fileNameOf(picked) },
      });
    } catch {
      setError("保存对话框仅在桌面应用中可用");
    }
  }, [currentPage, session]);

  /** 「导出页码范围…」：默认范围 = 当前页，默认目录 = 当前漫画所在目录（若已知）。 */
  const openRangeExport = useCallback(() => {
    if (!session || session.rawOnly) return;
    const current = recent.find(
      (entry) => entry.title === session.title && entry.pageCount === session.pageCount,
    );
    setExportPreset({
      mode: "range",
      range: String(currentPage),
      dir: current ? directoryOf(current.path) : "",
      format: "jpg",
      quality: 90,
      applyFilters: false,
      naming: { kind: "pattern", prefix: exportNamePrefix(session.title) },
    });
  }, [currentPage, recent, session]);

  /** PDF 翻页（raw-only 会话）：改页码 + 800ms 防抖写回进度。 */
  const goToPdfPage = useCallback(
    (page: number) => {
      if (!session || pdfPageCount <= 0) return;
      const target = Math.min(Math.max(page, 1), pdfPageCount);
      setPdfPage(target);
      if (progressTimer.current) clearTimeout(progressTimer.current);
      progressTimer.current = setTimeout(() => {
        void ipc
          .setProgress(session.sessionId, target, false)
          .then(() => undefined)
          .catch(() => undefined);
      }, 800);
    },
    [ipc, pdfPageCount, session],
  );

  const toggleBookmark = useCallback(
    async (slot: number) => {
      if (!session || !spread) return;
      const current = session.bookmarks[slot] ?? -1;
      const page = spread.pages[0] ?? 1;
      try {
        const updated = await ipc.setBookmark(
          session.sessionId,
          slot,
          current === page ? null : page,
        );
        setSession(updated);
        setStatus(current === page ? `已清除书签 ${slot + 1}` : `已设置书签 ${slot + 1}`);
      } catch (cause) {
        setError(describeError(cause));
      }
    },
    [ipc, session, spread],
  );

  /** 阅读方向：LTR → +1，RTL → -1（←/→ 与空格都按这个方向翻页）。 */
  const forward = session?.layout.direction === "leftToRight" ? 1 : -1;

  /** 快捷键处理器（M4-9）：默认键位见 docs/07 第 5 节，可在「快捷键设置」里改。 */
  const shortcutHandlers = useMemo<ReaderShortcutHandlers>(
    () => ({
      pageNext: () => {
        if (!session) return;
        if (session.rawOnly) goToPdfPage(pdfPage + 1);
        else goToSpread(spreadIndex + forward);
      },
      pagePrev: () => {
        if (!session) return;
        if (session.rawOnly) goToPdfPage(pdfPage - 1);
        else goToSpread(spreadIndex - forward);
      },
      spreadFirst: () => {
        if (!session) return;
        if (session.rawOnly) goToPdfPage(1);
        else goToSpread(0);
      },
      spreadLast: () => {
        if (!session) return;
        if (session.rawOnly) goToPdfPage(pdfPageCount);
        else goToSpread(session.spreads.length - 1);
      },
      layoutToggle: () => void toggleMode(),
      continuousMode: () => void switchMode("continuous"),
      fitNext: () => setFit((value) => nextFit(value)),
      zoomIn: () => setZoom((value) => applyZoomDelta(value, 0.25)),
      zoomOut: () => setZoom((value) => applyZoomDelta(value, -0.25)),
      zoomReset: () => setZoom(1),
      themeCycle: () =>
        setTheme((value) =>
          value === "system" ? "dark" : value === "dark" ? "paper" : value === "paper" ? "light" : "system",
        ),
      fullscreen: () => void toggleFullscreen(),
      bookmark1: () => void toggleBookmark(0),
      bookmark2: () => void toggleBookmark(1),
      bookmark3: () => void toggleBookmark(2),
      thumbnailFlow: () => {
        if (!session || session.rawOnly) return;
        setThumbnailOpen((open) => !open);
      },
      magnifier: () => {
        if (!session || session.rawOnly) return;
        setMagnifier((current) => {
          if (current) {
            setMagnifierCursor(null);
            return null;
          }
          // 低内存模式：初始尺寸减半，并提示一次
          const base = memory?.degraded
            ? {
                ...DEFAULT_MAGNIFIER,
                width: DEFAULT_MAGNIFIER.width / 2,
                height: DEFAULT_MAGNIFIER.height / 2,
              }
            : DEFAULT_MAGNIFIER;
          if (memory?.degraded) setStatus("内存紧张：放大镜已使用较小尺寸");
          return base;
        });
      },
      magnifierBigger: () =>
        setMagnifier((current) =>
          current ? resizeMagnifier(current, MAGNIFIER_SIZE_STEP) : current,
        ),
      magnifierSmaller: () =>
        setMagnifier((current) =>
          current ? resizeMagnifier(current, -MAGNIFIER_SIZE_STEP) : current,
        ),
      magnifierZoomIn: () =>
        setMagnifier((current) =>
          current ? zoomMagnifier(current, MAGNIFIER_FACTOR_STEP) : current,
        ),
      magnifierZoomOut: () =>
        setMagnifier((current) =>
          current ? zoomMagnifier(current, -MAGNIFIER_FACTOR_STEP) : current,
        ),
      magnifierReset: () => setMagnifier(DEFAULT_MAGNIFIER),
      autoScrollToggle: () => {
        // 低性能模式禁用自动滚动（READ-21；可在设置里退出该模式）
        if (!isAutoScrollAllowed(autoScroll, lowPerformanceMode)) {
          setStatus("自动滚动在低性能模式下被禁用");
          return;
        }
        setAutoScrollRunning((running) => !running);
      },
      autoScrollFaster: () =>
        setAutoScroll((current) => ({ ...current, speed: adjustSpeed(current.speed, 0.5) })),
      autoScrollSlower: () =>
        setAutoScroll((current) => ({ ...current, speed: adjustSpeed(current.speed, -0.5) })),
      savePage: () => void saveCurrentPage(),
      exportRange: () => openRangeExport(),
      previousComic: () => void openAdjacent("previous"),
      nextComic: () => void openAdjacent("next"),
      shortcutEditor: () => setShortcutEditorOpen(true),
      settings: () => setSettingsOpen(true),
    }),
    [
      forward,
      goToPdfPage,
      goToSpread,
      memory?.degraded,
      openAdjacent,
      openRangeExport,
      pdfPage,
      pdfPageCount,
      saveCurrentPage,
      session,
      spreadIndex,
      switchMode,
      toggleBookmark,
      toggleFullscreen,
      toggleMode,
    ],
  );

  useReaderShortcuts({
    bindings: shortcuts,
    handlers: shortcutHandlers,
    // 没有会话，或正在编辑快捷键/设置时不分发（对话框要独占按键）
    enabled: session !== null && !shortcutEditorOpen && !settingsOpen,
  });

  // 视口尺寸 = 页面容器实测尺寸（工具栏/状态栏在全屏与否下高度不同，
  // 早前用 `innerHeight - 96` 估算：非全屏多减、全屏又白白少 96px，两种模式都填不满）
  useEffect(() => {
    const element = viewportRef.current;
    if (!element) return;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const commit = () => {
      const rect = element.getBoundingClientRect();
      if (rect.width < 1 || rect.height < 1) return;
      setViewport({ width: Math.round(rect.width), height: Math.round(rect.height) });
    };
    // 全屏切换/拖动窗口时 ResizeObserver 每帧回调：防抖到尺寸稳定后再换目标像素，
    // 否则每个动画中间尺寸都会换一次 comic:// URL（缓存全失效 + 一轮 600ms/页 的渲染）
    const update = () => {
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        commit();
      }, VIEWPORT_DEBOUNCE_MS);
    };
    commit();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", update);
      return () => {
        if (timer !== null) clearTimeout(timer);
        window.removeEventListener("resize", update);
      };
    }
    const observer = new ResizeObserver(update);
    observer.observe(element);
    return () => {
      if (timer !== null) clearTimeout(timer);
      observer.disconnect();
    };
  }, [session === null, fullscreen]);

  const onPageClick = (event: React.MouseEvent<HTMLDivElement>) => {
    if (!session) return;
    const bounds = event.currentTarget.getBoundingClientRect();
    const ratio = (event.clientX - bounds.left) / Math.max(1, bounds.width);
    const forward = session.layout.direction === "leftToRight" ? 1 : -1;
    goToSpread(ratio < 0.5 ? spreadIndex - forward : spreadIndex + forward);
  };

  return (
    <AppShell
      toolbar={
        fullscreen ? undefined : (
          <div
            data-testid="reader-toolbar"
            className={styles.toolbarRow}
            style={{
              opacity: chromeHidden ? 0 : 1,
              pointerEvents: chromeHidden ? "none" : "auto",
              transition: "opacity 200ms ease",
            }}
          >
          <strong>Comic Reader</strong>
          <ToolbarGroup>
            <ToolbarButton onClick={() => setRecentOpen((open) => !open)}>
              最近
            </ToolbarButton>
            <ToolbarButton onClick={() => void openViaDialog()}>选择文件…</ToolbarButton>
          </ToolbarGroup>
          <ToolbarField
            aria-label="漫画路径"
            placeholder="粘贴或拖入漫画路径，回车打开"
            value={pathInput}
            onChange={(event) => setPathInput(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") void openPath(pathInput);
            }}
          />
          <ToolbarButton shortcut="Enter" onClick={() => void openPath(pathInput)}>
            打开
          </ToolbarButton>
          <ToolbarGroup>
            <ToolbarButton
              disabled={!session}
              onClick={() =>
                session?.rawOnly ? goToPdfPage(pdfPage - 1) : goToSpread(spreadIndex - 1)
              }
            >
              ‹
            </ToolbarButton>
            <ToolbarButton
              disabled={!session}
              onClick={() =>
                session?.rawOnly ? goToPdfPage(pdfPage + 1) : goToSpread(spreadIndex + 1)
              }
            >
              ›
            </ToolbarButton>
          </ToolbarGroup>
          <ToolbarLabel>
            <span data-testid="spread-label">
              {session?.rawOnly
                ? pdfPageCount > 0
                  ? `PDF ${pdfPage}/${pdfPageCount}`
                  : "PDF 加载中…"
                : spread
                  ? spread.label
                  : "未打开漫画"}
            </span>
          </ToolbarLabel>
          <ToolbarGroup>
            {/* 版式用一个下拉表达三种模式（原来占三个按钮，见 docs/07 第 2 节） */}
            <select
              aria-label={t("reader.toolbar.layout")}
              className={styles.toolbarSelect}
              disabled={!session}
              value={session?.layout.mode ?? "single"}
              onChange={(event) => {
                const mode = event.target.value as "single" | "double" | "continuous";
                void switchMode(mode);
              }}
            >
              <option value="single">{t("reader.toolbar.layout_single")}</option>
              <option value="double">{t("reader.toolbar.layout_double")}</option>
              <option value="continuous">{t("reader.toolbar.layout_continuous")}</option>
            </select>
            <select
              aria-label={t("reader.toolbar.fit")}
              className={styles.toolbarSelect}
              disabled={!session}
              value={fit}
              onChange={(event) => setFit(event.target.value as FitMode)}
            >
              <option value="contain">{t("reader.toolbar.fit_contain")}</option>
              <option value="width">{t("reader.toolbar.fit_width")}</option>
              <option value="height">{t("reader.toolbar.fit_height")}</option>
              <option value="original">{t("reader.toolbar.fit_original")}</option>
            </select>
            {/* 低频动作统一收进「更多」：直接复用下面的按钮（处理器与快捷键提示不变） */}
            <ToolbarMenu label={t("reader.toolbar.more")} testId="reader-more">
            <ToolbarButton
              disabled={!session || session.rawOnly}
              title="逆时针旋转 90°（当前页）"
              onClick={() => {
                if (!session) return;
                const next = (pageRotation + 270) % 360;
                void ipc
                  .setRotation(session.sessionId, currentPage, next)
                  .then((updated) => {
                    setSession(updated);
                    setStatus(`第 ${currentPage} 页旋转 ${next}°`);
                  })
                  .catch((cause) => setError(describeError(cause)));
              }}
            >
              ↺ 旋转
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly}
              title="顺时针旋转 90°（当前页）"
              onClick={() => {
                if (!session) return;
                const next = (pageRotation + 90) % 360;
                void ipc
                  .setRotation(session.sessionId, currentPage, next)
                  .then((updated) => {
                    setSession(updated);
                    setStatus(`第 ${currentPage} 页旋转 ${next}°`);
                  })
                  .catch((cause) => setError(describeError(cause)));
              }}
            >
              ↻
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly || pageRotation === 0}
              title="把当前页的旋转应用到全部页"
              onClick={() => {
                if (!session) return;
                void ipc
                  .setRotation(session.sessionId, null, pageRotation)
                  .then((updated) => {
                    setSession(updated);
                    setStatus(`全部页旋转 ${pageRotation}°`);
                  })
                  .catch((cause) => setError(describeError(cause)));
              }}
            >
              应用到全部页
            </ToolbarButton>
            <ToolbarButton
              disabled={!session}
              shortcut="⇧⌘↓"
              title={
                autoScrollRunning
                  ? `自动滚动中（${autoScroll.direction} · ${autoScroll.speed}×）`
                  : `自动滚动（方向 ${autoScroll.direction} · ${autoScroll.speed}×）`
              }
              onClick={() => {
                if (!isAutoScrollAllowed(autoScroll, lowPerformanceMode)) {
                  setStatus("自动滚动在低性能模式下被禁用");
                  return;
                }
                if (autoScrollRunning) {
                  setAutoScrollRunning(false);
                  return;
                }
                setAutoScroll((current) => ({
                  ...current,
                  direction: nextDirection(current.direction),
                }));
                setAutoScrollRunning(true);
              }}
            >
              {`自动滚动 ${autoScrollRunning ? "开" : "关"} ${autoScroll.speed}×`}
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly}
              shortcut="⌘F"
              onClick={() => setThumbnailOpen((open) => !open)}
            >
              {thumbnailOpen ? "缩略图流关" : "缩略图流"}
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly}
              onClick={() => {
                const next: ThumbnailPreset = thumbnailPreset === "stripe" ? "overlapped" : "stripe";
                setThumbnailPreset(next);
                void ipc.settingsSet("thumbnailFlowPreset", next).catch(() => undefined);
              }}
            >
              {`预设：${thumbnailPreset === "stripe" ? "条纹" : "叠层"}`}
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly}
              title="条漫模式（READ-28：整页按宽度适配、页间无间距、长图切片）"
              onClick={() => {
                const next: ContinuousMode = continuousMode === "webtoon" ? "normal" : "webtoon";
                setContinuousMode(next);
                void ipc.settingsSet("continuousMode", next).catch(() => undefined);
                if (next === "webtoon") {
                  void switchMode("continuous").then(() =>
                    setStatus("条漫模式：按宽度适配、页间无间距、长图自动切片"),
                  );
                } else {
                  setStatus("已退出条漫模式");
                }
              }}
            >
              {continuousMode === "webtoon" ? "条漫模式开" : "条漫模式"}
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly}
              onClick={() => setFiltersPanelOpen((open) => !open)}
            >
              {filtersPanelOpen ? "调整开" : "图像调整"}
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly}
              shortcut="⌘Y"
              onClick={() => {
                if (magnifier) {
                  setMagnifier(null);
                  setMagnifierCursor(null);
                } else {
                  setMagnifier(DEFAULT_MAGNIFIER);
                }
              }}
            >
              {magnifier ? "放大镜开" : "放大镜"}
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly}
              shortcut="⌘S"
              title="保存当前页（原始分辨率）"
              onClick={() => void saveCurrentPage()}
            >
              保存当前页
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || session.rawOnly}
              title="导出页码范围…（如 5-12 或 1,3,5-9）"
              onClick={openRangeExport}
            >
              导出页码范围…
            </ToolbarButton>
            <ToolbarButton
              title="快捷键设置（M4-9）"
              onClick={() => setShortcutEditorOpen(true)}
            >
              快捷键…
            </ToolbarButton>
            </ToolbarMenu>
            <ToolbarButton
              disabled={!session || !queue?.hasPrevious}
              shortcut="⇧⌘←"
              title={queue?.previousTitle ? `上一部：${queue.previousTitle}` : "上一部漫画"}
              onClick={() => void openAdjacent("previous")}
            >
              上一部
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || !queue?.hasNext}
              shortcut="⇧⌘→"
              title={queue?.nextTitle ? `下一部：${queue.nextTitle}` : "下一部漫画"}
              onClick={() => void openAdjacent("next")}
            >
              下一部
            </ToolbarButton>
          </ToolbarGroup>
          <ToolbarGroup>
            <ToolbarButton
              disabled={!session}
              onClick={() => setZoom((value) => applyZoomDelta(value, -0.25))}
            >
              −
            </ToolbarButton>
            <ToolbarLabel>
              <span data-testid="zoom-label">{`${Math.round(zoom * 100)}%`}</span>
            </ToolbarLabel>
            <ToolbarButton
              disabled={!session}
              onClick={() => setZoom((value) => applyZoomDelta(value, 0.25))}
            >
              +
            </ToolbarButton>
          </ToolbarGroup>
          <ToolbarGroup>
            <ToolbarButton shortcut="F11" onClick={() => void toggleFullscreen()}>
              全屏
            </ToolbarButton>
            <ToolbarButton onClick={() => setTheme(theme === "dark" ? "paper" : "dark")}>
              {`主题：${theme}`}
            </ToolbarButton>
          </ToolbarGroup>
        </div>
        )
      }
      statusBar={
        // 全屏时不要状态栏：阅读区吃掉整块高度（docs/07 第 2 节）
        fullscreen ? undefined : (
        <>
          <span data-testid="status-message">{status}</span>
          <span>
            {session
              ? `${session.pageCount} 页 · ${session.layout.mode === "double" ? "双页" : "单页"}`
              : backendVersion}
          </span>
        </>
        )
      }
    >
      <div
        ref={viewportRef}
        onWheel={() => {
          if (autoScrollRunning) {
            setAutoScrollRunning(false);
            setStatus("滚轮已暂停自动滚动（⇧⌘↓ 继续）");
          }
        }}
        style={{
          // 容器交给 flex 撑满可用高度（工具栏/状态栏高度变化时自动跟随），
          // 实测尺寸只用于给图片请求"够用"的像素与 maxWidth/maxHeight
          flex: "1 1 auto",
          // AppShell 的 <main> 不是 flex 容器，`flex:1` 在这里不生效：
          // 必须显式 height:100% 才能拿到整块可用高度（否则容器只有内容高度，
         width: "100%",
          height: "100%",
          minHeight: 0,
          margin: "0 auto",
          display: "flex",
          alignItems: "center",
          justifyContent: "center",
          padding: 12,
          overflow: "hidden",
          background: "var(--cs-reader-bg)",
        }}
        onClick={onPageClick}
        role="presentation"
        data-testid="reader-viewport"
        data-low-performance={lowPerformanceMode ? "true" : undefined}
        onMouseMove={(event) => {
          if (!magnifier || !session || session.rawOnly) return;
          const image = event.currentTarget.querySelector("img[data-testid='page-image']");
          if (!(image instanceof HTMLImageElement)) return;
          const rect = image.getBoundingClientRect();
          const point = cursorToSource(
            { x: event.clientX, y: event.clientY },
            { left: rect.left, top: rect.top, width: rect.width, height: rect.height },
            currentPageSize,
          );
          if (point) {
            setMagnifierCursor({
              clientX: event.clientX,
              clientY: event.clientY,
              source: point,
            });
          }
        }}
        onMouseLeave={() => setMagnifierCursor(null)}
      >
        {/* 全屏模式：内容最大化，只保留一条随鼠标出现、2.5 s 后自动隐藏的悬浮条 */}
        {fullscreen ? (
          <div
            className={styles.fullscreenBar}
            data-testid="reader-fullscreen-bar"
            style={{
              opacity: chromeHidden ? 0 : 1,
              pointerEvents: chromeHidden ? "none" : "auto",
            }}
            onClick={(event) => event.stopPropagation()}
          >
            <ToolbarButton
              disabled={!session}
              onClick={() =>
                session?.rawOnly ? goToPdfPage(pdfPage - 1) : goToSpread(spreadIndex - 1)
              }
            >
              ‹
            </ToolbarButton>
            <span className={styles.fullscreenLabel}>
              {spread?.label ?? (session?.rawOnly ? `PDF ${pdfPage}` : "—")}
            </span>
            <ToolbarButton
              disabled={!session}
              onClick={() =>
                session?.rawOnly ? goToPdfPage(pdfPage + 1) : goToSpread(spreadIndex + 1)
              }
            >
              ›
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || !queue?.hasPrevious}
              onClick={() => void openAdjacent("previous")}
            >
              上一部
            </ToolbarButton>
            <ToolbarButton
              disabled={!session || !queue?.hasNext}
              onClick={() => void openAdjacent("next")}
            >
              下一部
            </ToolbarButton>
            <ToolbarButton shortcut="F11" onClick={() => void toggleFullscreen()}>
              {t("reader.fullscreen.exit")}
            </ToolbarButton>
          </div>
        ) : null}
        {recentOpen ? (
          <div className={styles.recentPanel} onClick={(event) => event.stopPropagation()}>
            <div className={styles.recentTitle}>最近打开</div>
            {recent.length === 0 ? (
              <p className={styles.emptyHint}>还没有记录</p>
            ) : (
              recent.map((entry) => (
                <button
                  key={`${entry.hash}-${entry.openedAt}`}
                  type="button"
                  className={styles.recentItem}
                  onClick={() => {
                    setRecentOpen(false);
                    void openPath(entry.path);
                  }}
                  title={entry.path}
                >
                  {entry.title}
                  <span className={styles.recentMeta}>
                    {` · ${entry.currentPage}/${entry.pageCount}`}
                  </span>
                </button>
              ))
            )}
          </div>
        ) : null}

        {session?.rawOnly ? (
          <PdfView
            rawUrl={`comic://raw/${encodeURIComponent(session.key)}`}
            page={pdfPage}
            onDocumentLoaded={(count) => {
              setPdfPageCount(count);
              setStatus(`已打开 PDF《${session.title}》 · ${count} 页`);
            }}
            onRendered={() => setLoading(false)}
          />
        ) : memory?.degraded ? (
          <div className={styles.memoryBanner} data-testid="memory-banner">
            {`内存接近上限：交付缓存 ${(memory.cacheBytes / 1024 / 1024).toFixed(0)} / ${(
              memory.capacityBytes /
              1024 /
              1024
            ).toFixed(0)} MB（已暂停预取）`}
            <button
              type="button"
              className={styles.memoryAction}
              onClick={() => {
                void (async () => {
                  await ipc.clearReaderCache();
                  setMemory(await ipc.memoryInfo());
                })();
              }}
            >
              释放缓存
            </button>
          </div>
        ) : null}
        {session && !session.rawOnly && atLastSpread && queue?.hasNext && !nextHintDismissed ? (
          <div className={styles.endBanner} data-testid="next-comic-hint">
            {`已到末尾 · 下一部：${queue.nextTitle ?? "未知"}${
              nextHintArmed ? "（再按一次 → 继续）" : ""
            }`}
            <button
              type="button"
              className={styles.memoryAction}
              onClick={() => void openAdjacent("next")}
            >
              打开下一部
            </button>
            <button
              type="button"
              className={styles.memoryAction}
              aria-label="关闭下一部提示"
              onClick={() => setNextHintDismissed(true)}
            >
              ×
            </button>
          </div>
        ) : null}
        {problems.length > 0 ? (
          <button
            type="button"
            className={styles.problemBanner}
            data-testid="problem-banner"
            onClick={() => {
              setProblemsOpen(true);
              if (session) void refreshProblems(session.sessionId);
            }}
          >
            {`检测到 ${problems.length} 页问题（点击查看）`}
          </button>
        ) : null}
        {/* 错误只做横幅提示、不能替换阅读区：早前这里是 `error ? 提示 : 页面` 的三元分支，非致命错误一出现整页漫画就被一行文字顶掉（2026-09-27 修） */}
        {error ? (
          <p data-testid="reader-error" className={styles.errorText}>
            {error}
          </p>
        ) : null}
        {session && session.layout.mode === "continuous" ? (
          <ContinuousView
            state={session}
            pageCount={session.pageCount}
            sizes={pageInfo}
            currentPage={session.currentPage}
            filters={filtersSignature}
            scaling={imageScaling}
            vsync={imageVsync}
            webtoon={continuousMode === "webtoon"}
            onScrollActivity={handleScrollActivity}
            onVisiblePage={(page) => {
              if (session.currentPage === page) return;
              if (progressTimer.current) clearTimeout(progressTimer.current);
              progressTimer.current = setTimeout(() => {
                void ipc
                  .setProgress(session.sessionId, page, false)
                  .then((updated) => setSession(updated))
                  .catch(() => undefined);
              }, 800);
            }}
          />
        ) : session && !session.rawOnly && imageUrl ? (
          <img
            data-testid="page-image"
            src={imageUrl}
            alt={spread?.label ?? "页面"}
            onLoad={(event) => {
              const image = event.currentTarget;
              setLoading(false);
              setShownUrl(imageUrl);
              const { naturalWidth, naturalHeight } = image;
              // 记录实际显示框尺寸：0×0 或超出容器说明是布局问题而非渲染问题
              const box = image.getBoundingClientRect();
              void ipc.log(
                "info",
                `页面已渲染 原始=${naturalWidth}x${naturalHeight} 显示框=${Math.round(box.width)}x${Math.round(box.height)} 可见=${image.offsetParent !== null}`,
              );
            }}
            onError={() => {
              setLoading(false);
              // 渲染失败也算「这一屏结束了」，否则预取会被一直挡住
              setShownUrl(imageUrl);
              setError("页面加载失败（图片未能从 comic:// 取回）");
              // 登记为文件问题并刷新面板数据（READ-30）
              void refreshProblems(session.sessionId);
              void ipc.log("error", `页面图片加载失败 · ${imageUrl ?? ""}`);
            }}
            style={{
              maxWidth: Math.max(300, viewport.width - READER_PAGE_INSET),
              maxHeight: Math.max(200, viewport.height - READER_PAGE_INSET),
              width: "auto",
              height: "auto",
              objectFit: "contain",
              borderRadius: 4,
              boxShadow: "0 6px 24px rgb(0 0 0 / 35%)",
            }}
          />
        ) : (
          <div className={styles.emptyCard}>
            <p className={styles.emptyTitle}>还没有打开漫画</p>
            <p className={styles.emptyHint}>
              把 CBZ / ZIP / CBR / CB7 / 图片目录拖进这个窗口，
              <br />
              或点上方"选择文件…"；点"最近"可以继续读过的书。
            </p>
          </div>
        )}
        {thumbnailOpen && session && !session.rawOnly ? (
          <ThumbnailStrip
            state={session}
            currentPage={currentPage}
            preset={thumbnailPreset}
            software={thumbnailSoftware || lowPerformanceMode}
            filters={filtersSignature}
            onJump={(page) => goToSpread(spreadIndexOfPage(page, session.spreads))}
            onClose={() => setThumbnailOpen(false)}
            onToggleSoftware={() => {
              const next = !thumbnailSoftware;
              setThumbnailSoftware(next);
              void ipc.settingsSet("thumbnailFlowSoftware", next).catch(() => undefined);
            }}
          />
        ) : null}
        {filtersPanelOpen && session && !session.rawOnly ? (
          <FiltersPanel
            filters={filters}
            onChange={(next, dragging) => {
              setFilters(next);
              setFiltersDragging(dragging);
            }}
            onReset={() => {
              setFilters(DEFAULT_FILTERS);
              setFiltersDragging(false);
            }}
            onSetDefault={() => {
              void ipc
                .settingsSet("imageFiltersDefault", encodeFilters(filters))
                .then(() => setStatus("已把当前调整设为新漫画的默认值"))
                .catch((cause) => setError(describeError(cause)));
            }}
            onClose={() => setFiltersPanelOpen(false)}
          />
        ) : null}
        {magnifier && magnifierCursor && session && !session.rawOnly ? (
          <Magnifier
            state={session}
            page={currentPage}
            spec={magnifier}
            sourcePoint={magnifierCursor.source}
            placement={magnifierPlacement(
              { x: magnifierCursor.clientX, y: magnifierCursor.clientY },
              magnifier,
              { width: window.innerWidth, height: window.innerHeight },
            )}
            filters={filtersSignature}
          />
        ) : null}
        {exportPreset && session && !session.rawOnly ? (
          <ExportPagesDialog
            ipc={ipc}
            session={session}
            namePrefix={exportNamePrefix(session.title)}
            preset={exportPreset}
            onClose={() => setExportPreset(null)}
            onStatus={setStatus}
          />
        ) : null}
        {shortcutEditorOpen ? (
          <ShortcutEditor
            actions={READER_SHORTCUTS}
            value={shortcuts}
            onSave={(map) => {
              setShortcuts(map);
              setShortcutEditorOpen(false);
              void ipc
                .settingsSet("shortcuts", serializeShortcutMap(READER_SHORTCUTS, map))
                .then(() => setStatus("快捷键已保存"))
                .catch((cause) => setError(describeError(cause)));
            }}
            onClose={() => setShortcutEditorOpen(false)}
          />
        ) : null}
        {problemsOpen && session ? (
          <ProblemsPanel
            fileName={session.title}
            problems={problems}
            onSkip={skipProblem}
            onClose={() => setProblemsOpen(false)}
            onStatus={setStatus}
          />
        ) : null}
        {settingsOpen ? (
          <SettingsPanel
            ipc={ipc}
            values={{
              themeMode: theme,
              backgroundColor,
              prefetchPages,
              memoryBudgetMb,
              pageCacheMb,
              imageFiltersDefault: filtersDefault,
              imageScaling,
              imageVsync,
              lowPerformanceMode,
              externalArchiveFallback,
              continuousMode,
              thumbnailFlowSoftware: thumbnailSoftware,
              thumbnailFlowPreset: thumbnailPreset,
            }}
            onChange={applySettingChange}
            onOpenShortcuts={() => {
              setSettingsOpen(false);
              setShortcutEditorOpen(true);
            }}
            onClose={() => setSettingsOpen(false)}
            onStatus={setStatus}
          />
        ) : null}
        {loading && imageUrl && continuousMode !== "webtoon" ? (
          <span data-testid="loading" className={styles.loadingPill}>
            {`正在渲染 ${spread?.label ?? "页面"}…（首次打开每页需 1–5 秒）`}
          </span>
        ) : null}
      </div>
    </AppShell>
  );
}
