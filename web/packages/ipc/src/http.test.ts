import { describe, expect, it, vi } from "vitest";

import { createHttpAdapter } from "./http";

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

describe("HTTP 适配层（M7-5）", () => {
  it("配对成功后带上 Bearer token，图片 URL 带 ?token=", async () => {
    const calls: Array<{ url: string; init: RequestInit | undefined }> = [];
    const fetchImpl = vi.fn(async (url: string | URL | Request, init?: RequestInit) => {
      calls.push({ url: String(url), init });
      if (String(url).endsWith("/api/pair")) return jsonResponse({ token: "tok-123" });
      return jsonResponse({ name: "库", rootPath: "/comics", comicCount: 1, folderCount: 0 });
    });
    const adapter = createHttpAdapter({
      baseUrl: "http://127.0.0.1:8737/",
      fetchImpl: fetchImpl as unknown as typeof fetch,
    });

    const token = await adapter.pair("123456");
    expect(token).toBe("tok-123");
    expect(adapter.token).toBe("tok-123");
    const pairedCall = calls[0];
    expect(pairedCall?.url).toBe("http://127.0.0.1:8737/api/pair");
    expect(pairedCall?.init?.method).toBe("POST");

    await adapter.library();
    const libraryCall = calls[1];
    expect(libraryCall?.url).toBe("http://127.0.0.1:8737/api/library");
    expect((libraryCall?.init?.headers as Record<string, string>)["authorization"]).toBe(
      "Bearer tok-123",
    );

    expect(adapter.coverUrl(7)).toBe("http://127.0.0.1:8737/api/cover/7?token=tok-123");
    expect(adapter.pageUrl(7, 3, 1600)).toBe(
      "http://127.0.0.1:8737/api/page/7/3?width=1600&token=tok-123",
    );
    expect(adapter.pageUrl(7, 0)).toBe("http://127.0.0.1:8737/api/page/7/0?token=tok-123");
  });

  it("错误响应带出服务器给的原因；进度回写返回合并结果", async () => {
    const fetchImpl = vi.fn(async (url: string | URL | Request) => {
      if (String(url).endsWith("/api/pair")) {
        return jsonResponse({ error: "配对码不正确" }, 401);
      }
      return jsonResponse({
        comicId: 3,
        page: 12,
        read: false,
        pageCount: 20,
        accepted: false,
        reason: "kept_newer",
      });
    });
    const adapter = createHttpAdapter({
      fetchImpl: fetchImpl as unknown as typeof fetch,
    });
    await expect(adapter.pair("000000")).rejects.toThrow("配对码不正确");

    const progress = await adapter.saveProgress(3, 5);
    expect(progress.page).toBe(12);
    expect(progress.accepted).toBe(false);
    expect(progress.reason).toBe("kept_newer");
  });
});
