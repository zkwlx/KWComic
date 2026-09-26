// 搜索语法帮助对话框（见 docs/05 LIB-10）：字段表 + 示例 + 一键复制。
// 数据来源：后端 `library_search_fields`（字段白名单与“是否已接入”的唯一来源）。
import type { SearchFieldDto } from "@comic-suite/ipc";

import styles from "./library.module.css";

/** 常用示例（点一下即可复制；与语法引擎的表达式一一对应）。 */
const EXAMPLES: readonly string[] = [
  'series:星落 rating>=4',
  'read:false hasBeenOpened:true',
  'label:"待重读" OR list:favorites',
  'publisher:Image added<30',
];

const KIND_LABELS: Record<string, string> = {
  text: "文本（: 包含 / = 相等）",
  number: "数值（> >= < <= =）",
  bool: "布尔（true/false/yes/no/1/0）",
  days: "距今天数（added<7 = 最近 7 天）",
  enum: "枚举",
};

export interface SearchHelpDialogProps {
  fields: readonly SearchFieldDto[];
  onClose: () => void;
}

async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // 剪贴板不可用时忽略：用户仍可手动选中复制
  }
}

export function SearchHelpDialog({ fields, onClose }: SearchHelpDialogProps) {
  return (
    <div className={styles.dialogBackdrop} onClick={onClose}>
      <div
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-label="搜索语法帮助"
        data-testid="search-help"
        onClick={(event) => event.stopPropagation()}
      >
        <div className={styles.dialogHeader}>
          <strong>搜索语法</strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            关闭
          </button>
        </div>
        <p className={styles.dialogHint}>
          空格等同 AND；`OR` / `NOT` / `-` 取反；`"引号"` 保护空格；`(` `)` 控制优先级；
          裸文本会在文件名与元数据里搜索。
        </p>
        <div className={styles.dialogSection}>
          <div className={styles.inspectorLabel}>示例（点击复制）</div>
          {/* 示例不带引号样式，直接展示查询串 */}
          {EXAMPLES.map((example) => (
            <button
              key={example}
              type="button"
              className={styles.exampleRow}
              onClick={() => void copyText(example)}
            >
              {example}
            </button>
          ))}
        </div>
        <div className={styles.dialogSection}>
          <div className={styles.inspectorLabel}>字段表（灰字为尚未接入，查询会明确报错）</div>
          {fields.map((field) => (
            <div
              key={field.name}
              className={`${styles.fieldRow} ${field.supported ? "" : styles.fieldRowPlanned}`}
              data-testid="search-field-row"
            >
              <span className={styles.fieldName}>{field.display}</span>
              <span className={styles.fieldKind}>
                {KIND_LABELS[field.kind] ?? field.kind}
                {field.supported ? "" : " · 计划 M5"}
              </span>
              <button
                type="button"
                className={styles.exampleRowCompact}
                title="复制示例"
                onClick={() => void copyText(field.example)}
              >
                {field.example}
              </button>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
