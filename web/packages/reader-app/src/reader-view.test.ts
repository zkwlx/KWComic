import { describe, expect, it } from "vitest";

import type { ReaderStateDto } from "@comic-suite/ipc";

import {
  currentSpread,
  isFirstSpread,
  isLastSpread,
  moveSpread,
  spreadIndexOfPage,
  spreadLabel,
  spreadUrl,
} from "./reader-view";

function state(overrides: Partial<ReaderStateDto> = {}): ReaderStateDto {
  return {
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
