// 左侧文件夹树（见 docs/05 LIB-09）：展开/折叠 + 单击导航 + ↑↓←→ 键盘导航。
// 数据来源：后端 `library_folders`；展开状态由父组件持久化。
import { useRef, type KeyboardEvent } from "react";

import type { FolderNodeDto } from "@comic-suite/ipc";

import { buildFolderRows, type FolderTreeRow } from "./folder-tree";
import styles from "./library.module.css";

export interface FolderTreeProps {
  folders: readonly FolderNodeDto[];
  activeFolderId: number | null;
  expandedIds: readonly number[];
  onSelect: (folderId: number) => void;
  onToggle: (folderId: number) => void;
}

/** 目录树；空库或没有目录时不渲染任何内容（父组件负责空态文案）。 */
export function FolderTree({
  folders,
  activeFolderId,
  expandedIds,
  onSelect,
  onToggle,
}: FolderTreeProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const rows = buildFolderRows(folders, expandedIds);

  const focusRowAt = (index: number) => {
    const buttons = containerRef.current?.querySelectorAll<HTMLButtonElement>("[data-folder-row]");
    if (!buttons || buttons.length === 0) return;
    const clamped = Math.min(Math.max(index, 0), buttons.length - 1);
    buttons[clamped]?.focus();
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>, row: FolderTreeRow, index: number) => {
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        focusRowAt(index + 1);
        break;
      case "ArrowUp":
        event.preventDefault();
        focusRowAt(index - 1);
        break;
      case "ArrowRight":
        event.preventDefault();
        if (row.hasChildren && !row.expanded) {
          onToggle(row.node.id);
        } else if (row.hasChildren) {
          focusRowAt(index + 1);
        }
        break;
      case "ArrowLeft":
        event.preventDefault();
        if (row.expanded) {
          onToggle(row.node.id);
        } else {
          const parentId = row.node.parentId;
          const parentIndex = rows.findIndex((item) => item.node.id === parentId);
          if (parentIndex >= 0) focusRowAt(parentIndex);
        }
        break;
      default:
        break;
    }
  };

  if (rows.length === 0) return null;

  return (
    <div ref={containerRef} role="tree" aria-label="文件夹">
      {rows.map((row, index) => (
        <div
          key={row.node.id}
          role="treeitem"
          aria-level={row.depth + 1}
          aria-selected={activeFolderId === row.node.id}
          {...(row.hasChildren ? { "aria-expanded": row.expanded } : {})}
          className={styles.treeRow}
          style={{ paddingLeft: 4 + row.depth * 12 }}
        >
          <button
            type="button"
            className={styles.treeDisclosure}
            data-testid={`folder-toggle-${row.node.id}`}
            aria-label={`${row.expanded ? "折叠" : "展开"} ${row.node.name}`}
            disabled={!row.hasChildren}
            onClick={() => onToggle(row.node.id)}
          >
            {row.hasChildren ? (row.expanded ? "▾" : "▸") : "·"}
          </button>
          <button
            type="button"
            data-folder-row
            data-testid="folder-item"
            className={`${styles.treeItem} ${
              activeFolderId === row.node.id ? styles.sidebarItemActive : ""
            }`}
            title={`${row.node.path}（直属 ${row.node.comicCount} 部 · 子目录 ${row.node.folderCount} 个）`}
            onClick={() => onSelect(row.node.id)}
            onKeyDown={(event) => handleKeyDown(event, row, index)}
          >
            <span className={styles.treeName}>{row.node.name}</span>
            <span className={styles.sidebarCount}>{row.node.totalComicCount}</span>
          </button>
        </div>
      ))}
    </div>
  );
}
