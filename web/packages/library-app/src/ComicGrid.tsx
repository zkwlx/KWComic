// 封面网格（见 docs/05 LIB-08）：选择、评分角标、右键菜单入口；
// 阅读列表视图下额外提供序号与拖拽排序（LIB-16）。
// 数据来源：`library_search` 的 `ComicRowDto[]`；排序结果由父组件回写后端。
import { useEffect, useRef, useState } from "react";

import type { ComicRowDto } from "@comic-suite/ipc";
import { useI18n } from "@comic-suite/ui";

import styles from "./library.module.css";
import { useVirtualizer } from "@tanstack/react-virtual";

import { COMIC_TYPES } from "./library-view";

/** 卡片最小宽度（决定每行几列，见 docs/05 LIB-08：3–10 列自适应）。 */
const GRID_CARD_MIN_WIDTH = 150;
/** 固定行高（封面 2:3 + 文本两行 + 元信息），虚拟化按它计算偏移。 */
export const GRID_ROW_HEIGHT = 264;

/**
 * 行高随卡片宽度变化：封面是 2:3，卡片再放标题与信息两行（约 48px）。
 * 早前固定 264px——列宽变大时封面会高出这一行，相邻行会互相叠。
 */
export function gridRowHeight(containerWidth: number, columns: number): number {
  if (columns <= 0 || containerWidth <= 0) return GRID_ROW_HEIGHT;
  const cardWidth = (containerWidth - (columns - 1) * 16) / columns;
  return Math.round(Math.max(120, cardWidth) * 1.5 + 48);
}
/** 悬停多久后弹出简要信息卡（docs/05 LIB-08）。 */
const HOVER_DELAY_MS = 600;
/** 超过该数量才虚拟化（docs/10 第 6 节：> 200 项必须虚拟化；按漫画数而不是行数判断）。 */
const VIRTUALIZE_THRESHOLD = 200;

/** 容器宽度 → 列数（3–10 列）。 */
export function columnsForWidth(width: number): number {
  if (width <= 0) return 6;
  return Math.min(10, Math.max(3, Math.floor(width / GRID_CARD_MIN_WIDTH)));
}

