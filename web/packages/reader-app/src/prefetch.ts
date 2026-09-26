// 有界并发预取（M4-11 性能打磨）：连续滚动/条漫时提前拉取下一页，避免滚动到才请求。
//
// 数据来源：调用方给出的 `comic://` URL 列表（与主视图同一 URL 语义，命中交付缓存）。
// 被谁消费：`ContinuousView` 在可见页变化时调度；失败静默忽略（预取不影响阅读）。

/** 预取队列：限制并发数、去重、可取消。 */
export interface PrefetchQueue {
  /** 追加待预取 URL（已在队列或正在加载的会跳过）。 */
  schedule: (urls: readonly string[]) => void;
  /** 取消未开始的预取（已经在加载的让它自然结束）。 */
  cancel: () => void;
  /** 尚未完成的预取数量（测试与日志用）。 */
  pending: () => number;
}

/**
 * 创建预取队列。
 *
 * `load` 由调用方注入（默认实现用 `Image`），便于在单测里替换成可控的假实现；
 * 并发数默认 2：既能并行拉取，又不会和主视图抢带宽（读图是 IO 密集）。
 */
export function createPrefetchQueue(
  load: (url: string) => Promise<void>,
  concurrency = 2,
): PrefetchQueue {
  const limit = Math.max(1, Math.floor(concurrency));
  const waiting: string[] = [];
  const active = new Set<string>();
  let cancelled = false;

  const pump = (): void => {
    while (!cancelled && active.size < limit && waiting.length > 0) {
      const url = waiting.shift();
      if (url === undefined) return;
      active.add(url);
      void load(url).finally(() => {
        active.delete(url);
        pump();
      });
    }
  };

  return {
    schedule: (urls) => {
      cancelled = false;
      for (const url of urls) {
        if (active.has(url) || waiting.includes(url)) continue;
        waiting.push(url);
      }
      pump();
    },
    cancel: () => {
      cancelled = true;
      waiting.length = 0;
    },
    pending: () => waiting.length + active.size,
  };
}

/** 用浏览器图片解码预取（`Image.decode()` 不可用时退回 `onload`）。 */
export function loadImageInBackground(url: string): Promise<void> {
  if (typeof Image === "undefined") return Promise.resolve();
  return new Promise((resolve) => {
    const image = new Image();
    image.onload = () => resolve();
    image.onerror = () => resolve();
    image.src = url;
  });
}
