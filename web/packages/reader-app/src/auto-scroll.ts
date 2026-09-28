// 自动滚动的纯逻辑（见 docs/06 READ-21）：方向、轴序、速度与暂停规则。
// 数据来源：用户快捷键/工具栏设置；消费方：`App` 里的 rAF 循环与连续滚动容器。

/** 四种方向。 */
export type AutoScrollDirection = "down" | "up" | "right" | "left";
/** 轴序策略：先水平后垂直 / 先垂直后水平。 */
export type AutoScrollAxisOrder = "horizontalFirst" | "verticalFirst";

export interface AutoScrollOptions {
  direction: AutoScrollDirection;
  axisOrder: AutoScrollAxisOrder;
  /** 速度倍率 0.5–8。 */
  speed: number;
  /** 低性能模式是否强制开启（READ-21：低性能下默认禁用，可强制）。 */
  forceInLowPerformance: boolean;
}

export const AUTO_SCROLL_MIN_SPEED = 0.5;
export const AUTO_SCROLL_MAX_SPEED = 8;
/** 1× 时每帧移动的像素（约 60 px/s）。 */
export const AUTO_SCROLL_BASE_PIXELS_PER_FRAME = 1;

export const DEFAULT_AUTO_SCROLL: AutoScrollOptions = {
  direction: "down",
  axisOrder: "verticalFirst",
  speed: 1,
  forceInLowPerformance: false,
};

/** 方向循环（⇧⌘↓ 启动/暂停，菜单里选择方向）。 */
export function nextDirection(direction: AutoScrollDirection): AutoScrollDirection {
  const order: AutoScrollDirection[] = ["down", "up", "right", "left"];
  return order[(order.indexOf(direction) + 1) % order.length] ?? "down";
}

/** 速度调整（`⌥↑`/`⌥↓`），步进 0.5，范围 0.5–8。 */
export function adjustSpeed(speed: number, delta: number): number {
  const next = Math.min(
    Math.max(speed + delta, AUTO_SCROLL_MIN_SPEED),
    AUTO_SCROLL_MAX_SPEED,
  );
  return Math.round(next * 2) / 2;
}

/** 每帧位移（像素）：速度 × 基准；停用状态返回 0。 */
export function stepPixels(options: AutoScrollOptions): number {
  return AUTO_SCROLL_BASE_PIXELS_PER_FRAME * options.speed;
}

/** 低性能模式下是否允许自动滚动。 */
export function isAutoScrollAllowed(
  options: AutoScrollOptions,
  lowPerformance: boolean,
): boolean {
  return !lowPerformance || options.forceInLowPerformance;
}

/** 依据方向与轴序计算一次滚动的增量（未使用的轴为 0）。 */
export function scrollDelta(
  options: AutoScrollOptions,
): { x: number; y: number } {
  const step = stepPixels(options);
  switch (options.direction) {
    case "down":
      return { x: 0, y: step };
    case "up":
      return { x: 0, y: -step };
    case "right":
      return { x: step, y: 0 };
    case "left":
      return { x: -step, y: 0 };
  }
}

/**
 * 主轴到头后按轴序策略切换的次方向（null = 不切换，直接停止）。
 *
 * 例：`verticalFirst` 时向下滚到底 → 改为向右；`horizontalFirst` 时向右到头 → 改为向下。
 */
export function secondaryDirection(
  direction: AutoScrollDirection,
  axisOrder: AutoScrollAxisOrder,
): AutoScrollDirection | null {
  if (axisOrder === "verticalFirst") {
    if (direction === "down") return "right";
    if (direction === "up") return "left";
    return null;
  }
  if (direction === "right") return "down";
  if (direction === "left") return "up";
  return null;
}

/**
 * 应用一次增量（只沿当前方向），返回新位置与是否已到该方向的末尾。
 * 到达末尾时由调用方决定停止或按 `secondaryDirection` 换轴。
 */
export function applyScrollStep(
  element: {
    scrollLeft: number;
    scrollTop: number;
    scrollWidth: number;
    scrollHeight: number;
    clientWidth: number;
    clientHeight: number;
  },
  options: AutoScrollOptions,
): { nextLeft: number; nextTop: number; atEnd: boolean } {
  const delta = scrollDelta(options);
  const maxLeft = Math.max(0, element.scrollWidth - element.clientWidth);
  const maxTop = Math.max(0, element.scrollHeight - element.clientHeight);
  const nextLeft = Math.min(Math.max(element.scrollLeft + delta.x, 0), maxLeft);
  const nextTop = Math.min(Math.max(element.scrollTop + delta.y, 0), maxTop);
  const movedX = Math.abs(nextLeft - element.scrollLeft) >= 0.5;
  const movedY = Math.abs(nextTop - element.scrollTop) >= 0.5;
  const atEnd = delta.x !== 0 ? !movedX : !movedY;
  return { nextLeft, nextTop, atEnd };
}
