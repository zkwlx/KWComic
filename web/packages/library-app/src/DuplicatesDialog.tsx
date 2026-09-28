// 查找重复项对话框（见 docs/05 LIB-29）：按内容哈希分组 → 标记保留项 → 移入废纸篓 / 忽略 / 导出报告。
//
// 数据来源：`duplicates`（只读检测）与 `duplicatesIgnore` / `duplicatesDelete` / `duplicatesExport`。
// 消费方：`App`（工具栏「查找重复项」）。
import { useCallback, useEffect, useState } from "react";

import {
  describeError,
  type DuplicateGroupDto,
  type DuplicatesReportDto,
  type IpcClient,
} from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface DuplicatesDialogProps {
  ipc: IpcClient;
  onClose: () => void;
  onStatus: (message: string) => void;
  onApplied: () => void;
}

/** 字节 → 人类可读（对话框里的汇总与释放空间提示）。 */
function formatBytes(bytes: number): string {
  const mib = 1024 * 1024;
  if (bytes >= mib) return `${(bytes / mib).toFixed(1)} MB`;
  const kib = 1024;
  if (bytes >= kib) return `${Math.round(bytes / kib)} KB`;
  return `${bytes} B`;
}

/** 每组的勾选状态：保留哪一份、删除哪些。 */
interface GroupSelection {
  keepComicId: number;
  removeComicIds: number[];
}

function defaultSelection(group: DuplicateGroupDto): GroupSelection {
  const keeper =
    group.copies.find((copy) => copy.suggestedKeeper) ?? group.copies[0];
  return {
    keepComicId: keeper?.comicId ?? 0,
    removeComicIds: group.copies
      .filter((copy) => copy.comicId !== keeper?.comicId)
      .map((copy) => copy.comicId),
  };
}

