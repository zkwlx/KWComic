import { describe, expect, it } from "vitest";

import type { ReaderStateDto } from "@comic-suite/ipc";

import {
  applyZoomDelta,
  applyPerformanceScale,
  checkPageRange,
  cursorToSource,
  decodeFilters,
  defaultExportName,
  directoryOf,
  encodeFilters,
  exportNamePrefix,
  exportFormatFromPath,
  fileNameOf,
  previewTarget,
  quantizeTarget,
  RANGE_HINT,
  scrollPercent,
  rotationForPage,
  rotationParam,
  DEFAULT_MAGNIFIER,
  magnifierPlacement,
  magnifierTileUrl,
  resizeMagnifier,
  zoomMagnifier,
  continuousPageUrl,
  currentSpread,
  isFirstSpread,
  isLastSpread,
  moveSpread,
  nextFit,
  spreadIndexOfPage,
  spreadLabel,
  spreadUrl,
  targetForFit,
  tileUrlForPage,
  WEBTOON_SLICE_HEIGHT,
  webtoonSlicePlan,
  webtoonSliceUrl,
  withScaling,
} from "./reader-view";

function state(overrides: Partial<ReaderStateDto> = {}): ReaderStateDto {
  return {
    rawOnly: false,
    imageFilters: "",
    rotation: 0,
    pageRotations: {},
    sessionId: "sess-1",
    key: "f:abc123:4096",
    title: "book.cbz",
    pageCount: 6,
    currentPage: 1,
    read: false,
    bookmarks: [-1, -1, -1],
    layout: { mode: "double", direction: "leftToRight", coverSingle: true, offset: 0 },
    spreads: [[1], [2, 3], [4, 5], [6]],
    ...overrides,
  };
}

describe("spread navigation", () => {
  it("finds the spread of a page", () => {
    const spreads = state().spreads;
    expect(spreadIndexOfPage(1, spreads)).toBe(0);
    expect(spreadIndexOfPage(3, spreads)).toBe(1);
    expect(spreadIndexOfPage(6, spreads)).toBe(3);
    expect(spreadIndexOfPage(99, spreads)).toBe(0);
  });

  it("clamps movement at both ends", () => {
    const session = state();
    expect(moveSpread(session, 0, -1)).toBe(0);
    expect(moveSpread(session, 0, 1)).toBe(1);
    expect(moveSpread(session, 3, 1)).toBe(3);
    expect(isFirstSpread(0)).toBe(true);
    expect(isLastSpread(session, 3)).toBe(true);
  });

  it("describes the current spread", () => {
    const session = state();
    expect(currentSpread(session, 1)).toEqual({ index: 1, pages: [2, 3], label: "第 2–3 页" });
    expect(currentSpread(session, 0).label).toBe("第 1 页");
    expect(currentSpread(session, 99).index).toBe(3);
    expect(spreadLabel([])).toBe("—");
  });
});

describe("comic:// url building", () => {
  it("builds spread urls with encoded key", () => {
    const url = spreadUrl(state(), [2, 3], { width: 1600.4, height: 2400 });
    expect(url).toBe("comic://spread/f%3Aabc123%3A4096/2/3?w=1600&h=2400&fit=contain&q=88");
  });

  it("falls back to page urls for single-page spreads", () => {
    const url = spreadUrl(state(), [1], { width: 800, height: 1200 });
    expect(url).toBe("comic://page/f%3Aabc123%3A4096/1?w=800&h=1200&fit=contain&q=88");
  });

  it("never emits zero-sized requests", () => {
    const url = spreadUrl(state(), [1], { width: 0, height: 0 });
    expect(url).toContain("w=1&h=1");
  });
});

