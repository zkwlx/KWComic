// 书库导航栈（见 docs/05 LIB-38）：前进/后退 + 视图状态与滚动位置恢复。
//
// 数据来源：用户在各视图间的切换（侧栏、目录树、搜索）与网格滚动位置；
// 消费方：`useLibraryData`（栈与持久化）与 `App`（工具栏按钮 / ⌘[ / ⌘]）。
// 持久化到库级设置 `lastNavigationState`，因此重开应用能回到退出前的位置。
import type { FolderNodeDto } from "@comic-suite/ipc";

import type { ViewState } from "./library-view";

/** 栈深上限（docs/05 LIB-38：最多 50 层）。 */
export const NAVIGATION_LIMIT = 50;

/** 一层导航：视图 + 选中项 + 滚动位置。 */
export interface NavigationSnapshot {
  view: ViewState;
  selected: number[];
  activeComicId: number | null;
  scrollTop: number;
  /** 目录视图的相对路径（目录被删/改名后按它回退到最近可用父目录）。 */
  folderPath: string | null;
}

export interface NavigationState {
  entries: NavigationSnapshot[];
  /** 当前所在层（0 起）；栈永不为空。 */
  index: number;
}

export function emptyNavigation(entry: NavigationSnapshot): NavigationState {
  return { entries: [entry], index: 0 };
}

export function currentEntry(state: NavigationState): NavigationSnapshot {
  return state.entries[state.index] ?? state.entries[0]!;
}

export function canGoBack(state: NavigationState): boolean {
  return state.index > 0;
}

export function canGoForward(state: NavigationState): boolean {
  return state.index < state.entries.length - 1;
}

/**
 * 压入一层：先丢掉前进分支（浏览器语义），再按上限从头部截断。
 * 新层与当前层完全相同时不重复压栈，避免按钮点两下不动。
 */
export function pushEntry(
  state: NavigationState,
  entry: NavigationSnapshot,
): NavigationState {
  const head = state.entries.slice(0, state.index + 1);
  if (head.length > 0 && sameEntry(head[head.length - 1]!, entry)) return state;
  const entries = [...head, entry];
  const trimmed = entries.length > NAVIGATION_LIMIT ? entries.slice(entries.length - NAVIGATION_LIMIT) : entries;
  return { entries: trimmed, index: trimmed.length - 1 };
}

/** 就地替换当前层（搜索词/排序这类「细化」不算新的一层）。 */
export function replaceEntry(
  state: NavigationState,
  entry: NavigationSnapshot,
): NavigationState {
  if (state.entries.length === 0) return emptyNavigation(entry);
  const entries = state.entries.map((existing, index) =>
    index === state.index ? entry : existing,
  );
  return { entries, index: state.index };
}

export function goBack(state: NavigationState): NavigationState {
  return canGoBack(state) ? { entries: state.entries, index: state.index - 1 } : state;
}

export function goForward(state: NavigationState): NavigationState {
  return canGoForward(state) ? { entries: state.entries, index: state.index + 1 } : state;
}

/** 范围（侧栏/目录/收藏）是否相同——决定压栈还是就地替换。 */
export function sameScope(a: ViewState, b: ViewState): boolean {
  return (
    a.scope.kind === b.scope.kind &&
    a.scope.id === b.scope.id &&
    a.folderId === b.folderId &&
    a.favoritesOnly === b.favoritesOnly
  );
}

/** 视图是否完全一致（含关键词与排序；用于识别「视图变化来自导航层」）。 */
export function sameView(a: ViewState, b: ViewState): boolean {
  return (
    sameScope(a, b) &&
    a.query === b.query &&
    a.sort === b.sort &&
    a.direction === b.direction &&
    a.filter === b.filter
  );
}

export function sameEntry(a: NavigationSnapshot, b: NavigationSnapshot): boolean {
  return (
    sameScope(a.view, b.view) &&
    a.view.query === b.view.query &&
    a.view.sort === b.view.sort &&
    a.view.direction === b.view.direction &&
    a.folderPath === b.folderPath &&
    a.activeComicId === b.activeComicId &&
    a.scrollTop === b.scrollTop &&
    a.selected.length === b.selected.length &&
    a.selected.every((id, index) => id === b.selected[index])
  );
}

/** 序列化（持久化到 `library_settings.lastNavigationState`）。 */
export function serializeNavigation(state: NavigationState): string {
  return JSON.stringify(state);
}

/**
 * 解析持久化的导航栈。外部输入用 `unknown` 收窄，任何不合法都返回 null
 * （而不是猜测结构），由调用方回落到默认视图。
 */