export function DuplicatesDialog({
  ipc,
  onClose,
  onStatus,
  onApplied,
}: DuplicatesDialogProps) {
  const [report, setReport] = useState<DuplicatesReportDto | null>(null);
  const [selections, setSelections] = useState<Record<string, GroupSelection>>({});
  const [includeIgnored, setIncludeIgnored] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const next = await ipc.duplicates({ minCopies: 2, includeIgnored });
      setReport(next);
      setSelections((current) => {
        const merged: Record<string, GroupSelection> = {};
        for (const group of next.groups) {
          merged[group.hash] = current[group.hash] ?? defaultSelection(group);
        }
        return merged;
      });
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [includeIgnored, ipc]);

  useEffect(() => {
    void load();
  }, [load]);

  const setKeeper = useCallback((group: DuplicateGroupDto, comicId: number) => {
    setSelections((current) => ({
      ...current,
      [group.hash]: {
        keepComicId: comicId,
        removeComicIds: group.copies
          .filter((copy) => copy.comicId !== comicId)
          .map((copy) => copy.comicId),
      },
    }));
  }, []);

  const toggleRemove = useCallback((group: DuplicateGroupDto, comicId: number) => {
    setSelections((current) => {
      const selection = current[group.hash] ?? defaultSelection(group);
      const removeComicIds = selection.removeComicIds.includes(comicId)
        ? selection.removeComicIds.filter((id) => id !== comicId)
        : [...selection.removeComicIds, comicId];
      return { ...current, [group.hash]: { ...selection, removeComicIds } };
    });
  }, []);

  const removeGroupCopies = useCallback(
    async (group: DuplicateGroupDto) => {
      const selection = selections[group.hash] ?? defaultSelection(group);
      const targets = selection.removeComicIds;
      if (targets.length === 0) return;
      const freed = group.copies
        .filter((copy) => targets.includes(copy.comicId))
        .reduce((sum, copy) => sum + copy.sizeBytes, 0);
      if (
        !window.confirm(
          `将把 ${targets.length} 个副本移入废纸篓（可恢复），预计释放 ${formatBytes(freed)}。继续？`,
        )
      ) {
        return;
      }
      setBusy(true);
      setError(null);
      try {
        const result = await ipc.duplicatesDelete({
          keepComicId: selection.keepComicId,
          deleteComicIds: targets,
        });
        onStatus(
          `已移入废纸篓 ${result.deleted} 个副本，释放约 ${formatBytes(freed)}${
            result.failures.length > 0 ? `，${result.failures.length} 个失败` : ""
          }`,
        );
        if (result.failures.length > 0) setError(result.failures.join("\n"));
        onApplied();
        await load();
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    },
    [ipc, load, onApplied, onStatus, selections],
  );

  const ignoreGroup = useCallback(
    async (group: DuplicateGroupDto, ignored: boolean) => {
      setBusy(true);
      setError(null);
      try {
        await ipc.duplicatesIgnore(group.hash, ignored);
        onStatus(ignored ? "已忽略该组（后续不再提示）" : "已取消忽略");
        await load();
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    },
    [ipc, load, onStatus],
  );

  const exportCsv = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const dir = await open({ directory: true, multiple: false });
      if (typeof dir !== "string") return;
      const path = await ipc.duplicatesExport({ dir, includeIgnored });
      onStatus(`已导出报告：${path}`);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [includeIgnored, ipc, onStatus]);

  return (
    <div className={styles.dialogBackdrop} data-testid="duplicates-dialog">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          <strong>查找重复项</strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            关闭
          </button>
        </div>

        <p className={styles.dialogHint}>
          {report
            ? `${report.groups.length} 组重复 · 可释放约 ${formatBytes(report.totalWastedBytes)}${
                report.ignoredGroupCount > 0
                  ? ` · 已忽略 ${report.ignoredGroupCount} 组`
                  : ""
              }`
            : "正在检测…"}
        </p>
        <label className={styles.metadataRow}>
          <input
            type="checkbox"
            aria-label="显示已忽略的组"
            checked={includeIgnored}
            onChange={(event) => setIncludeIgnored(event.target.checked)}
          />
          <span>显示已忽略的组</span>
        </label>

        <div className={styles.organizeTable} data-testid="duplicate-groups">
          {(report?.groups ?? []).map((group) => {
            const selection = selections[group.hash] ?? defaultSelection(group);
            return (
              <div key={group.hash} data-testid="duplicate-group" className={styles.dialogSection}>
                <div className={styles.dialogSectionTitle}>
                  {`${group.series || group.title || "（无系列）"} ${group.number}`}
                  <span className={styles.organizeCurrent}>
                    {` · ${group.copies.length} 份 · 可释放 ${formatBytes(group.wastedBytes)}${
                      group.ignored ? " · 已忽略" : ""
                    }`}
                  </span>
                </div>
                {group.differences.map((difference) => (
                  <p key={difference} className={styles.dialogHint}>
                    {difference}
                  </p>
                ))}
                {group.copies.map((copy) => (
                  <div key={copy.comicId} className={styles.duplicateRow} data-testid="duplicate-copy">
                    <label>
                      <input
                        type="radio"
                        aria-label={`保留 ${copy.path}`}
                        checked={selection.keepComicId === copy.comicId}
                        onChange={() => setKeeper(group, copy.comicId)}
                      />
                      <span>保留</span>
                    </label>
                    <span className={styles.organizeCurrent}>
                      {copy.path}
                      {copy.missing ? " · 文件缺失" : ""}
                    </span>
                    <span className={styles.dialogHint}>
                      {`${formatBytes(copy.sizeBytes)} · ${copy.numPages ?? "?"} 页 · 读到 ${copy.currentPage}`}
                    </span>
                    <label>
                      <input
                        type="checkbox"
                        aria-label={`删除 ${copy.path}`}
                        checked={selection.removeComicIds.includes(copy.comicId)}
                        disabled={selection.keepComicId === copy.comicId}
                        onChange={() => toggleRemove(group, copy.comicId)}
                      />
                      <span>删除</span>
                    </label>
                  </div>
                ))}
                <div className={styles.secondaryActions}>
                  <button
                    type="button"
                    className={styles.secondaryAction}
                    disabled={busy || selection.removeComicIds.length === 0}
                    onClick={() => void removeGroupCopies(group)}
                  >
                    {`移入废纸篓（${selection.removeComicIds.length} 个）`}
                  </button>
                  <button
                    type="button"
                    className={styles.secondaryAction}
                    disabled={busy}
                    onClick={() => void ignoreGroup(group, !group.ignored)}
                  >
                    {group.ignored ? "取消忽略此组" : "忽略此组"}
                  </button>
                </div>
              </div>
            );
          })}
          {report && report.groups.length === 0 ? (
            <p className={styles.dialogHint}>没有发现重复项。</p>
          ) : null}
        </div>

        {error ? (
          <p className={styles.searchError} data-testid="duplicates-error">
            {error}
          </p>
        ) : null}

        <div className={styles.secondaryActions}>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={busy}
            onClick={() => void load()}
          >
            重新检测
          </button>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={busy || !report || report.groups.length === 0}
            onClick={() => void exportCsv()}
          >
            导出 CSV 报告…
          </button>
        </div>
      </div>
    </div>
  );
}
