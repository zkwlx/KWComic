// 「库受损」向导（见 docs/05 LIB-30）：打开库失败时给出 体检 / 修复 / 从备份恢复 三条路。
//
// 数据来源：`maintenanceDiagnose` / `maintenanceRepairPath` / `maintenanceRestorePath`（不依赖已打开的库）。
// 消费方：`App`（`useLibraryData` 打开库失败时置位）。
import { useCallback, useState } from "react";

import { describeError, type IpcClient, type LibraryDiagnosisDto } from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface DamagedLibraryDialogProps {
  ipc: IpcClient;
  diagnosis: LibraryDiagnosisDto;
  onClose: () => void;
  /** 修复/恢复成功后的重试入口（重新调用 libraryOpen）。 */
  onRetry: () => void;
}

export function DamagedLibraryDialog({
  ipc,
  diagnosis,
  onClose,
  onRetry,
}: DamagedLibraryDialogProps) {
  const [current, setCurrent] = useState(diagnosis);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const repair = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const report = await ipc.maintenanceRepairPath(current.path, false);
      setMessage(
        report.ok
          ? `修复完成：${report.actions.join("、") || "没有需要修复的问题"}`
          : `仍有问题：${report.problems.join("；")}`,
      );
      setCurrent(await ipc.maintenanceDiagnose(current.path));
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [current.path, ipc]);

  const restore = useCallback(
    async (backupId: number) => {
      setBusy(true);
      setError(null);
      try {
        const outcome = await ipc.maintenanceRestorePath(current.path, backupId);
        setMessage(
          `已从备份恢复（${outcome.source}）${
            outcome.recoveryCopy ? `，损坏的库已隔离到 ${outcome.recoveryCopy}` : ""
          }`,
        );
        onRetry();
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    },
    [current.path, ipc, onRetry],
  );

  return (
    <div className={styles.dialogBackdrop} data-testid="damaged-dialog">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          <strong>库受损</strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            取消
          </button>
        </div>

        <p className={styles.dialogHint}>{`无法打开：${current.path}`}</p>
        <p className={styles.dialogHint}>
          {`体检结果：${current.ok ? "通过" : current.quickCheck || "未知"} · 版本 ${current.version ?? "?"} · 记录 ${current.comics ?? "?"} 条`}
        </p>
        {current.problems.map((problem) => (
          <p key={problem} className={styles.searchError}>
            {problem}
          </p>
        ))}

        <div className={styles.secondaryActions}>
          <button
            type="button"
            className={styles.primaryAction}
            disabled={busy}
            onClick={() => void repair()}
          >
            尝试修复
          </button>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={busy}
            onClick={onRetry}
          >
            重新打开
          </button>
        </div>

        <div className={styles.dialogSectionTitle}>{`从备份恢复（${current.backups.length}）`}</div>
        <div className={styles.organizeTable}>
          {current.backups.map((entry) => (
            <div key={entry.id} className={styles.backupRow}>
              <span className={styles.dialogHint}>{entry.kind}</span>
              <span className={styles.organizeCurrent}>{entry.filePath}</span>
              <button
                type="button"
                className={styles.secondaryAction}
                disabled={busy || !entry.exists}
                onClick={() => void restore(entry.id)}
              >
                恢复这份
              </button>
            </div>
          ))}
          {current.backups.length === 0 ? (
            <p className={styles.dialogHint}>
              没有可用备份。可以先「尝试修复」，或把损坏文件备份后重建库。
            </p>
          ) : null}
        </div>

        {message ? (
          <p className={styles.dialogHint} data-testid="damaged-message">
            {message}
          </p>
        ) : null}
        {error ? (
          <p className={styles.searchError} data-testid="damaged-error">
            {error}
          </p>
        ) : null}
      </div>
    </div>
  );
}
