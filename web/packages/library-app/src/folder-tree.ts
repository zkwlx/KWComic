// 文件夹树的纯函数（扁平列表 → 可见行 / 面包屑）。
// 数据来源：后端 `library_folders` 返回的扁平 `FolderNodeDto[]`。
// 消费方：`FolderTree` 组件与书库应用的顶部面包屑。
import type { FolderNodeDto } from "@comic-suite/ipc";

/** 展开状态下可见的一行树节点。 */
export interface FolderTreeRow {
  node: FolderNodeDto;
  depth: number;
  hasChildren: boolean;
  expanded: boolean;
}

function childrenOf(folders: readonly FolderNodeDto[]): Map<number, FolderNodeDto[]> {
  const byParent = new Map<number, FolderNodeDto[]>();
  for (const folder of folders) {
    const siblings = byParent.get(folder.parentId);
    if (siblings) {
      siblings.push(folder);
    } else {
      byParent.set(folder.parentId, [folder]);
    }
  }
  return byParent;
}

/** 扁平列表 → 可见行（按 `parent_id` 组树，未展开的节点不下钻）。 */
export function buildFolderRows(
  folders: readonly FolderNodeDto[],
  expandedIds: readonly number[],
): FolderTreeRow[] {
  const byParent = childrenOf(folders);
  const expanded = new Set(expandedIds);
  const rows: FolderTreeRow[] = [];
  const visit = (parentId: number, depth: number): void => {
    for (const node of byParent.get(parentId) ?? []) {
      const children = byParent.get(node.id) ?? [];
      const isExpanded = expanded.has(node.id);
      rows.push({ node, depth, hasChildren: children.length > 0, expanded: isExpanded });
      if (isExpanded) {
        visit(node.id, depth + 1);
      }
    }
  };
  visit(0, 0);
  return rows;
}

/** 从库根到目标目录的路径（面包屑；目录不存在时返回空数组）。 */
export function folderPath(
  folders: readonly FolderNodeDto[],
  folderId: number | null,
): FolderNodeDto[] {
  if (folderId === null) return [];
  const byId = new Map(folders.map((folder) => [folder.id, folder]));
  const path: FolderNodeDto[] = [];
  let cursor = byId.get(folderId);
  while (cursor) {
    path.unshift(cursor);
    cursor = cursor.parentId === 0 ? undefined : byId.get(cursor.parentId);
  }
  return path;
}

/** 目录本身 + 全部祖先目录的 id（默认展开祖先用）。 */
export function folderAncestors(
  folders: readonly FolderNodeDto[],
  folderId: number | null,
): number[] {
  if (folderId === null) return [];
  const byId = new Map(folders.map((folder) => [folder.id, folder]));
  const ids: number[] = [];
  let cursor = byId.get(folderId)?.parentId ?? 0;
  while (cursor !== 0) {
    ids.push(cursor);
    cursor = byId.get(cursor)?.parentId ?? 0;
  }
  return ids;
}
