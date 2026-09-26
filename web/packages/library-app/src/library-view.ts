// 网格视图状态的纯函数（见 docs/05 LIB-08~LIB-17）。
// 数据来源：侧栏/工具栏的用户操作；消费方：`useLibraryData` 的查询与 `App` 的面包屑。
import type {
  LibraryFilter,
  LibrarySearchRequest,
  LibrarySortDirection,
  LibrarySortKey,
} from "@comic-suite/ipc";

/** 侧栏范围：整个库 / 某个标签 / 某个阅读列表。 */
export interface ViewScope {
  kind: "all" | "label" | "list";
  id?: number;
}

/** 网格的完整视图状态（唯一数据来源）。 */
export interface ViewState {
  query: string;
  sort: LibrarySortKey;
  direction: LibrarySortDirection;
  filter: LibraryFilter;
  scope: ViewScope;
  folderId: number | null;
  /** 只看收藏（系统默认列表，见 LIB-17）。 */
  favoritesOnly: boolean;
}

export const DEFAULT_VIEW: ViewState = {
  query: "",
  sort: "fileName",
  direction: "asc",
  filter: "all",
  scope: { kind: "all" },
  folderId: null,
  favoritesOnly: false,
};

/** 搜索框右侧的快捷预设（内置查询，见 `docs/05` LIB-10）。 */
export const SEARCH_PRESETS: readonly { label: string; query: string }[] = [
  { label: "未读", query: "hasBeenOpened:false" },
  { label: "在读", query: "hasBeenOpened:true AND read:false" },
  { label: "高评分", query: "rating>=4" },
  { label: "最近添加", query: "added<7" },
  { label: "已读完", query: "read:true" },
  { label: "已收藏", query: "list:favorites" },
];

/** 标签调色板（与后端 `LABEL_COLORS` 一致，见 LIB-15）。 */
export const LABEL_COLORS: readonly string[] = [
  "#E4572E",
  "#F3A712",
  "#A8C256",
  "#2E9E5B",
  "#2F6FEB",
  "#8E5BD9",
  "#D94F8A",
  "#6B6B70",
];

/** 漫画类型（LIB-12）：与后端的 type 枚举一致。 */
export const COMIC_TYPES: readonly { id: number; label: string }[] = [
  { id: 0, label: "漫画书" },
  { id: 1, label: "漫画" },
  { id: 2, label: "美漫" },
  { id: 3, label: "网络漫画" },
  { id: 4, label: "四格" },
];

/** 类型 id → 展示名。 */
export function comicTypeLabel(typeId: number): string {
  return COMIC_TYPES.find((type) => type.id === typeId)?.label ?? "漫画书";
}

/** 搜索结果覆盖的目录数（按漫画相对路径的父目录去重；根目录记为空串）。 */
export function distinctFolderCount(paths: readonly string[]): number {
  const folders = new Set<string>();
  for (const path of paths) {
    const separator = path.lastIndexOf("/");
    folders.add(separator === -1 ? "" : path.slice(0, separator));
  }
  return folders.size;
}

/** 侧栏默认列表 → 后端筛选（见 docs/05 LIB-12/LIB-17）。 */
export function filterForView(view: string): LibraryFilter {
  return view === "未读"
    ? "unread"
    : view === "在读"
      ? "inProgress"
      : view === "高评分"
        ? "highlyRated"
        : view === "最近添加"
          ? "recent"
          : "all";
}

/** 视图状态 → 后端请求（唯一构造点，避免任何一个范围参数漏传）。 */
export function searchRequestFor(state: ViewState): LibrarySearchRequest {
  return {
    query: state.query,
    sort: state.sort,
    direction: state.direction,
    filter: state.filter,
    limit: 0,
    ...(state.scope.kind === "label" && state.scope.id !== undefined
      ? { labelId: state.scope.id }
      : {}),
    ...(state.scope.kind === "list" && state.scope.id !== undefined
      ? { listId: state.scope.id }
      : {}),
    ...(state.folderId !== null ? { folderId: state.folderId } : {}),
    ...(state.favoritesOnly ? { favoritesOnly: true } : {}),
  };
}

/** 默认列表视图：清掉标签/列表/目录范围，保留关键词与排序。 */
export function withDefaultView(current: ViewState, item: string): ViewState {
  return {
    ...current,
    filter: filterForView(item),
    scope: { kind: "all" },
    folderId: null,
    favoritesOnly: false,
  };
}

/** 收藏视图（LIB-17）：只保留收藏范围。 */
export function withFavoritesView(current: ViewState): ViewState {
  return {
    ...current,
    filter: "all",
    scope: { kind: "all" },
    folderId: null,
    favoritesOnly: true,
  };
}

export function withLabelView(current: ViewState, labelId: number): ViewState {
  return {
    ...current,
    filter: "all",
    scope: { kind: "label", id: labelId },
    folderId: null,
    favoritesOnly: false,
  };
}

export function withListView(current: ViewState, listId: number): ViewState {
  return {
    ...current,
    filter: "all",
    scope: { kind: "list", id: listId },
    folderId: null,
    favoritesOnly: false,
  };
}

/** 目录视图：目录只与默认筛选组合，避免“标签 + 目录”语义含混。 */
export function withFolderView(current: ViewState, folderId: number): ViewState {
  return {
    ...current,
    filter: "all",
    scope: { kind: "all" },
    folderId,
    favoritesOnly: false,
  };
}