export function parseNavigation(raw: string | null | undefined): NavigationState | null {
  if (typeof raw !== "string" || raw.trim() === "") return null;
  let decoded: unknown;
  try {
    decoded = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!isRecord(decoded)) return null;
  const entries = decoded["entries"];
  const index = decoded["index"];
  if (!Array.isArray(entries) || typeof index !== "number") return null;
  const parsed: NavigationSnapshot[] = [];
  for (const entry of entries) {
    const snapshot = parseEntry(entry);
    if (snapshot === null) return null;
    parsed.push(snapshot);
  }
  if (parsed.length === 0) return null;
  const bounded = Math.min(Math.max(Math.trunc(index), 0), parsed.length - 1);
  return { entries: parsed.slice(0, NAVIGATION_LIMIT), index: Math.min(bounded, parsed.length - 1) };
}

function parseEntry(value: unknown): NavigationSnapshot | null {
  if (!isRecord(value)) return null;
  const view = parseView(value["view"]);
  if (view === null) return null;
  const selectedRaw = value["selected"];
  if (!Array.isArray(selectedRaw)) return null;
  const selected: number[] = [];
  for (const id of selectedRaw) {
    if (typeof id !== "number" || !Number.isFinite(id)) return null;
    selected.push(id);
  }
  const activeComicId = value["activeComicId"];
  const scrollTop = value["scrollTop"];
  const folderPath = value["folderPath"];
  if (activeComicId !== null && typeof activeComicId !== "number") return null;
  return {
    view,
    selected,
    activeComicId: typeof activeComicId === "number" ? activeComicId : null,
    scrollTop: typeof scrollTop === "number" && Number.isFinite(scrollTop) ? Math.max(0, scrollTop) : 0,
    folderPath: typeof folderPath === "string" ? folderPath : null,
  };
}

function parseView(value: unknown): ViewState | null {
  if (!isRecord(value)) return null;
  const query = value["query"];
  const sort = value["sort"];
  const direction = value["direction"];
  const filter = value["filter"];
  const folderId = value["folderId"];
  const favoritesOnly = value["favoritesOnly"];
  const scope = parseScope(value["scope"]);
  if (
    typeof query !== "string" ||
    !SORT_KEYS.includes(sort as string) ||
    (direction !== "asc" && direction !== "desc") ||
    !FILTERS.includes(filter as string) ||
    scope === null ||
    (folderId !== null && typeof folderId !== "number") ||
    typeof favoritesOnly !== "boolean"
  ) {
    return null;
  }
  return {
    query,
    sort: sort as ViewState["sort"],
    direction,
    filter: filter as ViewState["filter"],
    scope,
    folderId: typeof folderId === "number" ? folderId : null,
    favoritesOnly,
  };
}

function parseScope(value: unknown): ViewState["scope"] | null {
  if (!isRecord(value)) return null;
  const kind = value["kind"];
  const id = value["id"];
  if (kind === "all") return { kind: "all" };
  if ((kind === "label" || kind === "list") && (id === undefined || typeof id === "number")) {
    return id === undefined ? { kind } : { kind, id };
  }
  return null;
}

const SORT_KEYS: readonly string[] = [
  "fileName",
  "title",
  "series",
  "number",
  "volume",
  "publisher",
  "year",
  "rating",
  "pageCount",
  "size",
  "added",
  "lastOpened",
];
const FILTERS: readonly string[] = ["all", "unread", "inProgress", "highlyRated", "recent"];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** 目录回退结果：目录还在 → 原样返回；不在 → 最近的可用父目录（或库根）。 */
export interface FolderFallback {
  folderId: number | null;
  folderPath: string | null;
  /** 目录已不存在（界面需要提示）。 */
  missing: boolean;
}

/**
 * 目录被删除/改名后按路径回退到最近的可用父目录（docs/05 LIB-38 边界）。
 * 找不到任何父目录时回到库根（`folderId = null`）。
 */
export function resolveFolderFallback(
  folders: readonly FolderNodeDto[],
  folderPath: string | null,
): FolderFallback {
  if (folderPath === null) return { folderId: null, folderPath: null, missing: false };
  const byPath = new Map(folders.map((folder) => [folder.path, folder] as const));
  if (byPath.has(folderPath)) {
    return { folderId: byPath.get(folderPath)!.id, folderPath, missing: false };
  }
  const segments = folderPath.split("/").filter((segment) => segment !== "");
  while (segments.length > 0) {
    segments.pop();
    const candidate = segments.join("/");
    const folder = byPath.get(candidate);
    if (folder !== undefined) {
      return { folderId: folder.id, folderPath: candidate, missing: true };
    }
  }
  return { folderId: null, folderPath: null, missing: true };
}
