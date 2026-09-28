// 开发期性能探针（`VITE_PERF_PROBE=1` 时启用，见 docs/08 的 M3 性能门槛）。
//
// 数据来源：真实渲染后的 DOM 与 rAF 帧间隔；输出 `console.info("[perf] …")`，
// 由 Vite 开发服务器转发到终端（Tauri WebView 的 console 也会被转发）。
// 生产构建里 `isPerfProbeEnabled()` 为 false，不产生任何副作用。

const SCROLL_SAMPLE_MS = 3_000;
const SCROLL_PIXELS_PER_FRAME = 24;
/** 等待首屏出现的轮询间隔与上限（大库启动要先扫描/查询）。 */
const POLL_INTERVAL_MS = 250;
const MAX_POLLS = 80;

export function isPerfProbeEnabled(): boolean {
  return import.meta.env.VITE_PERF_PROBE === "1";
}

type ProbeLogger = (message: string) => void;

/** 把探针结果写进固定面板（浏览器里可直接查看；仅探针启用时存在）。 */
function showReport(message: string): void {
  let panel = document.querySelector<HTMLElement>('[data-testid="perf-report"]');
  if (!panel) {
    panel = document.createElement("pre");
    panel.dataset["testid"] = "perf-report";
    panel.style.cssText =
      "position:fixed;right:8px;bottom:8px;z-index:99;max-width:60vw;margin:0;padding:8px 10px;border:1px solid #888;border-radius:8px;background:rgba(20,20,20,.82);color:#eee;font-size:11px;line-height:1.5;white-space:pre-wrap";
    document.body.appendChild(panel);
  }
  panel.textContent = panel.textContent ? `${panel.textContent}\n${message}` : message;
}

function report(logger: ProbeLogger, message: string): void {
  // 探针只在 VITE_PERF_PROBE=1 时运行；用 console.warn 以便 Vite/浏览器都转发（eslint 允许 warn/error）
  console.warn(message);
  showReport(message);
  logger(message);
}

/** 等首屏出现后采样：首屏耗时、卡片/树 DOM 数量、3 秒滚动帧率、目录树展开耗时。 */
export function startPerfProbe(logger: ProbeLogger): void {
  if (!isPerfProbeEnabled()) return;
  const mountedAt = performance.now();
  const waitForGrid = (attempt: number) => {
    const grid = document.querySelector<HTMLElement>('[data-testid="comic-grid"]');
    const cards = document.querySelectorAll('[data-testid="comic-card"]').length;
    if (cards === 0 && attempt < MAX_POLLS) {
      window.setTimeout(() => waitForGrid(attempt + 1), POLL_INTERVAL_MS);
      return;
    }
    const treeRows = document.querySelectorAll('[data-testid="folder-item"]').length;
    report(
      logger,
      `[perf] 首屏就绪 ${Math.round(performance.now() - mountedAt)} ms（等待 ${attempt} 次轮询）；卡片 DOM ${cards} 个；树行 DOM ${treeRows} 个`,
    );
    measureScroll(grid, logger, "冷");
    // 冷启动的 JIT/布局成本会被算进第一轮：5 秒后再采一轮“热”帧率
    window.setTimeout(() => measureScroll(grid, logger, "热"), SCROLL_SAMPLE_MS + 2_000);
    measureTreeExpand(logger);
  };
  waitForGrid(0);
}

/** 连续滚动 3 秒并统计帧间隔（平均帧率与 p95 帧耗时）。 */
function measureScroll(element: HTMLElement | null, logger: ProbeLogger, phase: string): void {
  if (!element) return;
  const frameDurations: number[] = [];
  let previous = performance.now();
  const startedAt = previous;
  let finished = false;
  const finish = () => {
    if (finished) return;
    finished = true;
    const elapsed = performance.now() - startedAt;
    const seconds = Math.max(elapsed / 1000, 0.001);
    const fps = frameDurations.length / seconds;
    const sorted = [...frameDurations].sort((left, right) => left - right);
    const p95 = sorted[Math.floor(sorted.length * 0.95)] ?? 0;
    report(
      logger,
      `[perf] 滚动（${phase}）${Math.round(elapsed)} ms：帧数 ${frameDurations.length}；平均 ${fps.toFixed(1)} fps；p95 帧耗时 ${p95.toFixed(1)} ms；滚动位移 ${Math.round(element.scrollTop)} px`,
    );
  };
  // rAF 在窗口被遮挡时可能被浏览器节流：加一个定时兜底，至少把已采到的帧数报出来
  window.setTimeout(finish, SCROLL_SAMPLE_MS + 1_500);
  report(logger, `[perf] 开始滚动采样（${phase}）`);
  const step = (now: number) => {
    if (finished) return;
    frameDurations.push(now - previous);
    previous = now;
    element.scrollTop += SCROLL_PIXELS_PER_FRAME;
    const elapsed = now - startedAt;
    if (elapsed < SCROLL_SAMPLE_MS) {
      requestAnimationFrame(step);
      return;
    }
    finish();
  };
  requestAnimationFrame(step);
}

/** 展开第一个目录并测量到下一次绘制的时间（10,000 节点树的目标场景）。 */
function measureTreeExpand(logger: ProbeLogger): void {
  const toggle = document.querySelector<HTMLButtonElement>(
    '[data-testid="folder-tree"] [data-testid^="folder-toggle-"]:not(:disabled)',
  );
  if (!toggle) return;
  const startedAt = performance.now();
  toggle.click();
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      report(logger, `[perf] 目录树展开 ${Math.round(performance.now() - startedAt)} ms`);
    });
  });
}
