// 阅读视图的纯逻辑（可单测）：屏划分查询、翻页、comic:// URL 构造。
import type { ReaderStateDto } from "@comic-suite/ipc";

export interface SpreadView {
  index: number;
  pages: number[];
  label: string;
}

export interface TargetSize {
  width: number;
  height: number;
}

/** 适配模式（对应 docs/06 READ-08）。 */
export type FitMode = "contain" | "width" | "height" | "original";
/** 主题（对应 docs/06 READ-24 / docs/07 第 6 节）。 */
export type ThemeMode = "system" | "light" | "dark" | "paper";

/** 缩放上限（超过后请求瓦片裁剪，见 docs/04 第 6 节）。 */
export const TILE_ZOOM_THRESHOLD = 1.2;
export const MAX_ZOOM = 8;
export const MIN_ZOOM = 0.5;
/** 单次请求的最大像素边长（与服务端 MAX_DIMENSION 一致）。 */
export const MAX_TARGET_PIXELS = 8192;
/** 页码范围非法时的提示文案（READ-22：范围非法 → 提示正确格式）。 */
export const RANGE_HINT = "页码范围非法（示例：5-12 或 1,3,5-9）";
/** 单张交付图的最大输出像素边长（与 `docs/02` 第 5.1 节的 8192 上限一致）。 */
export const MAX_DELIVER_PIXELS = 8192;
/**
 * 交付尺寸量化步长（设备像素）。
 *
 * `comic://` 的交付缓存以完整 URL（含 `w`/`h`）为键，尺寸差 1–2 px 就会全部失效：
 * 拖动窗口或全屏切换时每个中间尺寸都会触发新一轮渲染（实测 640 ms/页 × 3 页）。
 * 把目标尺寸向上取整到 256 设备像素（dpr=2 时约 128 CSS px）后，
 * 小幅变化与动画中间帧都复用同一条缓存，代价是交付图最多大约一档（~12%）。
 */
export const TARGET_SIZE_STEP = 256;
/** 条漫切片高度（READ-28：每片 2048 px）。 */
export const WEBTOON_SLICE_HEIGHT = 2048;
/** 源图高于此值时强制切片（READ-28）。 */
export const WEBTOON_FORCE_SLICE_SOURCE_HEIGHT = 30000;

/** 计算一屏请求的目标像素尺寸。 */
export function targetForFit(
  fit: FitMode,
  viewport: TargetSize,
  pageSize: TargetSize | null,
  zoom: number,
): TargetSize {
  const safeZoom = Math.min(Math.max(zoom, MIN_ZOOM), MAX_ZOOM);
  const width = Math.max(1, viewport.width) * safeZoom;
  const height = Math.max(1, viewport.height) * safeZoom;
  if (fit === "original" && pageSize) {
    return {
      width: Math.min(MAX_TARGET_PIXELS, pageSize.width),
      height: Math.min(MAX_TARGET_PIXELS, pageSize.height),
    };
  }
  if (fit === "width") {
    const scale = pageSize ? width / pageSize.width : 1;
    const scaledHeight = pageSize ? pageSize.height * scale : height;
    return {
      width: Math.min(MAX_TARGET_PIXELS, Math.round(width)),
      height: Math.min(MAX_TARGET_PIXELS, Math.round(scaledHeight)),
    };
  }
  if (fit === "height") {
    const scale = pageSize ? height / pageSize.height : 1;
    const scaledWidth = pageSize ? pageSize.width * scale : width;
    return {
      width: Math.min(MAX_TARGET_PIXELS, Math.round(scaledWidth)),
      height: Math.min(MAX_TARGET_PIXELS, Math.round(height)),
    };
  }
  return {
    width: Math.min(MAX_TARGET_PIXELS, Math.round(width)),
    height: Math.min(MAX_TARGET_PIXELS, Math.round(height)),
  };
}

/** 把目标像素尺寸向上量化到 [`TARGET_SIZE_STEP`] 的整数倍（见该常量的注释）。 */
export function quantizeTarget(size: TargetSize, step = TARGET_SIZE_STEP): TargetSize {
  const safeStep = Math.max(1, Math.floor(step));
  const round = (value: number): number => {
    const safe = Math.max(1, Math.min(MAX_TARGET_PIXELS, Math.round(value)));
    return Math.min(MAX_TARGET_PIXELS, Math.ceil(safe / safeStep) * safeStep);
  };
  return { width: round(size.width), height: round(size.height) };
}

