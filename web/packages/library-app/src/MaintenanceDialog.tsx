// 库维护对话框（见 docs/05 LIB-30）：立即备份 / 备份历史（恢复·删除）/ 修复 / 重建。
//
// 数据来源：`maintenanceBackup*` / `maintenanceRestore` / `maintenanceRepair` / `maintenanceRebuild`。
// 消费方：`App`（工具栏「库维护」）。
import { useCallback, useEffect, useState } from "react";

import { describeError, type BackupEntryDto, type IpcClient } from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface MaintenanceDialogProps {
  ipc: IpcClient;
  onClose: () => void;
  onStatus: (message: string) => void;
  onApplied: () => void;
}

function formatBytes(bytes: number): string {
  const mib = 1024 * 1024;
  if (bytes >= mib) return `${(bytes / mib).toFixed(1)} MB`;
  const kib = 1024;
  if (bytes >= kib) return `${Math.round(bytes / kib)} KB`;
  return `${bytes} B`;
}

const KIND_LABELS: Record<string, string> = {
  auto: "自动",
  manual: "手动",
  pre_migration: "迁移前",
};

export function MaintenanceDialog({
  ipc,
  onClose,
  onStatus,
  onApplied,
}: MaintenanceDialogProps) {
  const [backups, setBackups] = useState<BackupEntryDto[]>([]);
  const [report, setReport] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      setBackups(await ipc.maintenanceBackups());
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc]);

  useEffect(() => {
    void load();
  }, [load]);

  const backupNow = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const entry = await ipc.maintenanceBackup("manual");
      onStatus(`已备份到 ${entry.filePath}（${formatBytes(entry.sizeBytes)}）`);
      await load();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, load, onStatus]);

  const restore = useCallback(
    async (entry: BackupEntryDto) => {
      if (
        !window.confirm(
          "将用这份备份替换当前数据库（当前库会先另存到 recovery/）。确定继续？",
        )
      ) {
        return;
      }
      setBusy(true);
      setError(null);
      try {
        const outcome = await ipc.maintenanceRestore(entry.id);
        onStatus(
          `已从备份恢复（${outcome.source}）${
            outcome.recoveryCopy ? `，恢复前的库已另存到 ${outcome.recoveryCopy}` : ""
          }`,
        );
        onApplied();
        await load();
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    },
    [ipc, load, onApplied, onStatus],
  );

  const deleteBackup = useCallback(
    async (entry: BackupEntryDto) => {
      setBusy(true);
      setError(null);
      try {
        await ipc.maintenanceDeleteBackup(entry.id);
        onStatus("已删除该备份");
        await load();
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    },
    [ipc, load, onStatus],
  );

  const repair = useCallback(
    async (deep: boolean) => {
      setBusy(true);
      setError(null);
      setReport(null);
      try {
        const outcome = await ipc.maintenanceRepair(deep);
        setReport(
          outcome.ok
            ? `检查通过（${outcome.quickCheck}${outcome.integrityCheck ? ` / ${outcome.integrityCheck}` : ""}）；已执行：${outcome.actions.join("、") || "无"}`
            : `检查未通过，需要从备份恢复或重建：${outcome.problems.join("；")}`,
        );
        if (!outcome.ok) setError("数据库检查未通过");
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    },
    [ipc],
  );

  const rebuild = useCallback(async () => {
    if (
      !window.confirm(
        "将重建库索引（保留评分/进度/标签/列表/封面与元数据，重建前导出 rebuilt-state.json）。确定继续？",
      )
    ) {
      return;
    }
    setBusy(true);
    setError(null);
    setReport(null);
    try {
      const outcome = await ipc.maintenanceRebuild();
      setReport(
        `已重建 ${outcome.comics} 条记录（标签 ${outcome.labelsRelinked} / 列表 ${outcome.listsRelinked} / 收藏 ${outcome.favoritesRelinked} 已恢复）；状态快照：${outcome.exportedState}`,
      );
      onApplied();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, onApplied]);

  return (
    <div className={styles.dialogBackdrop} data-testid="maintenance-dialog">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          <strong>库维护</strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            关闭
          </button>
        </div>

        <div className={styles.secondaryActions}>
          <button
            type="button"
            className={styles.primaryAction}
            disabled={busy}
            onClick={() => void backupNow()}
          >
            立即备份
          </button>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={busy}
            data-testid="repair-quick"
            onClick={() => void repair(false)}
          >
            快速检查并修复
          </button>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={busy}
            onClick={() => void repair(true)}
          >
            深度检查
          </button>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={busy}
            onClick={() => void rebuild()}
          >
            重建数据库
          </button>
        </div>

        {report ? (
          <p className={styles.dialogHint} data-testid="maintenance-report">
            {report}
          </p>
        ) : null}

        <div className={styles.dialogSectionTitle}>{`备份历史（${backups.length}）`}</div>
        <div className={styles.organizeTable} data-testid="backup-history">
          {backups.map((entry) => (
            <div key={entry.id} className={styles.backupRow} data-testid="backup-row">
              <span className={styles.dialogHint}>{KIND_LABELS[entry.kind] ?? entry.kind}</span>
              <span className={styles.organizeCurrent}>{entry.filePath}</span>
              <span className={styles.dialogHint}>
                {formatBytes(entry.sizeBytes)}
                {entry.exists ? "" : " · 文件已丢失"}
              </span>
              <button
                type="button"
                className={styles.secondaryAction}
                disabled={busy || !entry.exists}
                onClick={() => void restore(entry)}
              >
                恢复
              </button>
              <button
                type="button"
                className={styles.secondaryAction}
                disabled={busy}
                onClick={() => void deleteBackup(entry)}
              >
                删除
              </button>
            </div>
          ))}
          {backups.length === 0 ? (
            <p className={styles.dialogHint}>还没有备份；打开库时每天会自动备份一次。</p>
          ) : null}
        </div>

        {error ? (
          <p className={styles.searchError} data-testid="maintenance-error">
            {error}
          </p>
        ) : null}
      </div>
    </div>
  );
}
