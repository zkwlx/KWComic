// 网格视图状态的纯函数（见 docs/05 LIB-08~LIB-17）。
// 数据来源：侧栏/工具栏的用户操作；消费方：`useLibraryData` 的查询与 `App` 的面包屑。
import type { LibraryFilter, LibrarySearchRequest, LibrarySortKey } from "@comic-suite/ipc";

/** 侧栏范围：整个库 / 某个标签 / 某个阅读列表。 */
export interface ViewScope {
  kind: "all" | "label" | "list";
  id?: number;
}

/** 网格的完整视图状态（唯一数据来源）。 */
export interface ViewState {
  query: string;
  sort: LibrarySortKey;
  filter: LibraryFilter;
  scope: ViewScope;
  folderId: number | null;
}

export const DEFAULT_VIEW: ViewState = {
  query: "",
  sort: "fileName",
  filter: "all",
  scope: { kind: "all" },
  folderId: null,
};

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
    filter: state.filter,
    limit: 0,
    ...(state.scope.kind === "label" && state.scope.id !== undefined
      ? { labelId: state.scope.id }
      : {}),
    ...(state.scope.kind === "list" && state.scope.id !== undefined
      ? { listId: state.scope.id }
      : {}),
    ...(state.folderId !== null ? { folderId: state.folderId } : {}),
  };
}

/** 默认列表视图：清掉标签/列表/目录范围，保留关键词与排序。 */
export function withDefaultView(current: ViewState, item: string): ViewState {
  return { ...current, filter: filterForView(item), scope: { kind: "all" }, folderId: null };
}

export function withLabelView(current: ViewState, labelId: number): ViewState {
  return { ...current, filter: "all", scope: { kind: "label", id: labelId }, folderId: null };
}

export function withListView(current: ViewState, listId: number): ViewState {
  return { ...current, filter: "all", scope: { kind: "list", id: listId }, folderId: null };
}

/** 目录视图：目录只与默认筛选组合，避免“标签 + 目录”语义含混。 */
export function withFolderView(current: ViewState, folderId: number): ViewState {
  return { ...current, filter: "all", scope: { kind: "all" }, folderId };
}