/** 缩放后的倍率应用（键盘/滑杆共用）。 */
export function applyZoomDelta(zoom: number, delta: number): number {
  return Math.min(Math.max(zoom + delta, MIN_ZOOM), MAX_ZOOM);
}

/** 适配模式轮换：整页 → 宽度 → 高度 → 原始。 */
export function nextFit(fit: FitMode): FitMode {
  const order: FitMode[] = ["contain", "width", "height", "original"];
  return order[(order.indexOf(fit) + 1) % order.length] ?? "contain";
}

/** 旋转参数（READ-10）：0 不附加，其余追加 `&r=`。 */
export function rotationParam(degrees: number | undefined): string {
  return degrees && degrees % 360 !== 0 ? `&r=${degrees % 360}` : "";
}

/** 当前页生效的旋转角度：逐页覆盖优先（READ-10）。 */
export function rotationForPage(
  state: ReaderStateDto,
  page: number,
): number {
  const override = state.pageRotations?.[page];
  if (typeof override === "number") return override;
  return state.rotation ?? 0;
}

/** 图像调整参数（READ-19）：空串表示不附加 `g=`。 */
export function filtersParam(filters: string | undefined): string {
  return filters && filters.length > 0 ? `&g=${filters}` : "";
}

/** 预览尺寸：拖动滑杆时限制到 ≤1200px（READ-19：防抖 + 低分辨率预览）。 */
export function previewTarget(target: TargetSize, maxPixels = 1200): TargetSize {
  const scale = Math.min(1, maxPixels / Math.max(target.width, target.height, 1));
  return {
    width: Math.max(1, Math.round(target.width * scale)),
    height: Math.max(1, Math.round(target.height * scale)),
  };
}

/** 高倍缩放时改用瓦片裁剪：请求整页在 `scale` 下的区域（服务端按原始像素裁剪）。 */
export function tileUrlForPage(
  state: ReaderStateDto,
  page: number,
  pageSize: TargetSize | null,
  zoom: number,
  filters = "",
  rotation = 0,
): string {
  const key = encodeURIComponent(state.key);
  const scale = Math.min(Math.max(zoom, MIN_ZOOM), MAX_ZOOM);
  const width = Math.min(
    MAX_TARGET_PIXELS,
    Math.round((pageSize?.width ?? 1600) * scale),
  );
  const height = Math.min(
    MAX_TARGET_PIXELS,
    Math.round((pageSize?.height ?? 2400) * scale),
  );
  return `comic://tile/${key}/${page}?x=0&y=0&w=${width}&h=${height}&scale=${scale}${filtersParam(filters)}${rotationParam(rotation)}`;
}

/** 连续滚动模式的页 URL（按宽度适配）。 */
export function continuousPageUrl(
  state: ReaderStateDto,
  page: number,
  width: number,
  filters = "",
  rotation = 0,
): string {
  const key = encodeURIComponent(state.key);
  return `comic://page/${key}/${page}?w=${Math.max(1, Math.round(width))}&h=1&fit=width${filtersParam(filters)}${rotationParam(rotation)}`;
}

/** 页码（1 起）所在的屏索引；越界时回退到 0。 */
export function spreadIndexOfPage(page: number, spreads: number[][]): number {
  const index = spreads.findIndex((spread) => spread.includes(page));
  return index >= 0 ? index : 0;
}

/** 屏标签：`第 3 页` / `第 2–3 页`。 */
export function spreadLabel(pages: number[]): string {
  if (pages.length === 0) return "—";
  if (pages.length === 1) return `第 ${pages[0]} 页`;
  return `第 ${pages[0]}–${pages[pages.length - 1]} 页`;
}

/** 当前屏视图。 */
export function currentSpread(state: ReaderStateDto, index: number): SpreadView {
  const clamped = Math.min(Math.max(0, index), Math.max(0, state.spreads.length - 1));
  const pages = state.spreads[clamped] ?? [];
  return { index: clamped, pages, label: spreadLabel(pages) };
}

/** 相对当前屏移动 `delta`，并钳制在范围内。 */
export function moveSpread(state: ReaderStateDto, index: number, delta: number): number {
  const last = Math.max(0, state.spreads.length - 1);
  return Math.min(Math.max(0, index + delta), last);
}

