// 连续滚动视图（M2-5 + READ-28 条漫模式）：按页尺寸占位 + 可变高度虚拟化 + 懒加载附近页。
// 数据来源：`reader_page_info` 的逐页尺寸与 `comic://page` / `comic://tile` 渲染通道。
// 消费方：`App` 在 `mode === "continuous"` 时渲染，并把可见页回报用于进度写回。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import type { ReaderStateDto } from "@comic-suite/ipc";

import {
  continuousPageUrl,
  quantizeTarget,
  rotationForPage,
  scrollPercent,
  webtoonSlicePlan,
  webtoonSliceUrl,
  withScaling,
  type ScalingAlgorithmKey,
} from "./reader-view";
import { createPrefetchQueue, loadImageInBackground, type PrefetchQueue } from "./prefetch";
import styles from "./reader.module.css";

/** 尺寸未知时的占位比例（宽/高）。 */
const FALLBACK_RATIO = 2 / 3;
/** 视口上下各多渲染几页。 */
const OVERSCAN = 1;
/** jsdom / 首帧读不到高度时的兜底视口。 */
const FALLBACK_VIEWPORT_HEIGHT = 800;
/** 滚动活动通知的最小间隔（毫秒）。 */
const ACTIVITY_INTERVAL = 200;
/** 预取后面几页（M4-11：滚到之前就把源图解码好，避免白块）。 */
const PREFETCH_PAGES = 2;

export interface ContinuousViewProps {
  /** 会话状态：key 用于 `comic://`，旋转按页解析（READ-10）。 */
  state: ReaderStateDto;
  pageCount: number;
  /** 逐页尺寸（1 起）；缺失的页用占位比例。 */
  sizes: Record<number, { width: number; height: number }>;
  /** 当前页（1 起）：切换模式或跳页时滚动到它。 */
  currentPage: number;
  /** 当前图像调整串（`b-10c0g20`），随请求下发（READ-19）。 */
  filters: string;
  /** 缩放算法（M4-12 的 `image.scaling`）。 */
  scaling: ScalingAlgorithmKey;
  /** 连续滚动是否使用合成层（M4-12 的 `image.vsync`）。 */
  vsync: boolean;
  /** 条漫模式（READ-28）：页间无间距、长图切片、显示滚动百分比。 */
  webtoon: boolean;
  /** 顶部可见页变化（父组件做 800ms 防抖写回）。 */
  onVisiblePage: (page: number) => void;
  /** 滚动活动（条漫模式下父组件临时隐藏工具栏）。 */
  onScrollActivity?: () => void;
}

