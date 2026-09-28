// 工具栏的「更多」下拉（见 docs/07 第 2 节：主工具栏只留高频动作）。
//
// 数据来源：调用方给的菜单项；消费方：书库与阅读器的工具栏。
// 目的：把低频动作收进菜单，让工具栏在任意窗口宽度下都保持单行、不互相挤兑。
import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";

import styles from "./ToolbarMenu.module.css";

export interface ToolbarMenuItem {
  label: string;
  onSelect: () => void;
  disabled?: boolean;
}

export interface ToolbarMenuProps {
  label: string;
  /** 数据驱动的菜单项（与 `children` 二选一或并用）。 */
  items?: readonly ToolbarMenuItem[];
  /** 直接塞进面板的内容（用来收纳现成的工具栏按钮，避免重复写处理器）。 */
  children?: ReactNode;
  disabled?: boolean;
  testId?: string;
}

export function ToolbarMenu({ label, items, children, disabled, testId }: ToolbarMenuProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);

  // 点空白处 / Esc 关闭
  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: MouseEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  return (
    <div className={styles.root} ref={rootRef}>
      <button
        type="button"
        className={styles.button}
        aria-haspopup="menu"
        aria-expanded={open}
        disabled={disabled}
        data-testid={testId}
        onClick={() => setOpen((current) => !current)}
      >
        {label}
      </button>
      {open ? (
        <div className={styles.panel} role="menu">
          {items?.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              className={styles.item}
              disabled={item.disabled ?? false}
              onClick={() => {
                setOpen(false);
                item.onSelect();
              }}
            >
              {item.label}
            </button>
          ))}
          {children}
        </div>
      ) : null}
    </div>
  );
}
