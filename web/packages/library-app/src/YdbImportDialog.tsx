// 导入漫画信息包对话框（见 docs/05 LIB-31）：预览匹配结果 → 选择是否覆盖 → 导入。
//
// 数据来源：`ydbPreview`（只读）与 `ydbImport`；消费方：`App`（库工具里的「导入漫画信息…」）。
import { useCallback, useState } from "react";

import { describeError, type IpcClient, type YdbPreviewDto } from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface YdbImportDialogProps {
  ipc: IpcClient;
  path: string;
  preview: YdbPreviewDto;
  onClose: () => void;
  onStatus: (message: string) => void;
  onApplied: () => void;
}

export function YdbImportDialog({
  ipc,
  path,
  preview,
  onClose,
  onStatus,
  onApplied,
}: YdbImportDialogProps) {
  const [overwrite, setOverwrite] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const apply = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const summary = await ipc.ydbImport({ path, overwrite });
      onStatus(
        `已导入 ${summary.matched} 条（未匹配 ${summary.unmatched} 条，标签 +${summary.labelsAdded} / 列表 +${summary.listsAdded}）`,
      );
      onApplied();
      onClose();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, onApplied, onClose, onStatus, overwrite, path]);

  return (
    <div className={styles.dialogBackdrop} data-testid="ydb-import-dialog">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          <strong>导入漫画信息</strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            关闭
          </button>
        </div>

        <p className={styles.dialogHint}>{path}</p>
        <p className={styles.dialogHint} data-testid="ydb-preview-summary">
          {`共 ${preview.total} 条 · 按哈希匹配 ${preview.matched} 条 · 未匹配 ${preview.unmatched} 条`}
        </p>
        <label className={styles.metadataRow}>
          <input
            type="checkbox"
            aria-label="覆盖已有元数据"
            checked={overwrite}
            onChange={(event) => setOverwrite(event.target.checked)}
          />
          <span>覆盖已有元数据（默认只填空字段；进度/评分/标签/列表始终取并集）</span>
        </label>

        <div className={styles.organizeTable} data-testid="ydb-preview-rows">
          {preview.entries.slice(0, 100).map((entry) => (
            <div key={entry.hash} className={styles.organizeRow} data-testid="ydb-preview-row">
              <span className={styles.organizeStatus} data-status={entry.status}>
                {entry.status === "matched" ? "匹配" : "未匹配"}
              </span>
              <span className={styles.organizeCurrent}>{entry.series || entry.title || entry.hash}</span>
              <span className={styles.organizeTarget}>{entry.number}</span>
              <span />
              <span className={styles.dialogHint}>{entry.hash.slice(0, 8)}</span>
            </div>
          ))}
        </div>

        {error ? (
          <p className={styles.searchError} data-testid="ydb-import-error">
            {error}
          </p>
        ) : null}

        <div className={styles.secondaryActions}>
          <button
            type="button"
            className={styles.primaryAction}
            disabled={busy || preview.matched === 0}
            onClick={() => void apply()}
          >
            {`导入（${preview.matched} 条）`}
          </button>
        </div>
      </div>
    </div>
  );
}
