import { describe, expect, it } from "vitest";

import { createPrefetchQueue } from "./prefetch";

/** 可控的加载器：手动 resolve，便于检查并发窗口。 */
function deferredLoader() {
  const started: string[] = [];
  const resolvers = new Map<string, () => void>();
  const load = (url: string) =>
    new Promise<void>((resolve) => {
      started.push(url);
      resolvers.set(url, resolve);
    });
  return { started, resolvers, load };
}

async function flush(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
}

describe("prefetch queue", () => {
  it("限制并发数并保持顺序", async () => {
    const { started, resolvers, load } = deferredLoader();
    const queue = createPrefetchQueue(load, 2);

    queue.schedule(["a", "b", "c"]);
    await flush();
    expect(started).toEqual(["a", "b"]);
    expect(queue.pending()).toBe(3);

    resolvers.get("a")?.();
    await flush();
    expect(started).toEqual(["a", "b", "c"]);

    resolvers.get("b")?.();
    resolvers.get("c")?.();
    await flush();
    expect(queue.pending()).toBe(0);
  });

  it("跳过重复 URL", async () => {
    const { started, resolvers, load } = deferredLoader();
    const queue = createPrefetchQueue(load, 1);

    queue.schedule(["a", "a"]);
    queue.schedule(["a"]);
    await flush();
    expect(started).toEqual(["a"]);

    resolvers.get("a")?.();
    await flush();
    expect(queue.pending()).toBe(0);
  });

  it("取消后不再开始新的预取，重新调度可恢复", async () => {
    const { started, resolvers, load } = deferredLoader();
    const queue = createPrefetchQueue(load, 1);

    queue.schedule(["a", "b"]);
    await flush();
    queue.cancel();
    resolvers.get("a")?.();
    await flush();
    // 取消后不应继续 b
    expect(started).toEqual(["a"]);

    queue.schedule(["c"]);
    await flush();
    expect(started).toEqual(["a", "c"]);
    resolvers.get("c")?.();
  });
});