describe("zoom and fit", () => {
  it("computes targets for each fit mode", () => {
    const viewport = { width: 1000, height: 800 };
    const page = { width: 2000, height: 3000 };
    expect(targetForFit("contain", viewport, page, 1)).toEqual({ width: 1000, height: 800 });
    expect(targetForFit("width", viewport, page, 1)).toEqual({ width: 1000, height: 1500 });
    expect(targetForFit("height", viewport, page, 1)).toEqual({ width: 533, height: 800 });
    expect(targetForFit("original", viewport, page, 1)).toEqual({ width: 2000, height: 3000 });
  });

  it("applies zoom to contain fit and clamps to bounds", () => {
    const viewport = { width: 1000, height: 800 };
    expect(targetForFit("contain", viewport, null, 2)).toEqual({ width: 2000, height: 1600 });
    // 倍率先被钳制到 8 倍，再受服务端像素上限保护
    expect(targetForFit("contain", viewport, null, 99).width).toBe(8000);
    expect(targetForFit("contain", { width: 2000, height: 800 }, null, 8).width).toBe(8192);
    expect(applyZoomDelta(1, 0.25)).toBe(1.25);
    expect(applyZoomDelta(0.5, -1)).toBe(0.5);
    expect(applyZoomDelta(8, 5)).toBe(8);
  });

  it("quantizes target sizes so small viewport changes share one cache entry", () => {
    // 回归（2026-09-27）：w/h 直接进 comic:// URL 与交付缓存键，
    // 差 1–2 px 就会整屏重新渲染（实测 640 ms/页）；量化后同一档只渲染一次。
    expect(quantizeTarget({ width: 3700, height: 1894 })).toEqual({ width: 3840, height: 2048 });
    expect(quantizeTarget({ width: 3700, height: 1896 })).toEqual({ width: 3840, height: 2048 });
    expect(quantizeTarget({ width: 3840, height: 2048 })).toEqual({ width: 3840, height: 2048 });
    // 只向上取整：交付分辨率不会低于显示尺寸
    expect(quantizeTarget({ width: 257, height: 1 })).toEqual({ width: 512, height: 256 });
    // 上限与 targetForFit 一致
    expect(quantizeTarget({ width: 9000, height: 100 }).width).toBe(8192);
  });

  it("cycles fit modes in order", () => {
    expect(nextFit("contain")).toBe("width");
    expect(nextFit("width")).toBe("height");
    expect(nextFit("height")).toBe("original");
    expect(nextFit("original")).toBe("contain");
  });

  it("builds tile urls for high zoom", () => {
    const url = tileUrlForPage(state(), 4, { width: 1000, height: 1500 }, 2);
    expect(url).toBe("comic://tile/f%3Aabc123%3A4096/4?x=0&y=0&w=2000&h=3000&scale=2");
    // 超大页面在超上限倍率下被裁剪到 8192
    const capped = tileUrlForPage(state(), 4, { width: 6000, height: 8000 }, 4);
    expect(capped).toContain("w=8192&h=8192");
  });

  it("builds continuous-scroll page urls fitted to width", () => {
    expect(continuousPageUrl(state(), 7, 900.4)).toBe(
      "comic://page/f%3Aabc123%3A4096/7?w=900&h=1&fit=width",
    );
  });
});

describe("magnifier", () => {
  const state = { key: "f:abc:100", pageCount: 10 } as ReaderStateDto;

  it("builds a tile url centred on the cursor in source pixels", () => {
    const url = magnifierTileUrl(state, 3, { x: 500, y: 400 }, DEFAULT_MAGNIFIER);
    // 源点 × 倍数 − 半个窗口尺寸：500*2-110=890、400*2-80=720
    expect(url).toContain("comic://tile/f%3Aabc%3A100/3");
    expect(url).toContain("x=890");
    expect(url).toContain("y=720");
    expect(url).toContain("w=220&h=160&scale=2");
  });

  it("resizes and zooms within limits", () => {
    const bigger = resizeMagnifier(DEFAULT_MAGNIFIER, 40);
    expect(bigger.width).toBe(260);
    expect(bigger.height).toBe(189);
    expect(resizeMagnifier(DEFAULT_MAGNIFIER, -500).width).toBe(120);
    expect(resizeMagnifier(DEFAULT_MAGNIFIER, 500).width).toBe(420);

    expect(zoomMagnifier(DEFAULT_MAGNIFIER, 0.5).factor).toBe(2.5);
    expect(zoomMagnifier(DEFAULT_MAGNIFIER, -5).factor).toBe(1.5);
    expect(zoomMagnifier(DEFAULT_MAGNIFIER, 20).factor).toBe(8);
  });

  it("flips placement near window edges", () => {
    const placement = magnifierPlacement(
      { x: 900, y: 700 },
      DEFAULT_MAGNIFIER,
      { width: 1000, height: 800 },
    );
    expect(placement.flippedX).toBe(true);
    expect(placement.flippedY).toBe(true);
    expect(placement.left).toBeLessThan(900);
    expect(placement.top).toBeLessThan(700);
  });

  it("maps display coordinates to source pixels", () => {
    const point = cursorToSource(
      { x: 150, y: 150 },
      { left: 100, top: 100, width: 200, height: 400 },
      { width: 1000, height: 2000 },
    );
    expect(point).toEqual({ x: 250, y: 250 });
    expect(
      cursorToSource(
        { x: 50, y: 50 },
        { left: 100, top: 100, width: 200, height: 400 },
        { width: 1000, height: 2000 },
      ),
    ).toBeNull();
  });
});