/** 构造 `comic://` 请求地址（见 docs/02 第 5.1 节）。 */
export function spreadUrl(
  state: ReaderStateDto,
  pages: number[],
  target: TargetSize,
  quality = 88,
  filters = "",
  rotation = 0,
): string {
  const key = encodeURIComponent(state.key);
  const width = Math.max(1, Math.round(target.width));
  const height = Math.max(1, Math.round(target.height));
  if (pages.length >= 2) {
    return `comic://spread/${key}/${pages[0]}/${pages[1]}?w=${width}&h=${height}&fit=contain&q=${quality}${filtersParam(filters)}${rotationParam(rotation)}`;
  }
  return `comic://page/${key}/${pages[0] ?? 1}?w=${width}&h=${height}&fit=contain&q=${quality}${filtersParam(filters)}${rotationParam(rotation)}`;
}

/** 是否已是最后一屏。 */
export function isLastSpread(state: ReaderStateDto, index: number): boolean {
  return index >= state.spreads.length - 1;
}

/** 是否已是第一屏。 */
export function isFirstSpread(index: number): boolean {
  return index <= 0;
}

/** 放大镜规格（READ-20：矩形/圆形、尺寸与倍数可调）。 */
export interface MagnifierSpec {
  /** 显示宽度（px）。 */
  width: number;
  /** 显示高度（px）。 */
  height: number;
  /** 放大倍数。 */
  factor: number;
  shape: "rect" | "circle" | "ring";
}

export const MAGNIFIER_MIN_SIZE = 120;
export const MAGNIFIER_MAX_SIZE = 420;
export const MAGNIFIER_SIZE_STEP = 40;
export const MAGNIFIER_MIN_FACTOR = 1.5;
export const MAGNIFIER_MAX_FACTOR = 8;
export const MAGNIFIER_FACTOR_STEP = 0.5;

/** 默认：矩形 220×160、2 倍（docs/06 READ-20）。 */
export const DEFAULT_MAGNIFIER: MagnifierSpec = {
  width: 220,
  height: 160,
  factor: 2,
  shape: "rect",
};

/** 按比例缩放尺寸（`[` / `]`），并夹在上下限内。 */
export function resizeMagnifier(spec: MagnifierSpec, delta: number): MagnifierSpec {
  const width = Math.min(Math.max(spec.width + delta, MAGNIFIER_MIN_SIZE), MAGNIFIER_MAX_SIZE);
  const ratio = spec.height / spec.width;
  return { ...spec, width, height: Math.max(1, Math.round(width * ratio)) };
}

/** 调整倍数（`⌥[` / `⌥]`），步进 0.5，范围 1.5–8。 */
export function zoomMagnifier(spec: MagnifierSpec, delta: number): MagnifierSpec {
  const factor = Math.min(
    Math.max(spec.factor + delta, MAGNIFIER_MIN_FACTOR),
    MAGNIFIER_MAX_FACTOR,
  );
  return { ...spec, factor: Math.round(factor * 2) / 2 };
}

/**
 * 放大镜图片 URL：以 `sourcePoint`（原始像素坐标）为中心取窗口，按 `factor` 放大。
 *
 * 后端 `render_tile` 的 x/y 是“缩放后坐标系”，即源坐标 × scale，因此这里直接乘 factor。
 */
export function magnifierTileUrl(
  state: ReaderStateDto,
  page: number,
  sourcePoint: { x: number; y: number },
  spec: MagnifierSpec,
  filters = "",
  rotation = 0,
): string {
  const key = encodeURIComponent(state.key);
  const x = Math.max(0, Math.round(sourcePoint.x * spec.factor - spec.width / 2));
  const y = Math.max(0, Math.round(sourcePoint.y * spec.factor - spec.height / 2));
  return `comic://tile/${key}/${page}?x=${x}&y=${y}&w=${spec.width}&h=${spec.height}&scale=${spec.factor}&q=92${filtersParam(filters)}${rotationParam(rotation)}`;
}

/** 放大镜左上角位置：跟随光标，越界时向另一侧翻转（READ-20）。 */
export function magnifierPlacement(
  cursor: { x: number; y: number },
  spec: MagnifierSpec,
  viewport: { width: number; height: number },
  offset = 16,
): { left: number; top: number; flippedX: boolean; flippedY: boolean } {
  const fitsRight = cursor.x + offset + spec.width <= viewport.width;
  const fitsBelow = cursor.y + offset + spec.height <= viewport.height;
  const left = fitsRight ? cursor.x + offset : Math.max(0, cursor.x - offset - spec.width);
  const top = fitsBelow ? cursor.y + offset : Math.max(0, cursor.y - offset - spec.height);
  return { left, top, flippedX: !fitsRight, flippedY: !fitsBelow };
}

