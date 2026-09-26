import { describe, expect, it } from "vitest";

import {
  DEFAULT_VIEW,
  SEARCH_PRESETS,
  distinctFolderCount,
  filterForView,
  searchRequestFor,
  withDefaultView,
  withFavoritesView,
  withFolderView,
  withLabelView,
  withListView,
} from "./library-view";

describe("library-view", () => {
  it("maps sidebar items to backend filters", () => {
    expect(filterForView("全部漫画")).toBe("all");
    expect(filterForView("未读")).toBe("unread");
    expect(filterForView("在读")).toBe("inProgress");
    expect(filterForView("高评分")).toBe("highlyRated");
    expect(filterForView("最近添加")).toBe("recent");
  });

  it("builds a search request with exactly one scope", () => {
    const request = searchRequestFor({
      ...DEFAULT_VIEW,
      scope: { kind: "label", id: 3 },
      folderId: 7,
      query: "星",
    });
    expect(request).toEqual({
      query: "星",
      sort: "fileName",
      direction: "asc",
      filter: "all",
      limit: 0,
      labelId: 3,
      folderId: 7,
    });
    expect(request.listId).toBeUndefined();
  });

  it("clears other scopes when switching views", () => {
    const inLabel = withLabelView(DEFAULT_VIEW, 1);
    expect(inLabel.scope).toEqual({ kind: "label", id: 1 });
    expect(inLabel.folderId).toBeNull();

    const inFolder = withFolderView(inLabel, 9);
    expect(inFolder.scope).toEqual({ kind: "all" });
    expect(inFolder.folderId).toBe(9);
    expect(inFolder.filter).toBe("all");

    const inList = withListView(inFolder, 2);
    expect(inList.scope).toEqual({ kind: "list", id: 2 });
    expect(inList.folderId).toBeNull();

    const back = withDefaultView(inList, "未读");
    expect(back.filter).toBe("unread");
    expect(back.scope).toEqual({ kind: "all" });
  });

  it("ships the preset queries from the spec", () => {
    const queries = SEARCH_PRESETS.map((preset) => preset.query);
    expect(queries).toContain("hasBeenOpened:false");
    expect(queries).toContain("hasBeenOpened:true AND read:false");
    expect(queries).toContain("rating>=4");
    expect(queries).toContain("added<7");
    expect(queries).toContain("read:true");
  });

  it("marks the favorites view and keeps it exclusive", () => {
    const favorites = withFavoritesView(DEFAULT_VIEW);
    expect(favorites.favoritesOnly).toBe(true);
    expect(favorites.scope).toEqual({ kind: "all" });
    expect(searchRequestFor(favorites).favoritesOnly).toBe(true);

    expect(withDefaultView(favorites, "全部漫画").favoritesOnly).toBe(false);
    expect(withLabelView(favorites, 3).favoritesOnly).toBe(false);
    expect(withFolderView(favorites, 9).favoritesOnly).toBe(false);
  });

  it("counts distinct folders including the library root", () => {
    expect(distinctFolderCount(["连载/a.cbz", "连载/第一卷/b.cbz", "短篇/c.cbz"])).toBe(3);
    expect(distinctFolderCount(["a.cbz", "b.cbz"])).toBe(1);
    expect(distinctFolderCount([])).toBe(0);
  });
});
