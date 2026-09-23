import type { ButtonHTMLAttributes, ReactNode } from "react";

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
      className="inline-flex h-8 items-center gap-1 rounded px-2 text-[13px] hover:opacity-80 disabled:opacity-40"
      style={{ color: "var(--cs-text)" }}
      {...rest}
    >
      {icon}
      {children}
    </button>
  );
}

export function ToolbarSeparator() {
  return (
    <span
      aria-hidden
      className="mx-1 h-5 w-px"
      style={{ background: "var(--cs-border)" }}
      data-testid="toolbar-separator"
    />
  );
}
