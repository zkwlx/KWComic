import type { ReactNode } from "react";

import styles from "./AppShell.module.css";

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
    <div className={styles.shell} data-testid="app-shell">
      {toolbar ? (
        <header className={styles.toolbar}>{toolbar}</header>
      ) : null}

      <div className={styles.body}>
        {sidebar ? <aside className={styles.sidebar}>{sidebar}</aside> : null}

        <main className={styles.main}>{children}</main>

        {inspector ? <aside className={styles.inspector}>{inspector}</aside> : null}
      </div>

      {statusBar ? (
        <footer className={styles.statusBar}>{statusBar}</footer>
      ) : null}
    </div>
  );
}
