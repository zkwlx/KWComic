import type { ButtonHTMLAttributes, ReactNode } from "react";

import styles from "./Toolbar.module.css";

export interface ToolbarButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** 快捷键提示，形如 "⌘R" */
  shortcut?: string;
  icon?: ReactNode;
}

export function ToolbarButton({
  shortcut,
  icon,
  children,
  ...rest
}: ToolbarButtonProps) {
  const title = shortcut ? `${String(children)} (${shortcut})` : String(children);
  return (
    <button
      type="button"
      title={title}
      aria-label={title}
      className={styles.button}
      {...rest}
    >
      {icon}
      {children}
    </button>
  );
}

export function ToolbarSeparator() {
  return (
    <span aria-hidden className={styles.separator} data-testid="toolbar-separator" />
  );
}

/** 工具栏内的分组容器（把相关按钮视觉聚合，避免一排按钮糊成一片）。 */
export function ToolbarGroup({ children }: { children: ReactNode }) {
  return <span className={styles.group}>{children}</span>;
}

/** 工具栏内的只读标签。 */
export function ToolbarLabel({ children }: { children: ReactNode }) {
  return <span className={styles.label}>{children}</span>;
}

/** 工具栏内的输入框（统一尺寸与配色）。 */
export function ToolbarField(
  props: React.InputHTMLAttributes<HTMLInputElement>,
) {
  return <input className={styles.field} {...props} />;
}
