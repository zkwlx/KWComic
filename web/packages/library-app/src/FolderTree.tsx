// 左侧文件夹树（见 docs/05 LIB-09）：展开/折叠 + 单击导航 + ↑↓←→ 键盘导航。
// 数据来源：后端 `library_folders`；展开状态由父组件持久化。
// > 200 行时按固定行高虚拟化（docs/10 第 6 节），键盘导航会自动把目标行滚入视口。
import { useEffect, useRef, useState, type KeyboardEvent } from "react";

import type { FolderNodeDto } from "@comic-suite/ipc";

import { useVirtualizer } from "@tanstack/react-virtual";

import { buildFolderRows, type FolderTreeRow } from "./folder-tree";
import styles from "./library.module.css";

/** 树行高（px），虚拟化按它计算偏移。 */
export const TREE_ROW_HEIGHT = 24;
const VIRTUALIZE_THRESHOLD = 200;

export interface FolderTreeProps {
  folders: readonly FolderNodeDto[];
  activeFolderId: number | null;
  expandedIds: readonly number[];
  onSelect: (folderId: number) => void;
  onToggle: (folderId: number) => void;
  /** 目录右键（LIB-09）：更新此文件夹 / 在访达中显示。 */
  onContextMenu?: (folderId: number, x: number, y: number) => void;
}

/** 目录树；空库或没有目录时不渲染任何内容（父组件负责空态文案）。 */
export function FolderTree({
  folders,
  activeFolderId,
  expandedIds,
  onSelect,
  onToggle,
  onContextMenu,
}: FolderTreeProps) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [pendingFocusIndex, setPendingFocusIndex] = useState<number | null>(null);
  const rows = buildFolderRows(folders, expandedIds);
  const virtualized = rows.length > VIRTUALIZE_THRESHOLD;
  const rowVirtualizer = useVirtualizer({
    count: virtualized ? rows.length : 0,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => TREE_ROW_HEIGHT,
    overscan: 6,
  });
  const virtualRows = virtualized
    ? rowVirtualizer.getVirtualItems().map((item) => ({ row: rows[item.index], index: item.index, start: item.start }))
    : rows.map((row, index) => ({ row, index, start: index * TREE_ROW_HEIGHT }));

  const rowElement = (index: number) =>
    scrollRef.current?.querySelector<HTMLButtonElement>(`[data-folder-index="${index}"]`);

  const focusRowAt = (index: number) => {
    const clamped = Math.min(Math.max(index, 0), Math.max(rows.length - 1, 0));
    const element = rowElement(clamped);
    if (element) {
      element.focus();
      return;
    }
    // 目标行不在可视窗口内：先滚动到该行，渲染后再聚焦
    if (virtualized) rowVirtualizer.scrollToIndex(clamped, { align: "auto" });
    setPendingFocusIndex(clamped);
  };

  useEffect(() => {
    if (pendingFocusIndex === null) return;
    const element = rowElement(pendingFocusIndex);
    if (element) {
      element.focus();
      setPendingFocusIndex(null);
    }
    // 键盘把目标行滚入视口后，virtualRows 会变化并触发聚焦
  }, [pendingFocusIndex, rows.length, virtualRows.length]);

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
      case "ArrowLeft": {
        event.preventDefault();
        if (row.expanded) {
          onToggle(row.node.id);
        } else {
          const parentIndex = rows.findIndex((item) => item.node.id === row.node.parentId);
          if (parentIndex >= 0) focusRowAt(parentIndex);
        }
        break;
      }
      default:
        break;
    }
  };

  if (rows.length === 0) return null;

  const visibleRows = virtualRows.flatMap((item) =>
    item.row ? [{ row: item.row, index: item.index }] : [],
  );

  return (
    <div
      ref={scrollRef}
      role="tree"
      aria-label="文件夹"
      data-testid="folder-tree"
      className={virtualized ? styles.treeScroll : undefined}
    >
      <div
        style={virtualized ? { height: rowVirtualizer.getTotalSize(), position: "relative" } : undefined}
      >
        {visibleRows.map(({ row, index }) => (
          <div
            key={row.node.id}
            role="treeitem"
            aria-level={row.depth + 1}
            aria-selected={activeFolderId === row.node.id}
            {...(row.hasChildren ? { "aria-expanded": row.expanded } : {})}
            className={styles.treeRow}
            style={
              virtualized
                ? {
                    position: "absolute",
                    top: virtualRows.find((item) => item.index === index)?.start ?? 0,
                    left: 0,
                    right: 0,
                    height: TREE_ROW_HEIGHT,
                    paddingLeft: 4 + row.depth * 12,
                  }
                : { paddingLeft: 4 + row.depth * 12 }
            }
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
              data-folder-index={index}
              data-testid="folder-item"
              className={`${styles.treeItem} ${
                activeFolderId === row.node.id ? styles.sidebarItemActive : ""
              }`}
              title={`${row.node.path}（直属 ${row.node.comicCount} 部 · 子目录 ${row.node.folderCount} 个）`}
              onClick={() => onSelect(row.node.id)}
              onContextMenu={(event) => {
                if (!onContextMenu) return;
                event.preventDefault();
                onContextMenu(row.node.id, event.clientX, event.clientY);
              }}
              onKeyDown={(event) => handleKeyDown(event, row, index)}
            >
              <span className={styles.treeName}>{row.node.name}</span>
              <span className={styles.sidebarCount}>{row.node.totalComicCount}</span>
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
