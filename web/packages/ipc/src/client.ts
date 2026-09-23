// 前端访问 Rust 的唯一入口（见 docs/02 第 4.2 节）。
import { invoke } from "@tauri-apps/api/core";

import type {
  AppInfo,
  ErrorCode,
  IpcError,
  OpenComicRequest,
  OpenComicResult,
  PingResult,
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
  };
}
