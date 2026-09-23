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
  return shouldUseMock() ? createMockClient({ appName: "Comic Reader (mock)" }) : createIpcClient();
}

export interface AppProps {
  /** 允许测试注入客户端；默认按运行环境选择真实或 mock 后端。 */
  client?: IpcClient;
}

/**
 * M0 验收界面：证明 IPC、类型生成、协议通路与 UI 骨架都已打通。
 * 真正的阅读界面在 M2 实现（见 docs/06）。
 */
export function App({ client }: AppProps) {
  const [ipc] = useState(() => client ?? createDefaultClient());
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [ping, setPing] = useState<PingResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [lastOpened, setLastOpened] = useState<string | null>(null);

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

  const openSample = async () => {
    try {
      const result = await ipc.openComic({ path: "/comics/sample.cbz", page: 3 });
      setLastOpened(`${result.title}（第 ${result.currentPage}/${result.pageCount} 页）`);
    } catch (cause) {
      // M0 后端尚未实现 open_comic；把原因显示出来而不是抛未捕获的 Promise 错误
      setLastOpened(`打开失败：${cause instanceof Error ? cause.message : String(cause)}`);
    }
  };

  return (
    <AppShell
      toolbar={
        <>
          <strong>Comic Reader</strong>
          <ToolbarSeparator />
          <ToolbarButton onClick={() => void openSample()}>打开示例漫画</ToolbarButton>
          <ToolbarSeparator />
          <span data-testid="backend-status">
            {ping ? `后端就绪 v${ping.version}` : error ? `后端异常：${error}` : "连接中…"}
          </span>
        </>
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
                  {info.platform.os} / {info.platform.arch} / {info.platform.osVersion}
                </dd>
              </div>
              <div>
                <dt>数据目录</dt>
                <dd className="break-all">{info.platform.appDataDir}</dd>
              </div>
            </dl>
          ) : (
            <p>加载中…</p>
          )}
        </div>
      }
      statusBar={
        <>
          <span>M0 骨架 · 阅读功能将在 M2 实现</span>
          <span data-testid="status-message">{lastOpened ?? "尚未打开漫画"}</span>
        </>
      }
    >
      <div className="flex h-full flex-col items-center justify-center gap-4 p-6">
        <h1 className="text-lg font-semibold">协议通路自检</h1>
        <p className="text-[12px]" style={{ color: "var(--cs-text-2)" }}>
          下面的图像来自 <code>comic://ping</code>，由 Rust 侧协议处理器返回。
        </p>
        <img
          data-testid="protocol-image"
          src="comic://ping"
          alt="协议自检图"
          width={128}
          height={128}
          style={{ imageRendering: "pixelated", background: "var(--cs-surface-2)" }}
        />
      </div>
    </AppShell>
  );
}