describe("image filters (READ-19)", () => {
  it("encodes and decodes the g= signature", () => {
    expect(encodeFilters({ brightness: 0, contrast: 0, gamma: 0 })).toBe("");
    expect(encodeFilters({ brightness: 10, contrast: -5, gamma: 20 })).toBe("b10c-5g20");
    expect(decodeFilters("b10c-5g20")).toEqual({ brightness: 10, contrast: -5, gamma: 20 });
    expect(decodeFilters("")).toEqual({ brightness: 0, contrast: 0, gamma: 0 });
    expect(decodeFilters(undefined)).toEqual({ brightness: 0, contrast: 0, gamma: 0 });
  });

  it("caps the drag preview target at 1200px", () => {
    expect(previewTarget({ width: 800, height: 1200 })).toEqual({ width: 800, height: 1200 });
    const capped = previewTarget({ width: 4000, height: 6000 });
    expect(Math.max(capped.width, capped.height)).toBe(1200);
    expect(capped.width / capped.height).toBeCloseTo(4000 / 6000, 2);
  });

  it("adds the filters parameter to render urls", () => {
    const state = { key: "f:abc:100", pageCount: 5 } as ReaderStateDto;
    const plain = spreadUrl(state, [1], { width: 800, height: 1200 });
    expect(plain).not.toContain("&g=");
    const adjusted = spreadUrl(state, [1], { width: 800, height: 1200 }, 88, "b10");
    expect(adjusted).toContain("&g=b10");
  });
});

