// 行虚拟化（书库网格/目录树用；见 docs/05 LIB-08、docs/10 第 6 节：列表/网格 > 200 项必须虚拟化）。
//
// 说明：docs/02 选型表原计划使用 `@tanstack/react-virtual`；本机 pnpm 12 的
// “supply-chain policies” 校验步骤会长时间阻塞依赖安装，因此先落地等价的自研实现
// （固定行高 + 2 行 overscan + ResizeObserver 测量视口）。切换依赖时只需替换本文件。
import { useCallback, useEffect, useState, type RefObject } from "react";

/** 视口高度读不到时的兜底值（jsdom / 首帧）。 */
const FALLBACK_VIEWPORT_HEIGHT = 800;

export interface VirtualRows {
  onScroll: () => void;
  /** 是否走了虚拟化路径（行数不足时全量渲染）。 */
  virtualized: boolean;
  /** 行数（含未渲染的行）。 */
  count: number;
  rowHeight: number;
  /** 需要渲染的行区间 `[startIndex, endIndex)`。 */
  startIndex: number;
  endIndex: number;
  /** 内容总高度（撑起滚动条）。 */
  totalHeight: number;
  /** 行内容的位移。 */
  offsetFor: (index: number) => number;
}

/**
 * 固定行高的行虚拟化。
 *
 * @param count 行数
 * @param rowHeight 行高（px，含间隙）
 * @param enabled 是否虚拟化（调用方按“条目数 > 200”决定，见 docs/10 第 6 节）
 * @param overscan 上下额外渲染的行数
 */
export function useVirtualRows(
  scrollRef: RefObject<HTMLDivElement | null>,
  count: number,
  rowHeight: number,
  enabled: boolean,
  overscan = 2,
): VirtualRows {
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(FALLBACK_VIEWPORT_HEIGHT);
  const virtualized = enabled && count > 0;

  const onScroll = useCallback(() => {
    const element = scrollRef.current;
    if (element) setScrollTop(element.scrollTop);
  }, []);

  // 视口高度：优先 ResizeObserver（真实窗口），退化到 clientHeight
  useEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    const measure = () => {
      if (element.clientHeight > 0) setViewportHeight(element.clientHeight);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [virtualized]);

  const visibleRows = Math.max(1, Math.ceil(viewportHeight / rowHeight));
  const first = Math.floor(scrollTop / rowHeight);
  const startIndex = virtualized ? Math.max(0, first - overscan) : 0;
  const endIndex = virtualized ? Math.min(count, first + visibleRows + overscan) : count;

  return {
    onScroll,
    virtualized,
    count,
    rowHeight,
    startIndex,
    endIndex,
    totalHeight: count * rowHeight,
    offsetFor: (index: number) => index * rowHeight,
  };
}
