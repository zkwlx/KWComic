// 浏览器开发模式（VITE_IPC_MOCK=1）与前端单测使用的内存实现。
import type { IpcClient } from "./client";
import type { AppInfo, SettingKey, SettingValue } from "./types";

export interface MockOptions {
  appName?: string;
  version?: string;
  settings?: Partial<Record<SettingKey, SettingValue>>;
}

const DEFAULTS: Record<SettingKey, SettingValue> = {
  language: "zh-CN",
  themeMode: "dark",
  backgroundColor: "#202020",
  prefetchPages: 2,
  memoryBudgetMb: 768,
};

export function createMockClient(options: MockOptions = {}): IpcClient {
  const appName = options.appName ?? "Comic Suite (mock)";
  const version = options.version ?? "0.1.0-mock";
  const settings: Record<SettingKey, SettingValue> = { ...DEFAULTS, ...options.settings };

  return {
    appInfo: async (): Promise<AppInfo> => ({
      name: appName,
      version,
      build: "mock",
      platform: {
        os: "macos",
        arch: "aarch64",
        osVersion: "mock",
        appDataDir: "/tmp/comic-suite-mock",
      },
    }),
    ping: async () => ({ ok: true, version }),
    settingsGet: async (key) => settings[key],
    settingsSet: async (key, value) => {
      settings[key] = value;
    },
    openComic: async (request) => ({
      sessionId: `mock-${request.path}`,
      title: request.path.split("/").pop() ?? request.path,
      pageCount: 1,
      currentPage: request.page ?? 1,
    }),
  };
}
