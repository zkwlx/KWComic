// 缩略图流（见 docs/06 READ-13）：横向缩略图导航，点击/回车跳转，Esc 关闭。
// 渲染模式：GPU 流（默认，缩放与景深效果）与软件平铺列表（低性能/手动切换），重启后保持（settings）。
// 数据来源：`comic://thumb/<key>/<page>?w=160&h=240`（复用缩略图管线，懒加载）。
import { useEffect, useMemo, useRef } from "react";

import type { ReaderStateDto } from "@comic-suite/ipc";

import { filtersParam } from "./reader-view";
import styles from "./reader.module.css";

/** 两套渲染预设（P1 至少 2 套；P2 再补 Classic/Modern/Roulette）。 */
export type ThumbnailPreset = "stripe" | "overlapped";

export interface ThumbnailStripProps {
  state: ReaderStateDto;
  currentPage: number;
  preset: ThumbnailPreset;
  /** 软件渲染降级（性能不足或用户手动开启）。 */
  software: boolean;
  /** 与主视图共用的图像调整（保证缩略图颜色一致）。 */
  filters?: string;
  onJump: (page: number) => void;
  onClose: () => void;
  /** 打开流后是否已经可以交互（骨架 → 缩略图）。 */
  onToggleSoftware?: () => void;
}

/** 缩略图 URL（w/h 由调用方决定，见 READ-13）。 */
export function thumbnailUrl(
  state: ReaderStateDto,
  page: number,
  width = 160,
  height = 240,
  filters = "",
): string {
  const key = encodeURIComponent(state.key);
  return `comic://thumb/${key}/${page}?w=${width}&h=${height}&q=70${filtersParam(filters)}`;
}

/** 仅渲染当前页 ±20 张（READ-13 的懒加载窗口）。 */
export function visibleThumbnails(
  currentPage: number,
  pageCount: number,
  windowSize = 20,
): number[] {
  const pages: number[] = [];
  const start = Math.max(1, currentPage - windowSize);
  const end = Math.min(pageCount, currentPage + windowSize);
  for (let page = start; page <= end; page += 1) {
    pages.push(page);
  }
  return pages;
}

export function ThumbnailStrip({
  state,
  currentPage,
  preset,
  software,
  filters = "",
  onJump,
  onClose,
  onToggleSoftware,
}: ThumbnailStripProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const pages = useMemo(
    () => visibleThumbnails(currentPage, state.pageCount),
    [currentPage, state.pageCount],
  );

  // 当前页居中
  useEffect(() => {
    const container = containerRef.current;
    const active = container?.querySelector<HTMLElement>(`[data-page="${currentPage}"]`);
    // jsdom 没有 scrollIntoView：可选调用，便于组件测试
    active?.scrollIntoView?.({ block: "nearest", inline: "center" });
  }, [currentPage]);

  // Esc 关闭
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  return (
    <div
      ref={containerRef}
      data-testid="thumbnail-strip"
      data-preset={preset}
      data-renderer={software ? "software" : "gpu"}
      className={`${styles.thumbnailStrip} ${
        preset === "overlapped" ? styles.thumbnailOverlapped : styles.thumbnailStripe
      }`}
    >
      {pages.map((page) => (
        <button
          key={page}
          type="button"
          data-page={page}
          data-testid="thumbnail-item"
          aria-label={`第 ${page} 页`}
          className={`${styles.thumbnailItem} ${
            page === currentPage ? styles.thumbnailActive : ""
          }`}
          onClick={(event) => {
            // 不要冒泡到阅读区的“点击左右半屏翻页”
            event.stopPropagation();
            onJump(page);
          }}
        >
          {software ? (
            // 软件平铺列表：不请求图片，直接用页码占位（低性能设备）
            <span className={styles.thumbnailPlaceholder}>{page}</span>
          ) : (
            <img
              className={styles.thumbnailImage}
              src={thumbnailUrl(state, page, 160, 240, filters)}
              alt={`第 ${page} 页`}
              loading="lazy"
            />
          )}
          <span className={styles.thumbnailLabel}>{page}</span>
        </button>
      ))}
      <div className={styles.thumbnailActions}>
        <button
          type="button"
          className={styles.thumbnailAction}
          onClick={(event) => {
            event.stopPropagation();
            onToggleSoftware?.();
          }}
        >
          {software ? "使用 GPU 流" : "软件渲染"}
        </button>
        <button
          type="button"
          className={styles.thumbnailAction}
          onClick={(event) => {
            event.stopPropagation();
            onClose();
          }}
        >
          关闭
        </button>
      </div>
    </div>
  );
}
