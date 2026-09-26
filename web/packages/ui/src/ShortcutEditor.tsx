// 快捷键编辑器（见 docs/07 第 5 节）：录制、冲突检测、恢复默认。
//
// 数据来源：调用方给出的动作表与覆盖映射（来自设置）。
// 消费方：阅读器/书库的「选项 → 快捷键」对话框；保存前必须无冲突或已确认覆盖。
import { useCallback, useEffect, useMemo, useState } from "react";

import {
  bindingFromEvent,
  findConflicts,
  isReservedBinding,
  resetBinding,
  resolveBinding,
  type ShortcutAction,
  type ShortcutMap,
} from "./shortcuts";
import styles from "./ShortcutEditor.module.css";

export interface ShortcutEditorProps {
  actions: readonly ShortcutAction[];
  /** 当前覆盖映射（未登记的动作用默认值）。 */
  value: ShortcutMap;
  /** 保存（父组件负责持久化）；保存后编辑器保持打开。 */
  onSave: (map: ShortcutMap) => void;
  onClose: () => void;
}

export function ShortcutEditor({ actions, value, onSave, onClose }: ShortcutEditorProps) {
  const [draft, setDraft] = useState<ShortcutMap>(value);
  const [recording, setRecording] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  // 录制：拦截下一次按键（Esc 取消录制）
  useEffect(() => {
    if (!recording) return;
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        setRecording(null);
        return;
      }
      const binding = bindingFromEvent(event);
      if (!binding) return;
      if (isReservedBinding(binding)) {
        setProblem(`${binding} 由系统保留，不能分配`);
        return;
      }
      setDraft((current) => ({ ...current, [recording]: binding }));
      setProblem(null);
      setRecording(null);
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [recording]);

  const conflicts = useMemo(() => {
    const result: Record<string, string[]> = {};
    for (const action of actions) {
      const binding = resolveBinding(action, draft);
      const others = findConflicts(actions, draft, action.id, binding);
      if (others.length > 0) result[action.id] = others;
    }
    return result;
  }, [actions, draft]);

  const conflictCount = Object.keys(conflicts).length;

  const save = useCallback(() => {
    if (conflictCount > 0) {
      setProblem("存在冲突：请先解决同一键位被多个功能占用的情况");
      return;
    }
    setProblem(null);
    onSave(draft);
  }, [conflictCount, draft, onSave]);

  const groups = useMemo(() => {
    const order: string[] = [];
    const byGroup: Record<string, ShortcutAction[]> = {};
    for (const action of actions) {
      if (!byGroup[action.group]) {
        byGroup[action.group] = [];
        order.push(action.group);
      }
      byGroup[action.group]?.push(action);
    }
    return order.map((group) => ({ group, items: byGroup[group] ?? [] }));
  }, [actions]);

  const labelOf = (actionId: string): string =>
    actions.find((action) => action.id === actionId)?.label ?? actionId;

  return (
    <div className={styles.overlay} data-testid="shortcut-editor">
      <div className={styles.panel}>
        <div className={styles.title}>
          <span>快捷键设置</span>
          <button type="button" className={styles.action} aria-label="关闭快捷键设置" onClick={onClose}>
            ×
          </button>
        </div>
        <div className={styles.groups}>
          {groups.map(({ group, items }) => (
            <div key={group} className={styles.group}>
              <div className={styles.groupTitle}>{group}</div>
              {items.map((action) => {
                const binding = resolveBinding(action, draft);
                const actionConflicts = conflicts[action.id] ?? [];
                const overridden = draft[action.id] !== undefined;
                return (
                  <div key={action.id} className={styles.row}>
                    <span className={styles.label}>{action.label}</span>
                    <button
                      type="button"
                      className={styles.binding}
                      data-testid={`binding-${action.id}`}
                      aria-label={`${action.label} 键位`}
                      onClick={() => {
                        setProblem(null);
                        setRecording(action.id);
                      }}
                    >
                      {recording === action.id ? "按下新键位…（Esc 取消）" : binding}
                    </button>
                    <button
                      type="button"
                      className={styles.action}
                      disabled={!overridden}
                      onClick={() => setDraft((current) => resetBinding(current, action.id))}
                    >
                      恢复默认
                    </button>
                    {actionConflicts.length > 0 ? (
                      <span className={styles.conflict} data-testid={`conflict-${action.id}`}>
                        {`与「${actionConflicts.map(labelOf).join("、")}」冲突`}
                      </span>
                    ) : null}
                  </div>
                );
              })}
            </div>
          ))}
        </div>
        {problem ? (
          <p className={styles.problem} data-testid="shortcut-problem">
            {problem}
          </p>
        ) : null}
        <div className={styles.actions}>
          <button
            type="button"
            className={styles.action}
            disabled={conflictCount > 0}
            onClick={save}
          >
            保存
          </button>
          <button
            type="button"
            className={styles.action}
            onClick={() => {
              setDraft({});
              setProblem(null);
            }}
          >
            全部恢复默认
          </button>
          <button type="button" className={styles.action} onClick={onClose}>
            取消
          </button>
          <span className={styles.hint}>
            {conflictCount > 0 ? `${conflictCount} 项冲突未解决` : "点击键位后按新组合键录制"}
          </span>
        </div>
      </div>
    </div>
  );
}
