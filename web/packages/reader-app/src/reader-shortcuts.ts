// 阅读器快捷键表与分发（见 docs/07 第 5 节 / M4-9）。
//
// 数据来源：本文件的默认表 + 设置 `shortcuts`（JSON 覆盖）。
// 被谁消费：`App` 的 keydown 分发与「快捷键设置」编辑器。
import { useEffect, useMemo, useRef } from "react";

import {
  bindingFromEvent,
  bindingIndex,
  type ShortcutAction,
  type ShortcutMap,
} from "@comic-suite/ui";

/** 阅读器可配置动作（`id` 用于持久化，勿改名）。 */
export const READER_SHORTCUTS: readonly ShortcutAction[] = [
  { id: "pageNext", label: "下一页", group: "翻页", defaultBinding: "→" },
  { id: "pagePrev", label: "上一页", group: "翻页", defaultBinding: "←" },
  { id: "spreadFirst", label: "第一页", group: "翻页", defaultBinding: "Home" },
  { id: "spreadLast", label: "最后一页", group: "翻页", defaultBinding: "End" },
  { id: "layoutToggle", label: "单页 / 双页", group: "阅读模式", defaultBinding: "D" },
  { id: "continuousMode", label: "连续滚动", group: "阅读模式", defaultBinding: "C" },
  { id: "fitNext", label: "切换适配模式", group: "缩放", defaultBinding: "F" },
  { id: "zoomIn", label: "放大", group: "缩放", defaultBinding: "+" },
  { id: "zoomOut", label: "缩小", group: "缩放", defaultBinding: "-" },
  { id: "zoomReset", label: "重置缩放", group: "缩放", defaultBinding: "0" },
  { id: "themeCycle", label: "主题轮换", group: "显示", defaultBinding: "T" },
  { id: "fullscreen", label: "全屏", group: "显示", defaultBinding: "F11" },
  { id: "bookmark1", label: "书签 1", group: "书签", defaultBinding: "1" },
  { id: "bookmark2", label: "书签 2", group: "书签", defaultBinding: "2" },
  { id: "bookmark3", label: "书签 3", group: "书签", defaultBinding: "3" },
  { id: "thumbnailFlow", label: "缩略图流", group: "导航", defaultBinding: "⌘F" },
  { id: "magnifier", label: "放大镜", group: "导航", defaultBinding: "⌘Y" },
  { id: "magnifierBigger", label: "放大镜变大", group: "放大镜", defaultBinding: "]" },
  { id: "magnifierSmaller", label: "放大镜变小", group: "放大镜", defaultBinding: "[" },
  { id: "magnifierZoomIn", label: "放大镜倍数 +", group: "放大镜", defaultBinding: "⌥]" },
  { id: "magnifierZoomOut", label: "放大镜倍数 −", group: "放大镜", defaultBinding: "⌥[" },
  { id: "magnifierReset", label: "放大镜重置", group: "放大镜", defaultBinding: "⌘0" },
  { id: "autoScrollToggle", label: "自动滚动开关", group: "自动滚动", defaultBinding: "⇧⌘↓" },
  { id: "autoScrollFaster", label: "自动滚动加速", group: "自动滚动", defaultBinding: "⌥↓" },
  { id: "autoScrollSlower", label: "自动滚动减速", group: "自动滚动", defaultBinding: "⌥↑" },
  { id: "savePage", label: "保存当前页", group: "文件", defaultBinding: "⌘S" },
  { id: "exportRange", label: "导出页码范围…", group: "文件", defaultBinding: "⇧⌘S" },
  { id: "previousComic", label: "上一部漫画", group: "文件", defaultBinding: "⇧⌘←" },
  { id: "nextComic", label: "下一部漫画", group: "文件", defaultBinding: "⇧⌘→" },
  { id: "shortcutEditor", label: "快捷键设置", group: "设置", defaultBinding: "⌘⌥," },
  { id: "settings", label: "选项", group: "设置", defaultBinding: "⌘," },
];

/**
 * 别名键位：文档里的等价按键（↓ / Space / PageDown 都是下一页）。
 *
 * 只在主键位表里没有命中时生效，所以用户改键不会影响这些顺手的备用键。
 */
const ALIASES: Record<string, string> = {
  "↓": "pageNext",
  Space: "pageNext",
  PageDown: "pageNext",
  "↑": "pagePrev",
  "⇧Space": "pagePrev",
  PageUp: "pagePrev",
  "=": "zoomIn",
  _: "zoomOut",
};

export type ReaderShortcutHandlers = Partial<Record<string, () => void>>;

export interface UseReaderShortcutsOptions {
  bindings: ShortcutMap;
  handlers: ReaderShortcutHandlers;
  /** 无会话 / 编辑器打开时应关闭分发。 */
  enabled: boolean;
}

/** 绑定窗口 keydown：按键位 → 动作 → 处理器；输入框里只响应带 ⌘/⌃/⌥ 的组合。 */
export function useReaderShortcuts({
  bindings,
  handlers,
  enabled,
}: UseReaderShortcutsOptions): void {
  const index = useMemo(() => bindingIndex(READER_SHORTCUTS, bindings), [bindings]);
  // 监听器只在挂载时注册一次：会话/编辑器状态用 ref 读取，
  // 否则「打开漫画」后的第一下按键可能赶在 effect 重注册之前丢失（实测过的竞态）。
  const indexRef = useRef(index);
  indexRef.current = index;
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!enabledRef.current) return;
      const target = event.target as HTMLElement | null;
      const typing =
        target !== null &&
        (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable);
      if (typing && !event.metaKey && !event.ctrlKey && !event.altKey) return;

      const binding = bindingFromEvent(event);
      if (!binding) return;
      const actionId = indexRef.current[binding] ?? ALIASES[binding];
      if (!actionId) return;
      const handler = handlersRef.current[actionId];
      if (!handler) return;
      event.preventDefault();
      handler();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}
