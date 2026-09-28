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

  it("maps the M3 library commands to Rust command names and args", async () => {
    const invoke = vi.fn(async () => undefined) as unknown as InvokeFn;
    const client = createIpcClient(invoke);
    const search = {
      query: "",
      sort: "fileName",
      filter: "all",
      limit: 0,
      folderId: 3,
    } as const;

    await client.librarySearch(search);
    await client.folders();
    await client.viewCounts();
    await client.comicTaxonomy(7);
    await client.renameList(5, "新名字");
    await client.reorderList(5, [2, 1]);
    await client.rescanComic(1);
    await client.removeComic(1, false);
    await client.searchFields();
    await client.setFavorite(3, true);
    await client.takePendingPath();
    await client.registry();
    await client.renameRegistryEntry("/libs/a", "新名字");
    await client.relocateRegistryEntry("/libs/a", "/libs/b");
    await client.removeRegistryEntry("/libs/b");
    await client.importPaths({ paths: ["/incoming/a.cbz"], folderId: 3 });
    await client.startScan();
    await client.cancelScan();
    await client.searchCount({ query: "", sort: "fileName", filter: "all", limit: 0 });
    await client.continueReading(3);
    await client.revealFolder(9);
    await client.cacheStats();
    await client.clearCache();
    await client.deleteMetadata(3);

    expect(invoke).toHaveBeenNthCalledWith(1, "library_search", { request: search });
    expect(invoke).toHaveBeenNthCalledWith(2, "library_folders", undefined);
    expect(invoke).toHaveBeenNthCalledWith(3, "library_view_counts", undefined);
    expect(invoke).toHaveBeenNthCalledWith(4, "library_comic_taxonomy", { comicId: 7 });
    expect(invoke).toHaveBeenNthCalledWith(5, "library_rename_list", {
      request: { id: 5, name: "新名字" },
    });
    expect(invoke).toHaveBeenNthCalledWith(6, "library_reorder_list", {
      request: { listId: 5, comicIds: [2, 1] },
    });
    expect(invoke).toHaveBeenNthCalledWith(7, "library_rescan_comic", { comicId: 1 });
    expect(invoke).toHaveBeenNthCalledWith(8, "library_remove_comic", {
      comicId: 1,
      deleteFile: false,
    });
    expect(invoke).toHaveBeenNthCalledWith(9, "library_search_fields", undefined);
    expect(invoke).toHaveBeenNthCalledWith(10, "library_set_favorite", {
      comicId: 3,
      favorite: true,
    });
    expect(invoke).toHaveBeenNthCalledWith(11, "reader_take_pending_path", undefined);
    expect(invoke).toHaveBeenNthCalledWith(12, "library_registry", undefined);
    expect(invoke).toHaveBeenNthCalledWith(13, "library_registry_rename", {
      request: { path: "/libs/a", name: "新名字" },
    });
    expect(invoke).toHaveBeenNthCalledWith(14, "library_registry_relocate", {
      request: { oldPath: "/libs/a", newPath: "/libs/b" },
    });
    expect(invoke).toHaveBeenNthCalledWith(15, "library_registry_remove", { path: "/libs/b" });
    expect(invoke).toHaveBeenNthCalledWith(16, "library_import_paths", {
      request: { paths: ["/incoming/a.cbz"], folderId: 3 },
    });
    expect(invoke).toHaveBeenNthCalledWith(17, "library_scan_start", undefined);
    expect(invoke).toHaveBeenNthCalledWith(18, "library_scan_cancel", undefined);
    expect(invoke).toHaveBeenNthCalledWith(19, "library_search_count", {
      request: { query: "", sort: "fileName", filter: "all", limit: 0 },
    });
    expect(invoke).toHaveBeenNthCalledWith(20, "library_continue_reading", { limit: 3 });
    expect(invoke).toHaveBeenNthCalledWith(21, "library_reveal_folder", { folderId: 9 });
    expect(invoke).toHaveBeenNthCalledWith(22, "library_cache_stats", undefined);
    expect(invoke).toHaveBeenNthCalledWith(23, "library_clear_cache", undefined);
    expect(invoke).toHaveBeenNthCalledWith(24, "library_delete_metadata", { comicId: 3 });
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
