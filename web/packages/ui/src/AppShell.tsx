import type { ReactNode } from "react";

export interface AppShellProps {
  /** 顶栏（工具栏） */
  toolbar?: ReactNode;
  /** 左侧栏 */
  sidebar?: ReactNode;
  /** 右侧信息面板 */
  inspector?: ReactNode;
  /** 底部状态条 */
  statusBar?: ReactNode;
  children: ReactNode;
}

/**
 * 应用骨架：工具栏 / 侧栏 / 内容 / 信息面板 / 状态条（见 docs/07 第 2 节）。
 * 侧栏与信息面板可折叠，布局尺寸由 CSS 变量控制。
 */
export function AppShell({ toolbar, sidebar, inspector, statusBar, children }: AppShellProps) {
  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden" data-testid="app-shell">
      {toolbar ? (
        <header
          className="flex min-h-12 shrink-0 flex-wrap items-center gap-x-2 gap-y-1 border-b px-3 py-1.5"
          style={{ borderColor: "var(--cs-border)", background: "var(--cs-surface)" }}
        >
          {toolbar}
        </header>
      ) : null}

      <div className="flex min-h-0 flex-1">
        {sidebar ? (
          <aside
            className="w-60 shrink-0 overflow-y-auto border-r p-2"
            style={{ borderColor: "var(--cs-border)", background: "var(--cs-surface)" }}
          >
            {sidebar}
          </aside>
        ) : null}

        <main
          className="min-h-0 min-w-0 flex-1"
          style={{ background: "var(--cs-bg)", position: "relative", overflow: "hidden" }}
        >
          {children}
        </main>

        {inspector ? (
          <aside
            className="w-80 shrink-0 overflow-y-auto border-l p-3"
            style={{ borderColor: "var(--cs-border)", background: "var(--cs-surface)" }}
          >
            {inspector}
          </aside>
        ) : null}
      </div>

      {statusBar ? (
        <footer
          className="flex h-7 shrink-0 items-center justify-between border-t px-3 text-[11px]"
          style={{
            borderColor: "var(--cs-border)",
            background: "var(--cs-surface)",
            color: "var(--cs-text-2)",
          }}
        >
          {statusBar}
        </footer>
      ) : null}
    </div>
  );
}
