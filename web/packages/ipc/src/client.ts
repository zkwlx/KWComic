// 前端访问 Rust 的唯一入口（见 docs/02 第 4.2 节）。
import { invoke } from "@tauri-apps/api/core";

import type {
  AppInfo,
  ErrorCode,
  IpcError,
  OpenComicRequest,
  OpenComicResult,
  PageInfoDto,
  PingResult,
  ReaderStateDto,
  RecentComicDto,
  SetLayoutRequest,
  SettingKey,
  SettingValue,
} from "./types";

/** Tauri 的 invoke 函数签名（可注入，便于测试）。 */
export type InvokeFn = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export const tauriInvoke: InvokeFn = <T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> => invoke<T>(command, args);

/** 后端返回的结构化错误（Rust 侧 `IpcError`）。 */
export class BackendError extends Error {
  readonly code: ErrorCode;
  readonly messageKey: string;
  readonly retryable: boolean;
  readonly detail: string | null;

  constructor(payload: IpcError) {
    super(`${payload.code}: ${payload.messageKey}`);
    this.name = "BackendError";
    this.code = payload.code;
    this.messageKey = payload.messageKey;
    this.retryable = payload.retryable;
    this.detail = payload.detail ?? null;
  }

  static isIpcError(value: unknown): value is IpcError {
    if (typeof value !== "object" || value === null) return false;
    const candidate = value as Record<string, unknown>;
    return (
      typeof candidate["code"] === "string" &&
      typeof candidate["messageKey"] === "string" &&
      typeof candidate["retryable"] === "boolean"
    );
  }

  static from(value: unknown): BackendError {
    if (BackendError.isIpcError(value)) return new BackendError(value);
    return new BackendError({
      code: "internal",
      messageKey: "errors.system.internal",
      retryable: false,
      detail: typeof value === "string" ? value : null,
    });
  }
}

export interface IpcClient {
  appInfo(): Promise<AppInfo>;
  ping(): Promise<PingResult>;
  settingsGet(key: SettingKey): Promise<SettingValue>;
  settingsSet(key: SettingKey, value: SettingValue): Promise<void>;
  openComic(request: OpenComicRequest): Promise<OpenComicResult>;
  /** 读取会话状态（含屏划分）。 */
  readerState(sessionId: string): Promise<ReaderStateDto>;
  /** 写入阅读进度；返回最新状态。 */
  setProgress(sessionId: string, page: number, read: boolean): Promise<ReaderStateDto>;
  /** 设置/清除书签（page = null 表示清除）。 */
  setBookmark(sessionId: string, slot: number, page: number | null): Promise<ReaderStateDto>;
  /** 更新版式（单页/双页/连续、方向、封面单页、偏移）。 */
  setLayout(sessionId: string, layout: SetLayoutRequest): Promise<ReaderStateDto>;
  /** 最近打开列表。 */
  recent(limit: number): Promise<RecentComicDto[]>;
  /** 页尺寸清单（连续滚动占位用）。 */
  pageInfo(sessionId: string): Promise<PageInfoDto>;
  /** 启动参数里的漫画路径（双击文件 / 命令行打开；无则 null）。 */
  cliPath(): Promise<string | null>;
  /** 把前端日志写进同一份日志文件（排查 WebView 侧问题用）。 */
  log(level: "info" | "warn" | "error", message: string): Promise<void>;
  /** 关闭会话。 */
  closeSession(sessionId: string): Promise<boolean>;
}

/** 用注入的 invoke 构造客户端；错误统一转成 `BackendError`。 */
export function createIpcClient(invokeFn: InvokeFn = tauriInvoke): IpcClient {
  const call = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
    try {
      return await invokeFn<T>(command, args);
    } catch (error) {
      throw BackendError.from(error);
    }
  };

  return {
    appInfo: () => call<AppInfo>("app_info"),
    ping: () => call<PingResult>("ping"),
    settingsGet: (key) => call<SettingValue>("settings_get", { key }),
    settingsSet: (key, value) =>
      call<void>("settings_set", { request: { key, value } satisfies { key: SettingKey; value: SettingValue } }),
    openComic: (request) => call<OpenComicResult>("open_comic", { request }),
    readerState: (sessionId) => call<ReaderStateDto>("reader_state", { sessionId }),
    setProgress: (sessionId, page, read) =>
      call<ReaderStateDto>("reader_set_progress", { sessionId, page, read }),
    setBookmark: (sessionId, slot, page) =>
      call<ReaderStateDto>("reader_set_bookmark", { sessionId, slot, page }),
    setLayout: (sessionId, layout) =>
      call<ReaderStateDto>("reader_set_layout", { sessionId, request: layout }),
    recent: (limit) => call<RecentComicDto[]>("reader_recent", { limit }),
    pageInfo: (sessionId) => call<PageInfoDto>("reader_page_info", { sessionId }),
    cliPath: () => call<string | null>("reader_cli_path"),
    log: (level, message) => call<void>("frontend_log", { level, message }),
    closeSession: (sessionId) => call<boolean>("reader_close", { sessionId }),
  };
}
