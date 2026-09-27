import { describe, expect, it } from "vitest";

import {
  MAX_SCALE,
  clampPage,
  clampScale,
  pinchScale,
  swipeDirection,
  tapZone,
  toggleScale,
} from "./reader";

describe("WebUI 阅读器手势", () => {
  it("点击分区：左侧上一页、右侧下一页、中间唤出工具栏", () => {
    expect(tapZone(10, 400)).toBe("prev");
    expect(tapZone(200, 400)).toBe("center");
    expect(tapZone(390, 400)).toBe("next");
    expect(tapZone(0, 0)).toBe("center");
  });

  it("页码钳制在有效范围内", () => {
    expect(clampPage(-3, 10)).toBe(0);
    expect(clampPage(4, 10)).toBe(4);
    expect(clampPage(99, 10)).toBe(9);
    expect(clampPage(3, 0)).toBe(0);
  });

  it("滑动距离不够或纵向占优时不翻页", () => {
    const start = { x: 300, y: 400 };
    expect(swipeDirection(start, { x: 250, y: 400 }, 400)).toBeNull();
    // 纵向为主：横向位移只有 50（< 屏宽 1/5），不翻页
    expect(swipeDirection(start, { x: 250, y: 700 }, 400)).toBeNull();
    expect(swipeDirection(start, { x: 100, y: 420 }, 400)).toBe("next");
    expect(swipeDirection({ x: 100, y: 400 }, { x: 380, y: 410 }, 400)).toBe("prev");
  });

  it("捏合缩放按距离比例计算并钳在 1–5 倍，双击在 1/2 倍之间切换", () => {
    expect(pinchScale(100, 200, 1)).toBe(2);
    expect(pinchScale(100, 1000, 1)).toBe(MAX_SCALE);
    expect(pinchScale(100, 50, 1)).toBe(1);
    expect(pinchScale(0, 200, 2)).toBe(2);
    expect(clampScale(Number.NaN)).toBe(1);
    expect(toggleScale(1)).toBe(2);
    expect(toggleScale(2.5)).toBe(1);
  });
});
