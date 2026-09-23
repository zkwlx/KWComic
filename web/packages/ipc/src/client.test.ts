import { describe, expect, it, vi } from "vitest";

import { BackendError, createIpcClient, type InvokeFn } from "./client";
import { createMockClient } from "./mock";
import { shouldUseMock } from "./env";

describe("createIpcClient", () => {
  it("maps method calls to command names and args", async () => {
    const invoke = vi.fn(async () => undefined) as unknown as InvokeFn;
    const client = createIpcClient(invoke);

    await client.appInfo();
    await client.ping();
    await client.settingsGet("language");
    await client.settingsSet("prefetchPages", 4);

    expect(invoke).toHaveBeenNthCalledWith(1, "app_info", undefined);
    expect(invoke).toHaveBeenNthCalledWith(2, "ping", undefined);
    expect(invoke).toHaveBeenNthCalledWith(3, "settings_get", { key: "language" });
    expect(invoke).toHaveBeenNthCalledWith(4, "settings_set", {
      request: { key: "prefetchPages", value: 4 },
    });
  });

  it("wraps structured backend errors", async () => {
    const invoke: InvokeFn = async () => {
      throw {
        code: "invalidInput",
        messageKey: "errors.common.invalid_input",
        retryable: false,
        detail: "prefetchPages 必须在 0..=8",
      };
    };
    const client = createIpcClient(invoke);

    await expect(client.settingsSet("prefetchPages", 99)).rejects.toBeInstanceOf(BackendError);
    await expect(client.settingsSet("prefetchPages", 99)).rejects.toMatchObject({
      code: "invalidInput",
      messageKey: "errors.common.invalid_input",
      retryable: false,
      detail: "prefetchPages 必须在 0..=8",
    });
  });

  it("wraps non-structured failures as internal errors", async () => {
    const invoke: InvokeFn = async () => {
      throw "boom";
    };
    const client = createIpcClient(invoke);
    await expect(client.ping()).rejects.toMatchObject({
      code: "internal",
      messageKey: "errors.system.internal",
      retryable: false,
      detail: "boom",
    });
  });
});

describe("createMockClient", () => {
  it("stores settings changes", async () => {
    const client = createMockClient();
    expect(await client.settingsGet("prefetchPages")).toBe(2);
    await client.settingsSet("prefetchPages", 5);
    expect(await client.settingsGet("prefetchPages")).toBe(5);
  });

  it("reports app info and ping", async () => {
    const client = createMockClient({ appName: "Comic Library", version: "9.9.9" });
    await expect(client.appInfo()).resolves.toMatchObject({
      name: "Comic Library",
      version: "9.9.9",
      build: "mock",
    });
    await expect(client.ping()).resolves.toEqual({ ok: true, version: "9.9.9" });
  });

  it("returns session info for openComic", async () => {
    const client = createMockClient();
    await expect(client.openComic({ path: "/comics/a.cbz", page: 7 })).resolves.toMatchObject({
      title: "a.cbz",
      currentPage: 7,
    });
  });
});

describe("shouldUseMock", () => {
  it("is enabled by VITE_IPC_MOCK=1", () => {
    expect(shouldUseMock({ VITE_IPC_MOCK: "1" })).toBe(true);
    expect(shouldUseMock({ VITE_IPC_MOCK: "true" })).toBe(true);
    expect(shouldUseMock({ VITE_IPC_MOCK: "0" })).toBe(false);
    expect(shouldUseMock({})).toBe(false);
  });
});
