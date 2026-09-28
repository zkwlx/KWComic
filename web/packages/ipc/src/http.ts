// HTTP 适配层（M7-5）：让 WebUI 用与桌面端相同的 DTO 形状访问库服务器。
//
// 数据来源：`comic-server` 的 `/api/*`（见 docs/08 的 M7-1~M7-4）。
// 消费方：`web/packages/web-ui`（手机浏览器）。
// 说明：这里只覆盖 WebUI 需要的子集（浏览 → 阅读 → 进度回写），
// 不是完整 `IpcClient`；桌面端独有的能力（扫描、整理、备份…）不暴露给浏览器。
import type { ComicRowDto, LibraryInfoDto } from "./types";

export interface WebProgress {
  comicId: number;
  page: number;
  read: boolean;
  pageCount: number;
  /** false = 桌面端进度更靠后，服务端保留了它。 */
  accepted: boolean;
  reason: string;
}

export interface HttpAdapterOptions {
  /** 服务器地址，如 `http://192.168.1.8:8737`（空串 = 同源）。 */
  baseUrl?: string;
  /** 配对得到的 token；图片 URL 会带上它（`<img>` 不能带 header）。 */
  token?: string;
  /** 注入 fetch（单测用）。 */
  fetchImpl?: typeof fetch;
}

export interface HttpAdapter {
  baseUrl: string;
  token: string | null;
  /** 用配对码换 token（成功后会记在实例上，并写入 localStorage）。 */
  pair(code: string): Promise<string>;
  ping(): Promise<{ app: string; version: string }>;
  library(): Promise<LibraryInfoDto>;
  comics(options?: { limit?: number; offset?: number }): Promise<ComicRowDto[]>;
  progress(comicId: number): Promise<WebProgress>;
  saveProgress(comicId: number, page: number, read?: boolean): Promise<WebProgress>;
  /** 封面缩略图 URL（带 token）。 */
  coverUrl(comicId: number): string;
  /** 第 index 页（0 起）的图片 URL；`width` 为空则原样交付。 */
  pageUrl(comicId: number, index: number, width?: number): string;
}

const TOKEN_STORAGE_KEY = "comicSuite.webToken";

/** 读取上次配对保存的 token（没有 localStorage 时返回 null）。 */
export function loadStoredToken(): string | null {
  try {
    return window.localStorage.getItem(TOKEN_STORAGE_KEY);
  } catch {
    return null;
  }
}

export function storeToken(token: string | null): void {
  try {
    if (token === null) window.localStorage.removeItem(TOKEN_STORAGE_KEY);
    else window.localStorage.setItem(TOKEN_STORAGE_KEY, token);
  } catch {
    // 隐私模式下写不了：本次会话仍可用（token 留在内存里）
  }
}

export function createHttpAdapter(options: HttpAdapterOptions = {}): HttpAdapter {
  const baseUrl = (options.baseUrl ?? "").replace(/\/$/, "");
  const doFetch = options.fetchImpl ?? fetch;
  let token: string | null = options.token ?? loadStoredToken();

  const request = async <T>(path: string, init?: RequestInit): Promise<T> => {
    const response = await doFetch(`${baseUrl}${path}`, {
      ...init,
      headers: {
        "content-type": "application/json",
        ...(token === null ? {} : { authorization: `Bearer ${token}` }),
        ...(init?.headers ?? {}),
      },
    });
    if (!response.ok) {
      let detail = `${response.status}`;
      try {
        const body = (await response.json()) as { error?: string };
        if (typeof body.error === "string") detail = body.error;
      } catch {
        // 非 JSON 响应：保留状态码
      }
      throw new Error(detail);
    }
    return (await response.json()) as T;
  };

  const withToken = (path: string): string => {
    if (token === null) return `${baseUrl}${path}`;
    const separator = path.includes("?") ? "&" : "?";
    return `${baseUrl}${path}${separator}token=${encodeURIComponent(token)}`;
  };

  return {
    baseUrl,
    get token() {
      return token;
    },
    async pair(code: string) {
      const result = await request<{ token: string }>("/api/pair", {
        method: "POST",
        body: JSON.stringify({ code }),
      });
      token = result.token;
      storeToken(token);
      return token;
    },
    ping: () => request<{ app: string; version: string }>("/api/ping"),
    library: () => request<LibraryInfoDto>("/api/library"),
    comics: (opts = {}) =>
      request<ComicRowDto[]>(
        `/api/comics?limit=${opts.limit ?? 200}&offset=${opts.offset ?? 0}`,
      ),
    progress: (comicId) => request<WebProgress>(`/api/progress/${comicId}`),
    saveProgress: (comicId, page, read = false) =>
      request<WebProgress>("/api/progress", {
        method: "POST",
        body: JSON.stringify({ comicId, page, read }),
      }),
    coverUrl: (comicId) => withToken(`/api/cover/${comicId}`),
    pageUrl: (comicId, index, width) =>
      withToken(
        `/api/page/${comicId}/${index}${width === undefined ? "" : `?width=${width}`}`,
      ),
  };
}
