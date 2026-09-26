// 封面网格（见 docs/05 LIB-08）：选择、评分角标、右键菜单入口；
// 阅读列表视图下额外提供序号与拖拽排序（LIB-16）。
// 数据来源：`library_search` 的 `ComicRowDto[]`；排序结果由父组件回写后端。
import { useState } from "react";

import type { ComicRowDto } from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface ComicGridProps {
  comics: readonly ComicRowDto[];
  selected: readonly number[];
  /** 传入表示当前视图支持拖拽排序（阅读列表），并在卡片上显示序号。 */
  onReorder?: (orderedIds: number[]) => void;
  onToggleSelected: (comicId: number) => void;
  onActivate: (comicId: number) => void;
  onOpen: (comic: ComicRowDto) => void;
  onContextMenu: (comicId: number, x: number, y: number) => void;
  onRate: (comicId: number, rating: number) => void;
  onToggleFavorite: (comicId: number, favorite: boolean) => void;
}

/** 把被拖动项移动到目标位置，返回新顺序的 id 列表。 */
export function moveComicId(
  comicIds: readonly number[],
  draggedId: number,
  targetId: number,
): number[] {
  const next = [...comicIds];
  const from = next.indexOf(draggedId);
  const to = next.indexOf(targetId);
  if (from < 0 || to < 0 || from === to) return next;
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}

export function ComicGrid({
  comics,
  selected,
  onReorder,
  onToggleSelected,
  onActivate,
  onOpen,
  onContextMenu,
  onRate,
  onToggleFavorite,
}: ComicGridProps) {
  const [draggedId, setDraggedId] = useState<number | null>(null);
  const [dropTargetId, setDropTargetId] = useState<number | null>(null);

  const handleDrop = (targetId: number) => {
    if (onReorder && draggedId !== null) {
      onReorder(moveComicId(comics.map((comic) => comic.id), draggedId, targetId));
    }
    setDraggedId(null);
    setDropTargetId(null);
  };

  return (
    <div className={styles.grid} data-testid="comic-grid">
      {comics.map((comic, index) => (
        <div
          key={comic.id}
          role="button"
          tabIndex={0}
          className={`${styles.comicCard} ${
            dropTargetId === comic.id && draggedId !== null && draggedId !== comic.id
              ? styles.comicCardDropTarget
              : ""
          }`}
          data-testid="comic-card"
          draggable={onReorder !== undefined}
          onClick={() => onActivate(comic.id)}
          onDoubleClick={() => onOpen(comic)}
          onKeyDown={(event) => {
            if (event.key === "Enter") onOpen(comic);
            if (event.key === " ") {
              event.preventDefault();
              onActivate(comic.id);
            }
          }}
          onContextMenu={(event) => {
            event.preventDefault();
            onContextMenu(comic.id, event.clientX, event.clientY);
          }}
          onDragStart={(event) => {
            if (!onReorder) return;
            setDraggedId(comic.id);
            const transfer = event.dataTransfer;
            if (transfer) {
              transfer.effectAllowed = "move";
              transfer.setData("text/plain", String(comic.id));
            }
          }}
          onDragOver={(event) => {
            if (!onReorder || draggedId === null) return;
            event.preventDefault();
            if (event.dataTransfer) event.dataTransfer.dropEffect = "move";
            setDropTargetId(comic.id);
          }}
          onDrop={(event) => {
            if (!onReorder) return;
            event.preventDefault();
            handleDrop(comic.id);
          }}
          onDragEnd={() => {
            setDraggedId(null);
            setDropTargetId(null);
          }}
          title={`${comic.fileName}${onReorder ? "（拖拽调整列表顺序）" : "（双击用阅读器打开）"}`}
        >
          <label
            className={styles.comicMeta}
            onClick={(event) => event.stopPropagation()}
            onDoubleClick={(event) => event.stopPropagation()}
          >
            <input
              type="checkbox"
              aria-label={`选择 ${comic.fileName}`}
              checked={selected.includes(comic.id)}
              onChange={() => onToggleSelected(comic.id)}
            />
            {onReorder ? ` #${index + 1} · ${comic.pageCount} 页` : ` ${comic.pageCount} 页`}
          </label>
          {comic.hasCover ? (
            <img
              className={styles.comicCover}
              src={`cover://thumb/${comic.id}`}
              alt={comic.fileName}
              loading="lazy"
            />
          ) : (
            <div className={styles.gridCover} />
          )}
          <span className={styles.comicTitle}>
            {comic.series ? `${comic.series}${comic.number ? ` #${comic.number}` : ""}` : comic.fileName}
          </span>
          <span className={styles.comicMeta}>
            {`${comic.pageCount} 页${comic.writer ? ` · ${comic.writer}` : ""}`}
          </span>
          <span
            className={styles.comicMeta}
            onClick={(event) => event.stopPropagation()}
            onDoubleClick={(event) => event.stopPropagation()}
          >
            <button
              type="button"
              aria-label={`${comic.favorite ? "取消收藏" : "收藏"} ${comic.fileName}`}
              data-testid="favorite-toggle"
              className={styles.favoriteToggle}
              style={{ color: comic.favorite ? "var(--cs-danger)" : "var(--cs-border)" }}
              onClick={() => onToggleFavorite(comic.id, !comic.favorite)}
            >
              {comic.favorite ? "♥" : "♡"}
            </button>
            {[1, 2, 3, 4, 5].map((star) => (
              <button
                key={star}
                type="button"
                aria-label={`评 ${star} 星`}
                data-testid={`rate-${star}`}
                onClick={() => onRate(comic.id, comic.rating === star ? 0 : star)}
                className={styles.ratingStar}
                style={{ color: comic.rating >= star ? "var(--cs-warning)" : "var(--cs-border)" }}
              >
                ★
              </button>
            ))}
          </span>
          {comic.missing ? (
            <span className={styles.comicMeta} style={{ color: "var(--cs-danger)" }}>
              ⚠ 文件缺失
            </span>
          ) : null}
          <span className={styles.comicMeta}>
            {comic.read
              ? "☑ 已读"
              : comic.currentPage > 1
                ? `▶ 读到 ${comic.currentPage} 页`
                : "○ 未读"}
            {comic.rating > 0 ? ` · ★${comic.rating}` : ""}
          </span>
        </div>
      ))}
    </div>
  );
}