/** 光标（显示坐标）→ 页面原始像素坐标；超出图片范围返回 null。 */
export function cursorToSource(
  cursor: { x: number; y: number },
  imageRect: { left: number; top: number; width: number; height: number },
  sourceSize: TargetSize | null,
): { x: number; y: number } | null {
  if (!sourceSize || imageRect.width <= 0 || imageRect.height <= 0) return null;
  const x = (cursor.x - imageRect.left) / imageRect.width;
  const y = (cursor.y - imageRect.top) / imageRect.height;
  if (x < 0 || x > 1 || y < 0 || y > 1) return null;
  return { x: x * sourceSize.width, y: y * sourceSize.height };
}

/** 图像调整值（READ-19：三个通道 -100..100）。 */
export interface ImageFilters {
  brightness: number;
  contrast: number;
  gamma: number;
}

export const DEFAULT_FILTERS: ImageFilters = { brightness: 0, contrast: 0, gamma: 0 };

/** 图像调整 → `g=` 参数串（全 0 时返回空串，表示不附加参数）。 */
export function encodeFilters(filters: ImageFilters): string {
  const parts: string[] = [];
  if (filters.brightness !== 0) parts.push(`b${Math.round(filters.brightness)}`);
  if (filters.contrast !== 0) parts.push(`c${Math.round(filters.contrast)}`);
  if (filters.gamma !== 0) parts.push(`g${Math.round(filters.gamma)}`);
  return parts.join("");
}

/** `g=` 参数串 → 图像调整值（解析失败按默认值处理）。 */
export function decodeFilters(raw: string | undefined): ImageFilters {
  const filters: ImageFilters = { ...DEFAULT_FILTERS };
  if (!raw) return filters;
  const matches = raw.matchAll(/([bcg])(-?\d+)/g);
  for (const match of matches) {
    const value = Number(match[2]);
    if (!Number.isFinite(value)) continue;
    if (match[1] === "b") filters.brightness = value;
    if (match[1] === "c") filters.contrast = value;
    if (match[1] === "g") filters.gamma = value;
  }
  return filters;
}

/** 导出格式（READ-22 的 JPG/PNG/WebP；WebP 为无损编码，见 docs/04 第 6 节）。 */
export type ExportFormatKey = "jpg" | "png" | "webp";

/** 保存对话框选中的扩展名 → 导出格式；未知扩展名按 JPG 处理。 */
export function exportFormatFromPath(path: string): ExportFormatKey {
  const lower = path.toLowerCase();
  if (lower.endsWith(".png")) return "png";
  if (lower.endsWith(".webp")) return "webp";
  return "jpg";
}

/** 导出文件名前缀：去掉扩展名的标题（`星落 7.cbz` → `星落 7`）。 */
export function exportNamePrefix(sourceTitle: string): string {
  return sourceTitle.replace(/\.[a-z0-9]{2,5}$/i, "").trim();
}

/** 另存为 / 范围导出的默认文件名（READ-22：`系列 期号 - 第N页.jpg`）。 */
export function defaultExportName(
  sourceTitle: string,
  page: number,
  extension: ExportFormatKey,
): string {
  const prefix = exportNamePrefix(sourceTitle);
  const base = prefix.length > 0 ? `${prefix} - 第${page}页` : `第${page}页`;
  return `${base}.${extension}`;
}

/** 取文件所在目录（`/a/b.cbz` → `/a`；没有分隔符时返回空串）。 */
export function directoryOf(filePath: string): string {
  const cut = Math.max(filePath.lastIndexOf("/"), filePath.lastIndexOf("\\"));
  return cut > 0 ? filePath.slice(0, cut) : "";
}

/** 取文件名（`/a/b.cbz` → `b.cbz`）。 */
export function fileNameOf(filePath: string): string {
  const cut = Math.max(filePath.lastIndexOf("/"), filePath.lastIndexOf("\\"));
  return filePath.slice(cut + 1);
}

/** 连续滚动的呈现方式（READ-28：普通 / 条漫）。 */
export type ContinuousMode = "normal" | "webtoon";

/** 条漫交付计划：按宽度适配，超长页纵向切片（READ-28）。 */
export interface WebtoonSlicePlan {
  /** 是否切成多片交付。 */
  sliced: boolean;
  /** 切片数量（不切片时为 1）。 */
  count: number;
  /** 每片输出像素高度。 */
  sliceHeight: number;
  /** 交付宽度（输出像素 = 源像素 × scale）。 */
  width: number;
  /** 源像素 → 输出像素比例（1 = 原始大小）。 */
  scale: number;
}

