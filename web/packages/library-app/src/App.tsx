import { useEffect, useState } from "react";

import {
  createIpcClient,
  createMockClient,
  shouldUseMock,
  type AppInfo,
  type IpcClient,
  type PingResult,
} from "@comic-suite/ipc";
import { AppShell, ToolbarButton, ToolbarSeparator } from "@comic-suite/ui";

export function createDefaultClient(): IpcClient {
  return shouldUseMock() ? createMockClient({ appName: "Comic Library (mock)" }) : createIpcClient();
}

export interface AppProps {
  client?: IpcClient;
}

/**
 * M0 验收界面：书库应用的骨架。真实的书库功能（建库/扫描/网格）在 M3 实现（见 docs/05）。
 */
export function App({ client }: AppProps) {
  const [ipc] = useState(() => client ?? createDefaultClient());
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [ping, setPing] = useState<PingResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [appInfo, pingResult] = await Promise.all([ipc.appInfo(), ipc.ping()]);
        if (!cancelled) {
          setInfo(appInfo);
          setPing(pingResult);
        }
      } catch (cause) {
        if (!cancelled) {
          setError(cause instanceof Error ? cause.message : String(cause));
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc]);

  return (
    <AppShell
      toolbar={
        <>
          <strong>Comic Library</strong>
          <ToolbarSeparator />
          <ToolbarButton disabled>创建库（M3）</ToolbarButton>
          <ToolbarButton disabled>更新库（M3）</ToolbarButton>
          <ToolbarSeparator />
          <span data-testid="backend-status">
            {ping ? `后端就绪 v${ping.version}` : error ? `后端异常：${error}` : "连接中…"}
          </span>
        </>
      }
      sidebar={
        <nav className="space-y-1 text-[12px]">
          <div className="font-semibold">图书馆</div>
          {["继续阅读", "收藏", "最近添加", "未读", "在读"].map((item) => (
            <div key={item} className="rounded px-2 py-1" style={{ background: "var(--cs-surface-2)" }}>
              {item}
            </div>
          ))}
          <div className="pt-2 font-semibold">标签 / 阅读列表</div>
          <div className="px-2 py-1" style={{ color: "var(--cs-text-2)" }}>
            M3 提供
          </div>
        </nav>
      }
      inspector={
        <div className="space-y-2">
          <h2 className="text-[13px] font-semibold">环境信息</h2>
          {info ? (
            <dl className="space-y-1 text-[11px]" style={{ color: "var(--cs-text-2)" }}>
              <div>
                <dt>应用</dt>
                <dd data-testid="app-name">{info.name}</dd>
              </div>
              <div>
                <dt>版本</dt>
                <dd>
                  {info.version}（{info.build}）
                </dd>
              </div>
              <div>
                <dt>平台</dt>
                <dd>
                  {info.platform.os} / {info.platform.arch}
                </dd>
              </div>
            </dl>
          ) : (
            <p>加载中…</p>
          )}
        </div>
      }
      statusBar={
        <>
          <span>M0 骨架 · 书库功能将在 M3 实现</span>
          <span>0 个库</span>
        </>
      }
    >
      <div className="flex h-full flex-col items-center justify-center gap-3 p-6">
        <h1 className="text-lg font-semibold">还没有库</h1>
        <p className="text-[12px]" style={{ color: "var(--cs-text-2)" }}>
          M3 将在这里提供"创建库 / 添加已有库"向导与扫描进度。
        </p>
      </div>
    </AppShell>
  );
}
