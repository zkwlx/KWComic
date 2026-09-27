import { describe, expect, it } from "vitest";

import type { ComicRowDto } from "@comic-suite/ipc";

import {
  FPS_WINDOW_MS,
  LOW_FPS_THRESHOLD,
  MAX_BLUR,
  MAX_OPACITY,
  MIN_OPACITY,
  averageFps,
  clampBlur,
  clampOpacity,
  coverBackgroundUrl,
  pushBackgroundUrl,
  shouldDisableForPerformance,
} from "./backgroundCover";

function comic(overrides: Partial<ComicRowDto> = {}): ComicRowDto {
  return {
    id: 7,
    fileName: "a.cbz",
    path: "a.cbz",
    pageCount: 10,
    hasCover: true,
    title: "",
    series: "",
    number: "",
    writer: "",
    publisher: "",
    year: null,
    read: false,
    currentPage: 1,
    rating: 0,
    coverPage: 1,
    coverStamp: 3,
    missing: false,
    favorite: false,
    sizeBytes: 1024,
    addedAt: 1_800_000_000,
    typeId: 0,
    ...overrides,
  };
}

describe("backgroundCover", () => {
  it("参数收敛到允许范围", () => {
    expect(clampOpacity(0.001)).toBe(MIN_OPACITY);
    expect(clampOpacity(5)).toBe(MAX_OPACITY);
    expect(clampOpacity(Number.NaN)).toBe(0.35);
    expect(clampBlur(-10)).toBe(0);
    expect(clampBlur(99)).toBe(MAX_BLUR);
  });

  it("封面 URL 复用 cover:// 缩略图；缺封面/缺失记录返回 null", () => {
    expect(coverBackgroundUrl(comic())).toBe("cover://thumb/7?v=3");
    expect(coverBackgroundUrl(comic({ hasCover: false }))).toBeNull();
    expect(coverBackgroundUrl(comic({ missing: true }))).toBeNull();
    expect(coverBackgroundUrl(null)).toBeNull();
  });

  it("背景栈最多两层，重复 URL 不重复入栈", () => {
    expect(pushBackgroundUrl([], null)).toEqual([]);
    let stack = pushBackgroundUrl([], "cover://thumb/1?v=0");
    expect(stack).toHaveLength(1);
    stack = pushBackgroundUrl(stack, "cover://thumb/1?v=0");
    expect(stack).toHaveLength(1);
    stack = pushBackgroundUrl(stack, "cover://thumb/2?v=0");
    expect(stack).toEqual(["cover://thumb/1?v=0", "cover://thumb/2?v=0"]);
    stack = pushBackgroundUrl(stack, "cover://thumb/3?v=0");
    expect(stack).toEqual(["cover://thumb/2?v=0", "cover://thumb/3?v=0"]);
  });

  it("帧率保护：窗口未满不判定，连续 2 秒低于阈值才关闭", () => {
    const low = [
      { atMs: 1_000, fps: 30 },
      { atMs: 2_000, fps: 40 },
    ];
    expect(averageFps(low)).toBe(35);
    expect(shouldDisableForPerformance([{ atMs: 0, fps: 30 }], 500)).toBe(false);
    expect(shouldDisableForPerformance(low, 2_000)).toBe(false);
    // 采样跨满 2 s（1s/2s/3s 三个采样）后才判定
    expect(shouldDisableForPerformance([...low, { atMs: 3_000, fps: 45 }], 3_000)).toBe(true);

    const healthy = [
      { atMs: 1_000, fps: 60 },
      { atMs: 2_000, fps: 59 },
      { atMs: 3_000, fps: 61 },
    ];
    expect(shouldDisableForPerformance(healthy, 3_100)).toBe(false);
    expect(averageFps([])).toBe(Number.POSITIVE_INFINITY);
    expect(FPS_WINDOW_MS).toBe(2_000);
    expect(LOW_FPS_THRESHOLD).toBe(50);
  });
});
