import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { ReaderStateDto } from "@comic-suite/ipc";

import { ContinuousView } from "./ContinuousView";
import { WEBTOON_SLICE_HEIGHT } from "./reader-view";

function state(): ReaderStateDto {
  return {
    rawOnly: false,
    sessionId: "sess-1",
    key: "f:abc123:4096",
    title: "条漫.cbz",
    pageCount: 2,
    currentPage: 1,
    read: false,
    bookmarks: [-1, -1, -1],
    layout: { mode: "continuous", direction: "leftToRight", coverSingle: true, offset: 0 },
    spreads: [[1], [2]],
    imageFilters: "",
    rotation: 0,
    pageRotations: {},
  };
}

/** 800×25000 的验收样本 + 一张普通页。 */
const sizes = {
  1: { width: 800, height: 25000 },
  2: { width: 800, height: 1200 },
};

describe("ContinuousView", () => {
  it("需要裁剪的长图在条漫模式下按 2048 px 切片", () => {
    render(
      <ContinuousView
        state={state()}
        pageCount={2}
        sizes={sizes}
        currentPage={1}
        filters=""
        webtoon
        onVisiblePage={() => undefined}
      />,
    );

    const slices = screen.getAllByTestId("continuous-page");
    // 25000 px 高 ÷ 2048 = 13 片 + 第二页 1 张整图
    expect(slices).toHaveLength(Math.ceil(25000 / WEBTOON_SLICE_HEIGHT) + 1);
    expect(slices[0]?.getAttribute("src")).toContain(
      `comic://tile/f%3Aabc123%3A4096/1?x=0&y=0&w=800&h=${WEBTOON_SLICE_HEIGHT}&scale=1`,
    );
    expect(slices[1]?.getAttribute("src")).toContain(`y=${WEBTOON_SLICE_HEIGHT}`);
    expect(screen.getByTestId("webtoon-percent")).toBeInTheDocument();
  });

  it("普通连续滚动仍是整页单图", () => {
    render(
      <ContinuousView
        state={state()}
        pageCount={2}
        sizes={sizes}
        currentPage={1}
        filters=""
        webtoon={false}
        onVisiblePage={() => undefined}
      />,
    );

    const images = screen.getAllByTestId("continuous-page");
    expect(images).toHaveLength(2);
    expect(images[0]?.getAttribute("src")).toContain("comic://page/");
    expect(screen.queryByTestId("webtoon-percent")).not.toBeInTheDocument();
  });
});
