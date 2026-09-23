/** 是否使用 mock 后端（浏览器开发与前端单测）。 */
export function shouldUseMock(env?: Record<string, unknown>): boolean {
  const value = (env ?? buildEnv())["VITE_IPC_MOCK"];
  return value === "1" || value === "true" || value === true;
}

/** 读取 Vite 注入的环境变量；未在 Vite 下运行时返回空对象。 */
function buildEnv(): Record<string, unknown> {
  const meta = import.meta as ImportMeta & { env?: Record<string, unknown> };
  return meta.env ?? {};
}