describe("rotation (READ-10)", () => {
  it("builds the r= parameter and resolves per-page overrides", () => {
    expect(rotationParam(0)).toBe("");
    expect(rotationParam(90)).toBe("&r=90");
    expect(rotationParam(450)).toBe("&r=90");

    const state = {
      key: "f:abc:100",
      pageCount: 5,
      rotation: 90,
      pageRotations: { 3: 180 },
    } as unknown as ReaderStateDto;
    expect(rotationForPage(state, 1)).toBe(90);
    expect(rotationForPage(state, 3)).toBe(180);
  });

  it("adds the rotation to render urls", () => {
    const state = { key: "f:abc:100", pageCount: 5 } as ReaderStateDto;
    expect(spreadUrl(state, [1], { width: 800, height: 1200 }, 88, "", 90)).toContain("&r=90");
    expect(tileUrlForPage(state, 2, { width: 1000, height: 1500 }, 2, "", 180)).toContain("&r=180");
  });

  it("builds the default export file name", () => {
    expect(defaultExportName("星落 7.cbz", 5, "jpg")).toBe("星落 7 - 第5页.jpg");
    expect(defaultExportName("  ", 3, "png")).toBe("第3页.png");
    expect(defaultExportName("book.CBZ", 12, "png")).toBe("book - 第12页.png");
  });

  it("derives the export name prefix and directory", () => {
    expect(exportNamePrefix("星落 7.cbz")).toBe("星落 7");
    expect(exportNamePrefix("无扩展名")).toBe("无扩展名");
  expect(directoryOf("/comics/系列/星落 7.cbz")).toBe("/comics/系列");
    expect(directoryOf("C:\\comics\\book.cbz")).toBe("C:\\comics");
    expect(directoryOf("book.cbz")).toBe("");
    expect(fileNameOf("/comics/系列/星落 7.cbz")).toBe("星落 7.cbz");
    expect(fileNameOf("book.cbz")).toBe("book.cbz");
  });

  it("maps the chosen extension to an export format", () => {
    expect(exportFormatFromPath("/tmp/第5页.PNG")).toBe("png");
    expect(exportFormatFromPath("/tmp/第5页.webp")).toBe("webp");
    expect(exportFormatFromPath("/tmp/第5页.jpg")).toBe("jpg");
    expect(exportFormatFromPath("/tmp/第5页")).toBe("jpg");
  });

  it("validates the range expression", () => {
    expect(checkPageRange("", 10)).toBeNull();
    expect(checkPageRange("5-12", 12)).toBeNull();
    expect(checkPageRange("1,3,5-9", 10)).toBeNull();
    expect(checkPageRange("13-14", 12)).toBe(RANGE_HINT);
    expect(checkPageRange("9-5", 12)).toBe(RANGE_HINT);
    expect(checkPageRange("0", 12)).toBe(RANGE_HINT);
    expect(checkPageRange("1,,2", 12)).toBe(RANGE_HINT);
    expect(checkPageRange("abc", 12)).toBe(RANGE_HINT);
  });

  it("plans webtoon slices for long pages", () => {
    // 普通页：不切片，输出尺寸 = 列宽 × 比例 × dpr
    const normal = webtoonSlicePlan({ width: 800, height: 1200 }, 800, 2);
    expect(normal.sliced).toBe(false);
    expect(normal.count).toBe(1);
    expect(normal.width).toBe(1600);
    expect(normal.scale).toBe(2);

    // 800×25000 长图（READ-28 验收样本）：交付 50000 px → 按 2048 切片
    const long = webtoonSlicePlan({ width: 800, height: 25000 }, 800, 2);
    expect(long.sliced).toBe(true);
    expect(long.width).toBe(1600);
    expect(long.scale).toBe(2);
    expect(long.count).toBe(Math.ceil(50000 / WEBTOON_SLICE_HEIGHT));

    // 超过 30000 px 的源图即使列宽很小也强制切片
    const forced = webtoonSlicePlan({ width: 800, height: 40000 }, 200, 1);
    expect(forced.sliced).toBe(true);
    expect(forced.sliceHeight).toBe(WEBTOON_SLICE_HEIGHT);

    // 尺寸未知时用 2:3 占位比例，不切片
    const unknown = webtoonSlicePlan(null, 600, 1);
    expect(unknown.sliced).toBe(false);
    expect(unknown.width).toBe(600);
  });

  it("builds webtoon slice urls and the scroll percentage", () => {
    const state = { key: "f:abc:100", pageCount: 5 } as ReaderStateDto;
    const url = webtoonSliceUrl(state, 3, { y: 4096, width: 1600, height: 2048, scale: 2 }, "b10", 90);
    expect(url).toContain("comic://tile/f%3Aabc%3A100/3");
    expect(url).toContain("x=0&y=4096&w=1600&h=2048&scale=2");
    expect(url).toContain("b10");
    expect(url).toContain("r=90");

    expect(scrollPercent(0, 10000, 1000)).toBe(0);
    expect(scrollPercent(4500, 10000, 1000)).toBe(50);
    expect(scrollPercent(9000, 10000, 1000)).toBe(100);
    expect(scrollPercent(0, 500, 1000)).toBe(100);
  });

  it("adds the scaling algorithm and applies the low performance scale", () => {
    expect(withScaling("comic://page/x/1?w=800", "lanczos3")).toBe("comic://page/x/1?w=800");
    expect(withScaling("comic://page/x/1?w=800", "nearest")).toBe(
      "comic://page/x/1?w=800&algo=nearest",
    );

    expect(applyPerformanceScale({ width: 1000, height: 2000 }, false)).toEqual({
      width: 1000,
      height: 2000,
    });
    // 4000×6000 的 4K 页在低性能模式下交付面积降到 49%
    expect(applyPerformanceScale({ width: 4000, height: 6000 }, true)).toEqual({
      width: 2800,
      height: 4200,
    });
  });
});
