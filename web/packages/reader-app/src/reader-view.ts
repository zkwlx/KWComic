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
): string {
  const key = encodeURIComponent(state.key);
  const width = Math.max(1, Math.round(target.width));
  const height = Math.max(1, Math.round(target.height));
  if (pages.length >= 2) {
    return `comic://spread/${key}/${pages[0]}/${pages[1]}?w=${width}&h=${height}&fit=contain&q=${quality}`;
  }
  return `comic://page/${key}/${pages[0] ?? 1}?w=${width}&h=${height}&fit=contain&q=${quality}`;
}

/** 是否已是最后一屏。 */
export function isLastSpread(state: ReaderStateDto, index: number): boolean {
  return index >= state.spreads.length - 1;
}

/** 是否已是第一屏。 */
export function isFirstSpread(index: number): boolean {
  return index <= 0;
}