export interface ComicGridProps {
  comics: readonly ComicRowDto[];
  selected: readonly number[];
  /** 传入表示当前视图支持拖拽排序（阅读列表），并在卡片上显示序号。 */
  onReorder?: (orderedIds: number[]) => void;
  onToggleSelected: (comicId: number) => void;
  /** 单击卡片：`modifiers` 携带 ⌘/Ctrl 与 Shift，用于多选（LIB-08）。 */
  onActivate: (
    comicId: number,
    modifiers: { toggle: boolean; range: boolean },
  ) => void;
  /** 悬停 600 ms 后的简要信息卡（null 表示收起）。 */
  onHover?: (comicId: number | null, position: { x: number; y: number }) => void;
  /** 键盘方向键移动后的焦点变化（供父组件同步选中/信息面板）。 */
  onFocusComic?: (comicId: number) => void;
  onOpen: (comic: ComicRowDto) => void;
  onContextMenu: (comicId: number, x: number, y: number) => void;
  onRate: (comicId: number, rating: number) => void;
  /** 批量设置类型（0–4）。 */
  onSetType: (comicId: number, typeId: number) => void;
  onToggleFavorite: (comicId: number, favorite: boolean) => void;
  /** 导航恢复（LIB-38）：token 变化时把滚动位置设回 top。 */
  restoreScroll?: { top: number; token: number };
  /** 滚动位置上报（写入导航层；rAF 节流，避免频繁 setState）。 */
  onScrollPosition?: (top: number) => void;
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
  onHover,
  onFocusComic,
  onOpen,
  onContextMenu,
  onRate,
  onToggleFavorite,
  onSetType,
  restoreScroll,
  onScrollPosition,
}: ComicGridProps) {
  const { t } = useI18n();
  const [draggedId, setDraggedId] = useState<number | null>(null);
  const [dropTargetId, setDropTargetId] = useState<number | null>(null);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const hoverTimer = useRef<number | null>(null);
  const [viewportWidth, setViewportWidth] = useState(0);

  /** 方向键移动焦点：目标卡片不在视口内时先滚动再聚焦。 */
  const focusCard = (targetIndex: number) => {
    if (targetIndex < 0 || targetIndex >= comics.length) return;
    const element = scrollRef.current?.querySelector<HTMLElement>(
      `[data-comic-index="${targetIndex}"]`,
    );
    if (element) {
      element.focus();
      return;
    }
    if (scrollRef.current) {
      scrollRef.current.scrollTop = Math.floor(targetIndex / columns) * gridRowHeight(viewportWidth, columns);
    }
  };

  // 列数随容器宽度自适应（3–10 列）；jsdom 下宽度为 0 → 兜底 6 列
  useEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    const measure = () => setViewportWidth(element.clientWidth);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  // 导航恢复（LIB-38）：token 变化表示「这次是新应用的一层」，把滚动位置设回去。
  // 目标视图的数据可能还没到（列表先渲染上一批），所以挂起后等 comics 变化再试一次。
  const pendingRestore = useRef<{ top: number; token: number } | null>(null);
  useEffect(() => {
    if (restoreScroll !== undefined) pendingRestore.current = restoreScroll;
  }, [restoreScroll]);
  useEffect(() => {
    const pending = pendingRestore.current;
    const element = scrollRef.current;
    if (pending === null || element === null) return;
    element.scrollTop = pending.top;
    // 内容高度不够时浏览器会把 scrollTop 夹小，等数据到位后再应用一次
    if (pending.top === 0 || element.scrollTop === pending.top) {
      pendingRestore.current = null;
    }
  }, [comics, restoreScroll]);

  /** 滚动上报（rAF 节流；虚拟化列表滚动很密集）。 */
  const scrollReportPending = useRef(false);
  const handleScroll = () => {
    if (onScrollPosition === undefined || scrollReportPending.current) return;
    scrollReportPending.current = true;
    requestAnimationFrame(() => {
      scrollReportPending.current = false;
      onScrollPosition(scrollRef.current?.scrollTop ?? 0);
    });
  };

  const columns = columnsForWidth(viewportWidth);
  const rowHeight = gridRowHeight(viewportWidth, columns);
  const rowCount = Math.ceil(comics.length / columns);
  const virtualized = comics.length > VIRTUALIZE_THRESHOLD;
  // 超过 200 项才虚拟化（docs/10 第 6 节）；未超阈值时全量渲染，便于测试与小库
  const rowVirtualizer = useVirtualizer({
    count: virtualized ? rowCount : 0,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 2,
  });
  const virtualRows = virtualized
    ? rowVirtualizer.getVirtualItems().map((item) => ({ index: item.index, start: item.start }))
    : Array.from({ length: rowCount }, (_value, index) => ({
        index,
        start: index * rowHeight,
      }));

  const handleDrop = (targetId: number) => {
    if (onReorder && draggedId !== null) {
      onReorder(moveComicId(comics.map((comic) => comic.id), draggedId, targetId));
    }
    setDraggedId(null);
    setDropTargetId(null);
  };

  return (
    <div
      ref={scrollRef}
      className={styles.gridScroll}
      data-testid="comic-grid"
      onScroll={onScrollPosition === undefined ? undefined : handleScroll}
    >
      <div
        className={virtualized ? undefined : styles.gridRows}
        style={virtualized ? { height: rowVirtualizer.getTotalSize(), position: "relative" } : undefined}
      >
      {virtualRows.map(({ index: rowIndex, start }) => (
        <div
          key={rowIndex}
          className={styles.gridRow}
          data-testid="comic-row"
          style={
            virtualized
              ? {
                  position: "absolute",
                  top: start,
                  left: 0,
                  right: 0,
                  height: rowHeight,
                  gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
                }
              : { gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }
          }
        >
        {comics.slice(rowIndex * columns, rowIndex * columns + columns).map((comic, columnIndex) => {
          const index = rowIndex * columns + columnIndex;
          return (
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
          data-comic-index={index}
          draggable={onReorder !== undefined}
          onClick={(event) =>
            onActivate(comic.id, {
              toggle: event.metaKey || event.ctrlKey,
              range: event.shiftKey,
            })
          }
          onDoubleClick={() => onOpen(comic)}
          onMouseEnter={(event) => {
            if (!onHover) return;
            hoverTimer.current = window.setTimeout(() => {
              onHover(comic.id, { x: event.clientX, y: event.clientY });
            }, HOVER_DELAY_MS);
          }}
          onMouseLeave={() => {
            if (hoverTimer.current !== null) {
              window.clearTimeout(hoverTimer.current);
              hoverTimer.current = null;
            }
            onHover?.(null, { x: 0, y: 0 });
          }}
          onFocus={() => onFocusComic?.(comic.id)}
          onKeyDown={(event) => {
            if (event.key === "Enter") onOpen(comic);
            if (event.key === " ") {
              event.preventDefault();
              onActivate(comic.id, { toggle: true, range: false });
            }
            if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
              event.preventDefault();
              const step = event.key === "ArrowRight" ? 1 : -1;
              focusCard(index + step);
            }
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              event.preventDefault();
              const step = event.key === "ArrowDown" ? 1 : -1;
              focusCard(index + step * columns);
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
          {/*
            卡片 = 封面 + 两行文字；其余控件（勾选/收藏/评分/类型）全部叠在封面上，
            鼠标悬停或键盘聚焦时才浮现。这样卡片高度基本等于封面，网格行不再被控件撑高
            （2026-09-27：原先勾选行、收藏/评分、类型下拉、阅读状态各占一行，页数还重复显示两次）。
          */}
          <div className={styles.coverWrap}>
            {comic.hasCover ? (
              <img
                className={styles.comicCover}
                src={`cover://thumb/${comic.id}?v=${comic.coverStamp}`}
                alt={comic.fileName}
                loading="lazy"
              />
            ) : (
              <div className={styles.gridCover} />
            )}
            <label
              className={styles.coverCheck}
              onClick={(event) => event.stopPropagation()}
              onDoubleClick={(event) => event.stopPropagation()}
              title={onReorder ? `列表序号 #${index + 1}` : "选择"}
            >
              <input
                type="checkbox"
                aria-label={`选择 ${comic.fileName}`}
                checked={selected.includes(comic.id)}
                onChange={() => onToggleSelected(comic.id)}
              />
              {onReorder ? <span className={styles.coverBadge}>{`#${index + 1}`}</span> : null}
            </label>
            <div
              className={styles.coverActions}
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
              {[1, 2, 3, 4, 5].map((star) => {
                const current = comic.rating === star;
                return (
                  <button
                    key={star}
                    type="button"
                    aria-label={`评 ${star} 星`}
                    title={`评 ${star} 星（⌥ 点击 = ${star - 0.5} 星，再点一次清除）`}
                    data-testid={`rate-${star}`}
                    onClick={(event) => {
                      if (event.altKey) {
                        onRate(comic.id, star - 0.5);
                        return;
                      }
                      onRate(comic.id, current ? 0 : star);
                    }}
                    className={styles.ratingStar}
                    style={{
                      color: comic.rating >= star - 0.5 ? "var(--cs-warning)" : "var(--cs-border)",
                    }}
                  >
                    {comic.rating >= star ? "★" : comic.rating >= star - 0.5 ? "⯪" : "☆"}
                  </button>
                );
              })}
              <select
                aria-label={`类型 ${comic.fileName}`}
                data-testid="type-select"
                className={styles.typeSelect}
                value={comic.typeId}
                onChange={(event) => onSetType(comic.id, Number(event.target.value))}
              >
                {COMIC_TYPES.map((type) => (
                  <option key={type.id} value={type.id}>
                    {type.label}
                  </option>
                ))}
              </select>
            </div>
          </div>
          <span className={styles.comicTitle}>
            {comic.series ? `${comic.series}${comic.number ? ` #${comic.number}` : ""}` : comic.fileName}
          </span>
          <span className={styles.comicMeta}>
            {[
              t("library.card.pages", { count: comic.pageCount }),
              comic.writer,
              comic.read
                ? t("library.card.read")
                : comic.currentPage > 1
                  ? t("library.card.reading", { page: comic.currentPage })
                  : t("library.card.unread"),
              comic.rating > 0 ? `★${comic.rating}` : "",
              comic.missing ? t("library.card.missing") : "",
            ]
              .filter((part) => part !== "")
              .join(" · ")}
          </span>
        </div>
          );
        })}
        </div>
      ))}
      </div>
    </div>
  );
}
