// 连续滚动视图（M2-5）：按页尺寸占位 + 可变高度虚拟化 + 懒加载当前页附近的图片。
// 数据来源：`reader_page_info` 的逐页尺寸与 `comic://page/<key>/<n>` 渲染通道。
// 消费方：`App` 在 `mode === "continuous"` 时渲染，并把可见页回报用于进度写回。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import styles from "./reader.module.css";

/** 尺寸未知时的占位比例（宽/高）。 */
const FALLBACK_RATIO = 2 / 3;
/** 视口上下各多渲染几页。 */
const OVERSCAN = 1;
/** jsdom / 首帧读不到高度时的兜底视口。 */
const FALLBACK_VIEWPORT_HEIGHT = 800;

export interface ContinuousViewProps {
  /** 会话 key（`f:<hash>:<pages>`），用于拼接 `comic://page/...`。 */
  sessionKey: string;
  pageCount: number;
  /** 逐页尺寸（1 起）；缺失的页用占位比例。 */
  sizes: Record<number, { width: number; height: number }>;
  /** 当前页（1 起）：切换模式或跳页时滚动到它。 */
  currentPage: number;
  /** 顶部可见页变化（父组件做 800ms 防抖写回）。 */
  onVisiblePage: (page: number) => void;
}

export function ContinuousView({
  sessionKey,
  pageCount,
  sizes,
  currentPage,
  onVisiblePage,
}: ContinuousViewProps) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [viewportWidth, setViewportWidth] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(FALLBACK_VIEWPORT_HEIGHT);
  const [scrollTop, setScrollTop] = useState(0);
  /** 只对用户滚动做回报，避免程序化滚动覆盖进度。 */
  const lastReported = useRef<number | null>(null);

  // 容器尺寸（列宽决定每页的显示高度）
  useEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    const measure = () => {
      if (element.clientWidth > 0) setViewportWidth(element.clientWidth);
      if (element.clientHeight > 0) setViewportHeight(element.clientHeight);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  // 每页的显示高度（宽度取视口宽度，高度按原始比例）
  const rowHeights = useMemo(() => {
    const width = viewportWidth > 0 ? viewportWidth : 800;
    const heights: number[] = [];
    for (let page = 1; page <= pageCount; page += 1) {
      const size = sizes[page];
      const ratio = size && size.width > 0 ? size.height / size.width : 1 / FALLBACK_RATIO;
      heights.push(Math.round(width * ratio));
    }
    return heights;
  }, [pageCount, sizes, viewportWidth]);

  // 前缀和：由滚动位置二分出第一页可见页
  const offsets = useMemo(() => {
    const result: number[] = [0];
    for (const height of rowHeights) {
      result.push((result[result.length - 1] ?? 0) + height);
    }
    return result;
  }, [rowHeights]);

  const firstVisible = useMemo(() => {
    let low = 0;
    let high = Math.max(rowHeights.length - 1, 0);
    while (low < high) {
      const middle = Math.floor((low + high + 1) / 2);
      if ((offsets[middle] ?? 0) <= scrollTop) {
        low = middle;
      } else {
        high = middle - 1;
      }
    }
    return low;
  }, [offsets, rowHeights.length, scrollTop]);

  const firstRendered = Math.max(0, firstVisible - OVERSCAN);
  let lastRendered = firstVisible;
  while (
    lastRendered < pageCount - 1 &&
    (offsets[lastRendered + 1] ?? 0) < scrollTop + viewportHeight
  ) {
    lastRendered += 1;
  }
  lastRendered = Math.min(pageCount - 1, lastRendered + OVERSCAN);

  const handleScroll = useCallback(() => {
    const element = scrollRef.current;
    if (!element) return;
    setScrollTop(element.scrollTop);
  }, []);

  // 可见页变化 → 回报给父组件（只在变化时）
  useEffect(() => {
    const page = firstVisible + 1;
    if (lastReported.current === page) return;
    lastReported.current = page;
    onVisiblePage(page);
  }, [firstVisible, onVisiblePage]);

  // 外部跳页（切换模式、书签、Home/End）时滚动到目标页
  useEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    const index = Math.min(Math.max(currentPage - 1, 0), Math.max(pageCount - 1, 0));
    const target = offsets[index] ?? 0;
    if (Math.abs(element.scrollTop - target) > 4) {
      element.scrollTop = target;
      setScrollTop(target);
    }
    // 只在目标页变化时对齐，避免滚动过程中来回跳动
  }, [currentPage, offsets, pageCount]);

  const rendered: number[] = [];
  for (let index = firstRendered; index <= lastRendered; index += 1) {
    rendered.push(index);
  }

  return (
    <div
      ref={scrollRef}
      className={styles.continuousScroll}
      data-testid="continuous-view"
      onScroll={handleScroll}
    >
      <div style={{ height: offsets[offsets.length - 1] ?? 0, position: "relative" }}>
        {rendered.map((index) => {
          const page = index + 1;
          const height = rowHeights[index] ?? 0;
          const width = viewportWidth > 0 ? viewportWidth : 800;
          const targetWidth = Math.min(2048, Math.round(width * 2));
          return (
            <img
              key={page}
              data-testid="continuous-page"
              className={styles.continuousPage}
              style={{ top: offsets[index], height }}
              src={`comic://page/${encodeURIComponent(sessionKey)}/${page}?w=${targetWidth}&fit=width&q=80`}
              alt={`第 ${page} 页`}
              loading="lazy"
            />
          );
        })}
      </div>
    </div>
  );
}
