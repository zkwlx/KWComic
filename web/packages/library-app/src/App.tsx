import { useEffect, useState } from "react";

import {
  createIpcClient,
  createMockClient,
  shouldUseMock,
  type AppInfo,
  type IpcClient,
  type PingResult,
} from "@comic-suite/ipc";
import {
  AppShell,
  ToolbarButton,
  ToolbarField,
  ToolbarGroup,
  ToolbarLabel,
} from "@comic-suite/ui";

import styles from "./library.module.css";

export function createDefaultClient(): IpcClient {
  return shouldUseMock()
    ? createMockClient({ appName: "Comic Library (mock)" })
    : createIpcClient();
}

export interface AppProps {
  client?: IpcClient;
}

/** 书库应用：分类侧栏 + 封面网格 + 信息面板（详见 docs/05，M3 落地功能）*/
export function App({ client }: AppProps) {
  const [ipc] = useState(() => client ?? createDefaultClient());
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [ping, setPing] = useState<PingResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [activeView, setActiveView] = useState("继续阅读");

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
          <ToolbarGroup>
            <ToolbarButton disabled>库：未创建…</ToolbarButton>
            <ToolbarButton disabled>新建库</ToolbarButton>
            <ToolbarButton disabled>添加已有库</ToolbarButton>
          </ToolbarGroup>
          <ToolbarField
            aria-label="搜索漫画"
            placeholder="搜索：标题 / 系列 / 作者，支持 series: 等语法"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            disabled
          />
          <ToolbarGroup>
            <ToolbarButton disabled>网格</ToolbarButton>
            <ToolbarButton disabled>封面流</ToolbarButton>
            <ToolbarButton disabled>列表</ToolbarButton>
          </ToolbarGroup>
          <ToolbarGroup>
            <ToolbarButton disabled shortcut="⌘R">
              更新库
            </ToolbarButton>
          </ToolbarGroup>
          <ToolbarLabel>
            <span data-testid="backend-status">
              {ping ? `后端就绪 v${ping.version}` : error ? `后端异常：${error}` : "连接中…"}
            </span>
          </ToolbarLabel>
        </>
      }
      sidebar={
        <nav>
          <section className={styles.sidebarSection}>
            <h2 className={styles.sidebarTitle}>图书馆</h2>
            {["继续阅读", "收藏", "最近添加", "未读", "在读"].map((item) => (
              <button
                key={item}
                type="button"
                onClick={() => setActiveView(item)}
                className={`${styles.sidebarItem} ${
                  activeView === item ? styles.sidebarItemActive : ""
                }`}
              >
                {item}
                <span className={styles.sidebarCount}>0</span>
              </button>
            ))}
          </section>
          <section className={styles.sidebarSection}>
            <h2 className={styles.sidebarTitle}>标签</h2>
            <p className={styles.sidebarCount}>M3 提供标签与颜色</p>
          </section>
          <section className={styles.sidebarSection}>
            <h2 className={styles.sidebarTitle}>阅读列表</h2>
            <p className={styles.sidebarCount}>M3 支持拖拽排序</p>
          </section>
          <section className={styles.sidebarSection}>
            <h2 className={styles.sidebarTitle}>文件夹</h2>
            <p className={styles.sidebarCount}>建库后显示目录树</p>
          </section>
        </nav>
      }
      inspector={
        <>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>当前视图</div>
            <div className={styles.inspectorValue}>{activeView}</div>
          </div>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>应用</div>
            <div className={styles.inspectorValue} data-testid="app-name">
              {info?.name ?? "加载中…"}
            </div>
          </div>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>版本</div>
            <div className={styles.inspectorValue}>
              {info ? `${info.version}（${info.build}）` : "—"}
            </div>
          </div>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>平台</div>
            <div className={styles.inspectorValue}>
              {info ? `${info.platform.os} / ${info.platform.arch}` : "—"}
            </div>
          </div>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>数据库</div>
            <div className={styles.inspectorValue}>M3 建立后显示库统计</div>
          </div>
        </>
      }
      statusBar={
        <>
          <span>0 个库 · 0 部漫画</span>
          <span>M3：建库 / 扫描 / 元数据 / 搜索 / 整理</span>
        </>
      }
    >
      <div className={styles.content}>
        <div className={styles.breadcrumb}>全部漫画</div>
        <div className={styles.gridArea}>
          <div className={styles.emptyWrap}>
            <div className={styles.emptyCard}>
              <p className={styles.emptyTitle}>还没有库</p>
              <p className={styles.emptyHint}>
                选一个漫画根目录建立库，Comic Library 会扫描它的全部子目录与压缩包，
                <br />
                生成封面网格、元数据与阅读进度索引（你的文件不会被移动或改名）。
              </p>
              <button type="button" className={styles.primaryAction} disabled>
                创建库（M3）
              </button>
              <button type="button" className={styles.secondaryAction} disabled>
                添加已有库
              </button>
            </div>
          </div>
          <div className={styles.grid} aria-hidden>
            {Array.from({ length: 6 }, (_value, index) => (
              <div key={index} className={styles.gridCard}>
                <div className={styles.gridCover} />
                <div className={styles.gridTitle} />
                <div className={styles.gridSubtitle} />
              </div>
            ))}
          </div>
        </div>
      </div>
    </AppShell>
  );
}