/**
 * 条漫交付计划：交付高度超过单图上限（8192）或源图高于 30000 px 时切片。
 *
 * `displayWidthCss` 是列宽（CSS 像素），`devicePixelRatio` 用于对齐屏幕像素；
 * 交付宽度会按比例放大，切片 `y` 以输出像素为单位（与 `comic://tile` 的 `y` 一致）。
 */
export function webtoonSlicePlan(
  source: TargetSize | null,
  displayWidthCss: number,
  devicePixelRatio: number,
): WebtoonSlicePlan {
  const width = Math.max(1, displayWidthCss);
  const scale = Math.min(Math.max(devicePixelRatio, 1), 2);
  const sourceWidth = source?.width ?? 0;
  const sourceHeight = source?.height ?? 0;
  const ratio = sourceWidth > 0 ? sourceHeight / sourceWidth : 1.5;
  const deliverHeight = Math.max(1, Math.round(width * ratio * scale));
  const sliced =
    sourceHeight > WEBTOON_FORCE_SLICE_SOURCE_HEIGHT || deliverHeight > MAX_DELIVER_PIXELS;
  return {
    sliced,
    count: sliced ? Math.max(1, Math.ceil(deliverHeight / WEBTOON_SLICE_HEIGHT)) : 1,
    sliceHeight: sliced ? WEBTOON_SLICE_HEIGHT : deliverHeight,
    width: Math.max(1, Math.round(width * scale)),
    scale,
  };
}

/** 条漫切片 URL：`y` / `w` / `h` 是输出像素，`scale` 把源像素映射到输出像素。 */
export function webtoonSliceUrl(
  state: ReaderStateDto,
  page: number,
  slice: { y: number; width: number; height: number; scale: number },
  filters = "",
  rotation = 0,
): string {
  const key = encodeURIComponent(state.key);
  return `comic://tile/${key}/${page}?x=0&y=${slice.y}&w=${slice.width}&h=${slice.height}&scale=${slice.scale}&q=80${filtersParam(filters)}${rotationParam(rotation)}`;
}

/** 缩放算法（M4-12 的 `image.scaling`）。 */
export type ScalingAlgorithmKey = "nearest" | "bilinear" | "lanczos3";

/** 追加 `algo=` 参数（默认 lanczos3 省略，保持既有 URL 形态）。 */
export function withScaling(url: string, scaling: ScalingAlgorithmKey): string {
  return scaling === "lanczos3" ? url : `${url}&algo=${scaling}`;
}

/** 低性能模式的交付尺寸系数（READ-19：降低交付分辨率 30%）。 */
export const LOW_PERFORMANCE_SCALE = 0.7;

/** 按性能模式缩放交付目标（低性能模式下面积约 51% → 内存峰值下降 ≥ 20%）。 */
export function applyPerformanceScale(
  target: { width: number; height: number },
  lowPerformance: boolean,
): { width: number; height: number } {
  if (!lowPerformance) return target;
  return {
    width: Math.max(1, Math.round(target.width * LOW_PERFORMANCE_SCALE)),
    height: Math.max(1, Math.round(target.height * LOW_PERFORMANCE_SCALE)),
  };
}

/** 滚动位置百分比（0–100；不足一屏时返回 100）。 */
export function scrollPercent(
  scrollTop: number,
  scrollHeight: number,
  viewportHeight: number,
): number {
  const range = scrollHeight - viewportHeight;
  if (range <= 0) return 100;
  return Math.min(100, Math.max(0, Math.round((scrollTop / range) * 100)));
}

/** 范围表达式校验（与 Rust `parse_range` 同规则）；返回错误文案，合法则返回 null。 */
export function checkPageRange(expression: string, pageCount: number): string | null {
  const trimmed = expression.trim();
  if (trimmed.length === 0) return null;
  for (const part of trimmed.split(",")) {
    const piece = part.trim();
    if (piece.length === 0) return RANGE_HINT;
    const match = /^(\d+)(?:-(\d+))?$/.exec(piece);
    if (!match) return RANGE_HINT;
    const start = Number(match[1]);
    const end = match[2] === undefined ? start : Number(match[2]);
    if (start < 1 || end < 1 || start > end || end > pageCount) return RANGE_HINT;
  }
  return null;
}
