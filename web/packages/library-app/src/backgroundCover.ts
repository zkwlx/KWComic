// 背景图（见 docs/05 LIB-37）的纯逻辑：封面 URL、参数收敛、低帧率判定。
//
// 数据来源：当前选中漫画的 `coverStamp` 与设置项；消费方：`useCoverBackground` 与 `App` 的背景层。
import type { ComicRowDto } from "@comic-suite/ipc";

/** 背景图不透明度范围（与后端 `AppSettings::validate` 一致）。 */
export const MIN_OPACITY = 0.05;
export const MAX_OPACITY = 0.8;
/** 模糊半径范围（px）。 */
export const MIN_BLUR = 0;
export const MAX_BLUR = 40;
/** 淡入淡出时长（docs/05 LIB-37：300 ms）。 */
export const FADE_MS = 300;
/** 性能保护：连续 2 s 平均帧率低于该值就自动关闭背景。 */
export const LOW_FPS_THRESHOLD = 50;
export const FPS_WINDOW_MS = 2_000;

export interface BackgroundSettings {
  enabled: boolean;
  opacity: number;
  blur: number;
}

export const DEFAULT_BACKGROUND_SETTINGS: BackgroundSettings = {
  enabled: false,
  opacity: 0.35,
  blur: 24,
};

export function clampOpacity(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_BACKGROUND_SETTINGS.opacity;
  return Math.min(MAX_OPACITY, Math.max(MIN_OPACITY, value));
}

export function clampBlur(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_BACKGROUND_SETTINGS.blur;
  return Math.min(MAX_BLUR, Math.max(MIN_BLUR, value));
}

/**
 * 背景图 URL：复用 `cover://` 缩略图（320×480，比全尺寸便宜得多，反正要模糊）。
 * 没有封面或记录缺失时返回 null —— 界面用中性渐变兜底。
 */
export function coverBackgroundUrl(
  comic: Pick<ComicRowDto, "id" | "hasCover" | "coverStamp" | "missing"> | null,
): string | null {
  if (comic === null || !comic.hasCover || comic.missing) return null;
  return `cover://thumb/${comic.id}?v=${comic.coverStamp}`;
}

/** 维护最多两层 URL 的背景栈（旧层淡出、新层淡入）。 */
export function pushBackgroundUrl(stack: readonly string[], url: string | null): string[] {
  if (url === null) return [];
  if (stack[stack.length - 1] === url) return [...stack];
  return [...stack, url].slice(-2);
}

/** 一帧采样（`atMs` 单调时钟、`fps` 该秒帧率）。 */
export interface FpsSample {
  atMs: number;
  fps: number;
}

/** 窗口内的平均帧率。 */
export function averageFps(samples: readonly FpsSample[]): number {
  if (samples.length === 0) return Number.POSITIVE_INFINITY;
  return samples.reduce((sum, sample) => sum + sample.fps, 0) / samples.length;
}

/**
 * 性能保护判定：窗口覆盖满 `FPS_WINDOW_MS` 且平均帧率低于阈值 → 自动关闭背景。
 * 窗口未满时返回 false（先观察，避免刚开启就误判）。
 */
export function shouldDisableForPerformance(
  samples: readonly FpsSample[],
  nowMs: number,
): boolean {
  if (samples.length === 0) return false;
  const first = samples[0]!;
  const last = samples[samples.length - 1]!;
  if (nowMs - first.atMs < FPS_WINDOW_MS) return false;
  const window = samples.filter((sample) => sample.atMs >= last.atMs - FPS_WINDOW_MS);
  return averageFps(window) < LOW_FPS_THRESHOLD;
}
