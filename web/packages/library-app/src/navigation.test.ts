import { describe, expect, it } from "vitest";

import { DEFAULT_VIEW, type ViewState } from "./library-view";
import {
  NAVIGATION_LIMIT,
  canGoBack,
  canGoForward,
  currentEntry,
  emptyNavigation,
  goBack,
  goForward,
  parseNavigation,
  pushEntry,
  replaceEntry,
  resolveFolderFallback,
  sameScope,
  sameView,
  serializeNavigation,
  type NavigationSnapshot,
} from "./navigation";

function view(overrides: Partial<ViewState> = {}): ViewState {
  return { ...DEFAULT_VIEW, ...overrides };
}

function snapshot(overrides: Partial<NavigationSnapshot> = {}): NavigationSnapshot {
  return {
    view: view(),
    selected: [],
    activeComicId: null,
    scrollTop: 0,
    folderPath: null,
    ...overrides,
  };
}

describe("navigation stack", () => {
  it("压栈 / 后退 / 前进，并在新导航后丢弃前进分支", () => {
    let state = emptyNavigation(snapshot());
    state = pushEntry(state, snapshot({ view: view({ favoritesOnly: true }) }));
    state = pushEntry(state, snapshot({ view: view({ query: "star" }) }));
    expect(canGoBack(state)).toBe(true);
    expect(canGoForward(state)).toBe(false);

    state = goBack(state);
    expect(currentEntry(state).view.favoritesOnly).toBe(true);
    expect(canGoForward(state)).toBe(true);

    // 后退后再导航 → 前进分支被丢弃（浏览器语义）
    state = pushEntry(state, snapshot({ view: view({ filter: "unread" }) }));
    expect(canGoForward(state)).toBe(false);
    expect(currentEntry(state).view.filter).toBe("unread");
  });

  it("超过上限时丢掉最旧的层，且越界前进/后退不动", () => {
    let state = emptyNavigation(snapshot({ view: view({ query: "entry-0" }) }));
    for (let index = 1; index < NAVIGATION_LIMIT + 10; index += 1) {
      state = pushEntry(state, snapshot({ view: view({ query: `entry-${index}` }) }));
    }
    expect(state.entries).toHaveLength(NAVIGATION_LIMIT);
    expect(state.entries[0]?.view.query).toBe("entry-10");
    expect(currentEntry(state).view.query).toBe(`entry-${NAVIGATION_LIMIT + 9}`);

    let back = state;
    for (let index = 0; index < NAVIGATION_LIMIT + 5; index += 1) back = goBack(back);
    expect(canGoBack(back)).toBe(false);
    expect(back).toEqual(goBack(back));
    let forward = state;
    for (let index = 0; index < 5; index += 1) forward = goForward(forward);
    expect(forward).toEqual(state);
  });

  it("搜索/排序属于就地替换，范围变化才算新的一层", () => {
    const base = view({ query: "a" });
    expect(sameScope(base, view({ query: "b", sort: "rating" }))).toBe(true);
    expect(sameView(base, view({ query: "b" }))).toBe(false);
    expect(sameScope(base, view({ filter: "unread" }))).toBe(true);
    expect(sameScope(base, view({ favoritesOnly: true }))).toBe(false);
    expect(sameScope(base, view({ folderId: 3 }))).toBe(false);
    expect(sameScope(base, view({ scope: { kind: "label", id: 2 } }))).toBe(false);

    let state = emptyNavigation(snapshot({ view: base }));
    state = pushEntry(state, snapshot({ view: view({ favoritesOnly: true }) }));
    const before = state.entries.length;
    state = replaceEntry(state, snapshot({ view: view({ favoritesOnly: true, sort: "rating" }) }));
    expect(state.entries).toHaveLength(before);
    expect(currentEntry(state).view.sort).toBe("rating");
  });

  it("序列化 → 解析可往返；非法内容一律返回 null", () => {
    let state = emptyNavigation(snapshot({ selected: [1, 2], scrollTop: 120 }));
    state = pushEntry(state, snapshot({ view: view({ query: "star" }), activeComicId: 7 }));
    const restored = parseNavigation(serializeNavigation(state));
    expect(restored).toEqual(state);

    expect(parseNavigation(null)).toBeNull();
    expect(parseNavigation("")).toBeNull();
    expect(parseNavigation("{")).toBeNull();
    expect(parseNavigation('{"entries":[],"index":0}')).toBeNull();
    expect(parseNavigation('{"entries":[{"view":{}}],"index":0}')).toBeNull();
    expect(
      parseNavigation(
        '{"entries":[{"view":{"query":"","sort":"nope","direction":"asc","filter":"all","scope":{"kind":"all"},"folderId":null,"favoritesOnly":false},"selected":[],"activeComicId":null,"scrollTop":0,"folderPath":null}],"index":0}',
      ),
    ).toBeNull();
    // 索引越界会被夹到有效范围
    const clamped = parseNavigation(
      '{"entries":[{"view":{"query":"","sort":"fileName","direction":"asc","filter":"all","scope":{"kind":"all"},"folderId":null,"favoritesOnly":false},"selected":[],"activeComicId":null,"scrollTop":-5,"folderPath":null}],"index":9}',
    );
    expect(clamped?.index).toBe(0);
    expect(clamped?.entries[0]?.scrollTop).toBe(0);
  });
});

describe("resolveFolderFallback", () => {
  const folders = [
    { id: 1, parentId: 0, name: "连载", path: "连载", comicCount: 0, totalComicCount: 3, folderCount: 1 },
    { id: 2, parentId: 1, name: "第一卷", path: "连载/第一卷", comicCount: 3, totalComicCount: 3, folderCount: 0 },
  ];

  it("目录还在时原样返回", () => {
    expect(resolveFolderFallback(folders, "连载/第一卷")).toEqual({
      folderId: 2,
      folderPath: "连载/第一卷",
      missing: false,
    });
  });

  it("目录被删后回退到最近的可用父目录", () => {
    expect(resolveFolderFallback(folders, "连载/第二卷")).toEqual({
      folderId: 1,
      folderPath: "连载",
      missing: true,
    });
  });

  it("父目录也都不在时回到库根", () => {
    expect(resolveFolderFallback(folders, "已删除/子目录")).toEqual({
      folderId: null,
      folderPath: null,
      missing: true,
    });
    expect(resolveFolderFallback(folders, null)).toEqual({
      folderId: null,
      folderPath: null,
      missing: false,
    });
  });
});