export function ContinuousView({
  state,
  pageCount,
  sizes,
  currentPage,
  filters,
  scaling,
  vsync,
  webtoon,
  onVisiblePage,
  onScrollActivity,
}: ContinuousViewProps) {
  /** 屏幕像素比：条漫切片按屏幕像素交付（最多 2×）。 */
  const dpr = typeof window === "undefined" ? 1 : window.devicePixelRatio || 1;
  const scrollRef = useRef<HTMLDivElement>(null);
  const [viewportWidth, setViewportWidth] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(FALLBACK_VIEWPORT_HEIGHT);
  const [scrollTop, setScrollTop] = useState(0);
  const [scrollHeight, setScrollHeight] = useState(0);
  /** 只对用户滚动做回报，避免程序化滚动覆盖进度。 */
  const lastReported = useRef<number | null>(null);
  /** 滚动活动通知节流。 */
  const lastActivity = useRef(0);
  /** 有界并发预取队列（M4-11）。 */
  const prefetch = useRef<PrefetchQueue | null>(null);
  if (prefetch.current === null) {
    prefetch.current = createPrefetchQueue(loadImageInBackground);
  }

  // 容器尺寸（列宽决定每页的显示高度）
  useEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    const measure = () => {
      if (element.clientWidth > 0) setViewportWidth(element.clientWidth);
      if (element.clientHeight > 0) setViewportHeight(element.clientHeight);
      setScrollHeight(element.scrollHeight);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  // 每页的显示高度（宽度取视口宽度；90°/270° 旋转时宽高互换）
  const rowHeights = useMemo(() => {
    const width = viewportWidth > 0 ? viewportWidth : 800;
    const heights: number[] = [];
    for (let page = 1; page <= pageCount; page += 1) {
      const size = sizes[page];
      const rotation = rotationForPage(state, page);
      const swapped = rotation === 90 || rotation === 270;
      const sourceWidth = swapped ? size?.height : size?.width;
      const sourceHeight = swapped ? size?.width : size?.height;
      const ratio =
        sourceWidth && sourceWidth > 0 && sourceHeight
          ? sourceHeight / sourceWidth
          : 1 / FALLBACK_RATIO;
      heights.push(Math.round(width * ratio));
    }
    return heights;
  }, [pageCount, sizes, state, viewportWidth]);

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
    setScrollHeight(element.scrollHeight);
    const now = Date.now();
    if (onScrollActivity && now - lastActivity.current > ACTIVITY_INTERVAL) {
      lastActivity.current = now;
      onScrollActivity();
    }
  }, [onScrollActivity]);

  const columnWidth = viewportWidth > 0 ? viewportWidth : 800;

  /** 一页的主交付 URL（渲染与预取共用，保证命中交付缓存）。 */
  const urlForPage = useCallback(
    (page: number): string => {
      const rotation = rotationForPage(state, page);
      const plan = webtoon ? webtoonSlicePlan(sizes[page] ?? null, columnWidth, dpr) : null;
      if (plan?.sliced) {
        return withScaling(
          webtoonSliceUrl(
            state,
            page,
            { y: 0, width: plan.width, height: plan.sliceHeight, scale: plan.scale },
            filters,
            rotation,
          ),
          scaling,
        );
      }
      return withScaling(
        continuousPageUrl(
          state,
          page,
          // 交付宽度量化（见 TARGET_SIZE_STEP）：全屏/改窗口宽度时复用同一份交付缓存
          quantizeTarget({ width: Math.min(2048, Math.round(columnWidth * 2)), height: 1 }).width,
          filters,
          rotation,
        ),
        scaling,
      );
    },
    [columnWidth, dpr, filters, scaling, sizes, state, webtoon],
  );

  // 可见页变化 → 回报进度 + 预取后面几页（只在变化时）
  useEffect(() => {
    const page = firstVisible + 1;
    if (lastReported.current === page) return;
    lastReported.current = page;
    onVisiblePage(page);
    const upcoming: string[] = [];
    for (let offset = 1; offset <= PREFETCH_PAGES; offset += 1) {
      const target = page + offset;
      if (target <= pageCount) upcoming.push(urlForPage(target));
    }
    prefetch.current?.schedule(upcoming);
  }, [firstVisible, onVisiblePage, pageCount, urlForPage]);

  // 离开视图时取消未开始的预取
  useEffect(() => {
    const queue = prefetch.current;
    return () => queue?.cancel();
  }, []);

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

  const percent = scrollPercent(scrollTop, scrollHeight, viewportHeight);

  return (
    <div
      ref={scrollRef}
      className={webtoon ? styles.webtoonScroll : styles.continuousScroll}
      data-testid="continuous-view"
      style={vsync ? { willChange: "transform", transform: "translateZ(0)" } : undefined}
      onScroll={handleScroll}
    >
      <div style={{ height: offsets[offsets.length - 1] ?? 0, position: "relative" }}>
        {rendered.map((index) => {
          const page = index + 1;
          const height = rowHeights[index] ?? 0;
          const rotation = rotationForPage(state, page);
          const plan = webtoon ? webtoonSlicePlan(sizes[page] ?? null, columnWidth, dpr) : null;
          if (plan?.sliced) {
            return (
              <div
                key={page}
                className={styles.webtoonPage}
                style={{ top: offsets[index], height }}
                data-testid="webtoon-page"
              >
                {Array.from({ length: plan.count }, (_value, slice) => {
                  const y = slice * plan.sliceHeight;
                  const delivered = Math.max(1, Math.round(height * plan.scale) - y);
                  const sliceHeight = Math.min(plan.sliceHeight, delivered);
                  return (
                    <img
                      key={slice}
                      data-testid="continuous-page"
                      className={styles.webtoonSlice}
                      style={{ top: y / plan.scale, height: sliceHeight / plan.scale }}
                      src={webtoonSliceUrl(
                        state,
                        page,
                        { y, width: plan.width, height: sliceHeight, scale: plan.scale },
                        filters,
                        rotation,
                      )}
                      alt={`第 ${page} 页（第 ${slice + 1} 片）`}
                      loading="lazy"
                    />
                  );
                })}
              </div>
            );
          }
          return (
            <img
              key={page}
              data-testid="continuous-page"
              className={webtoon ? styles.webtoonSlice : styles.continuousPage}
              style={{ top: offsets[index], height }}
              src={urlForPage(page)}
              alt={`第 ${page} 页`}
              loading="lazy"
            />
          );
        })}
      </div>
      {webtoon ? (
        <span className={styles.webtoonPercent} data-testid="webtoon-percent">
          {`${percent}%`}
        </span>
      ) : null}
    </div>
  );
}
