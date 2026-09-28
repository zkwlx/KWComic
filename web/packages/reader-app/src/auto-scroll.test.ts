import { describe, expect, it } from "vitest";

import {
  adjustSpeed,
  applyScrollStep,
  DEFAULT_AUTO_SCROLL,
  isAutoScrollAllowed,
  nextDirection,
  scrollDelta,
  secondaryDirection,
  stepPixels,
} from "./auto-scroll";

describe("auto-scroll (READ-21)", () => {
  it("cycles direction and clamps speed", () => {
    expect(nextDirection("down")).toBe("up");
    expect(nextDirection("left")).toBe("down");
    expect(adjustSpeed(1, 0.5)).toBe(1.5);
    expect(adjustSpeed(0.5, -5)).toBe(0.5);
    expect(adjustSpeed(8, 5)).toBe(8);
  });

  it("steps proportionally to speed", () => {
    expect(stepPixels({ ...DEFAULT_AUTO_SCROLL, speed: 2 })).toBe(2);
    expect(scrollDelta({ ...DEFAULT_AUTO_SCROLL, direction: "right", speed: 4 })).toEqual({
      x: 4,
      y: 0,
    });
  });

  it("crosses axes only when the axis order allows", () => {
    expect(secondaryDirection("down", "verticalFirst")).toBe("right");
    expect(secondaryDirection("down", "horizontalFirst")).toBeNull();
    expect(secondaryDirection("right", "horizontalFirst")).toBe("down");
  });

  it("stops at the end and respects low-performance mode", () => {
    // 内容与视口同高：没有可滚动空间 → 立即到末尾
    const element = {
      scrollLeft: 0,
      scrollTop: 0,
      scrollWidth: 800,
      scrollHeight: 200,
      clientWidth: 800,
      clientHeight: 200,
    };
    const result = applyScrollStep(element, DEFAULT_AUTO_SCROLL);
    expect(result.atEnd).toBe(true);
    expect(result.nextTop).toBe(0);

    const moving = applyScrollStep(
      { ...element, scrollTop: 0, scrollHeight: 1000 },
      { ...DEFAULT_AUTO_SCROLL, speed: 2 },
    );
    expect(moving.atEnd).toBe(false);
    expect(moving.nextTop).toBe(2);

    expect(isAutoScrollAllowed(DEFAULT_AUTO_SCROLL, true)).toBe(false);
    expect(
      isAutoScrollAllowed({ ...DEFAULT_AUTO_SCROLL, forceInLowPerformance: true }, true),
    ).toBe(true);
  });
});
