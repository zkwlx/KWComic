// 阅读器手势/翻页的纯逻辑（M7-5 网格与阅读器，M7-6 手势共用）。
//
// 数据来源：点击/滑动位置与当前页；消费方：WebUI 的阅读视图。

/** 点击落在屏幕左/中/右哪一侧（左侧上一页、右侧下一页、中间唤出工具栏）。 */
export function tapZone(x: number, width: number): "prev" | "next" | "center" {
  if (width <= 0) return "center";
  const ratio = x / width;
  if (ratio < 0.3) return "prev";
  if (ratio > 0.7) return "next";
  return "center";
}

/** 目标页码（钳到 [0, pageCount-1]；pageCount 为 0 时返回 0）。 */
export function clampPage(page: number, pageCount: number): number {
  if (pageCount <= 0) return 0;
  return Math.min(Math.max(page, 0), pageCount - 1);
}

/** 滑动是否足够远、足以翻页（横向位移超过屏宽 1/5 且横向占优）。 */
export function swipeDirection(
  start: { x: number; y: number },
  end: { x: number; y: number },
  width: number,
): "prev" | "next" | null {
  const dx = end.x - start.x;
  const dy = end.y - start.y;
  if (Math.abs(dx) < width / 5 || Math.abs(dx) < Math.abs(dy)) return null;
  // 向左滑（dx<0）= 看下一页
  return dx < 0 ? "next" : "prev";
}

/** 缩放范围（M7-6：捏合与双击）。 */
export const MIN_SCALE = 1;
export const MAX_SCALE = 5;

/** 捏合：按两指距离比例缩放，并钳到 [1,5]；距离为 0 时保持原值。 */
export function pinchScale(
  startDistance: number,
  currentDistance: number,
  startScale: number,
): number {
  if (startDistance <= 0 || currentDistance <= 0) return clampScale(startScale);
  return clampScale((currentDistance / startDistance) * startScale);
}

export function clampScale(scale: number): number {
  if (!Number.isFinite(scale)) return MIN_SCALE;
  return Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale));
}

/** 双击：1 倍与 2 倍之间切换。 */
export function toggleScale(scale: number): number {
  return scale > 1 ? MIN_SCALE : 2;
}
