// 重命名 / 整理到文件夹对话框（见 docs/05 LIB-26 / LIB-27）：预览 → 应用 → 可撤销。
//
// 数据来源：`organizePreview` / `organizeFolderPreview`（只读计算）与 `organizeApply` / `organizeFolderApply`。
// 消费方：`App`（右键「重命名文件…」/「整理到文件夹…」）。
import { useCallback, useEffect, useMemo, useState } from "react";

import {
  describeError,
  type ComicRowDto,
  type IpcClient,
  type OrganizeApplyResultDto,
  type OrganizeRenameRowDto,
} from "@comic-suite/ipc";

import styles from "./library.module.css";

export type OrganizeMode = "rename" | "folder";

export interface OrganizeDialogProps {
  ipc: IpcClient;
  mode: OrganizeMode;
  comics: readonly ComicRowDto[];
  onClose: () => void;
  onStatus: (message: string) => void;
  onApplied: () => void;
}

/** 状态中文说明（六类，见 docs/05 LIB-26 第 3 条）。 */
const STATUS_LABELS: Record<string, string> = {
  will_rename: "将重命名",
  unchanged: "无需变更",
  conflict: "冲突",
  missing: "文件缺失",
  no_metadata: "缺少元数据",
  manual_change: "手工修改",
};

const DEFAULT_TEMPLATES: Record<OrganizeMode, string> = {
  rename: "{series} {number:000}",
  folder: "{series}/Vol.{volume}/",
};

export function OrganizeDialog({
  ipc,
  mode,
  comics,
  onClose,
  onStatus,
  onApplied,
}: OrganizeDialogProps) {
  const [template, setTemplate] = useState(DEFAULT_TEMPLATES[mode]);
  const [rows, setRows] = useState<OrganizeRenameRowDto[]>([]);
  const [excluded, setExcluded] = useState<Record<number, boolean>>({});
  const [overrides, setOverrides] = useState<Record<number, string>>({});
  const [onlyChanged, setOnlyChanged] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [summary, setSummary] = useState<OrganizeApplyResultDto | null>(null);

  const preview = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const comicIds = comics.map((comic) => comic.id);
      const request = { comicIds, template };
      const next =
        mode === "rename"
          ? await ipc.organizePreview(request)
          : await ipc.organizeFolderPreview(request);
      setRows(next);
      setOverrides({});
      setSummary(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [comics, ipc, mode, template]);

  // 模板变化后 300 ms 重新预览（只读计算，代价低）
  useEffect(() => {
    const timer = setTimeout(() => void preview(), 300);
    return () => clearTimeout(timer);
  }, [preview]);

  /** 手改目标名：本地改状态为 manual_change（后端应用时按目标是否存在重新判定）。 */
  const setManualTarget = useCallback((row: OrganizeRenameRowDto, target: string) => {
    setOverrides((current) => ({ ...current, [row.comicId]: target }));
  }, []);

  const effectiveRows = useMemo(
    () =>
      rows
        .filter((row) => !excluded[row.comicId])
        .map((row) => {
          const override = overrides[row.comicId];
          if (override === undefined || override === row.targetName) return row;
          return { ...row, targetName: override, status: "manual_change", detail: "手工修改" };
        }),
    [excluded, overrides, rows],
  );

  const visibleRows = useMemo(
    () =>
      onlyChanged
        ? effectiveRows.filter((row) => row.status !== "unchanged")
        : effectiveRows,
    [effectiveRows, onlyChanged],
  );

  const actionable = effectiveRows.filter(
    (row) => row.status === "will_rename" || row.status === "manual_change",
  ).length;

  const apply = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const request = { rows: effectiveRows, template };
      const result =
        mode === "rename"
          ? await ipc.organizeApply(request)
          : await ipc.organizeFolderApply(request);
      setSummary(result);
      onApplied();
      onStatus(
        `${mode === "rename" ? "重命名" : "整理"}完成：${result.renamed} 个已处理 / ${result.skipped} 个跳过 / ${result.failed} 个失败`,
      );
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [effectiveRows, ipc, mode, onApplied, onStatus, template]);

  const undo = useCallback(async () => {
    if (!summary?.runId) return;
    setBusy(true);
    try {
      const result = await ipc.organizeUndo(summary.runId);
      onStatus(`已撤销 ${result.restored} 个${result.failed > 0 ? `，${result.failed} 个失败` : ""}`);
      if (result.failed > 0) {
        setError(result.failures.join("\n"));
      } else {
        setSummary(null);
      }
      onApplied();
      void preview();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, onApplied, onStatus, preview, summary]);

  const copyFailures = useCallback(async () => {
    if (!summary || summary.failures.length === 0) return;
    try {
      await navigator.clipboard.writeText(summary.failures.join("\n"));
      onStatus("已复制失败明细");
    } catch (cause) {
      onStatus(`复制失败：${describeError(cause)}`);
    }
  }, [onStatus, summary]);

  return (
    <div className={styles.dialogBackdrop} data-testid="organize-dialog">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          <strong>{mode === "rename" ? "重命名文件" : "整理到文件夹"}</strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            关闭
          </button>
        </div>

        <label className={styles.metadataRow}>
          <span className={styles.inspectorLabel}>
            {mode === "rename" ? "文件名格式" : "路径格式"}
          </span>
          <input
            aria-label="格式模板"
            value={template}
            onChange={(event) => setTemplate(event.target.value)}
            placeholder={DEFAULT_TEMPLATES[mode]}
          />
        </label>
        <p className={styles.dialogHint}>
          {mode === "rename"
            ? "支持 {series} {number:000} 与可选段 <...>；文件名里不能出现 /"
            : "用 / 分层；以 / 结尾表示只给目录、沿用原文件名"}
        </p>

        <label className={styles.metadataRow}>
          <input
            type="checkbox"
            aria-label="只显示需要变更的项"
            checked={onlyChanged}
            onChange={(event) => setOnlyChanged(event.target.checked)}
          />
          <span>只显示需要变更的项</span>
        </label>

        <div className={styles.organizeTable} data-testid="organize-rows">
          {visibleRows.map((row) => (
            <div key={row.comicId} className={styles.organizeRow} data-testid="organize-row">
              <span className={styles.organizeStatus} data-status={row.status}>
                {STATUS_LABELS[row.status] ?? row.status}
              </span>
              <span className={styles.organizeCurrent}>{row.currentName}</span>
              <span className={styles.organizeTarget}>
                {row.targetPath}
                {row.detail ? ` · ${row.detail}` : ""}
              </span>
              {mode === "rename" ? (
                <input
                  aria-label={`目标名 ${row.currentName}`}
                  value={overrides[row.comicId] ?? row.targetName}
                  onChange={(event) => setManualTarget(row, event.target.value)}
                />
              ) : null}
              <button
                type="button"
                className={styles.secondaryAction}
                onClick={() =>
                  setExcluded((current) => ({
                    ...current,
                    [row.comicId]: !current[row.comicId],
                  }))
                }
              >
                {excluded[row.comicId] ? "移回列表" : "移出列表"}
              </button>
            </div>
          ))}
          {visibleRows.length === 0 ? (
            <p className={styles.dialogHint}>没有需要处理的项（或全部状态为「无需变更」）。</p>
          ) : null}
        </div>

        {summary ? (
          <div data-testid="organize-summary">
            <p className={styles.dialogHint}>
              {`${summary.renamed} 个已处理 / ${summary.skipped} 个跳过 / ${summary.failed} 个失败`}
            </p>
            <div className={styles.secondaryActions}>
              <button
                type="button"
                className={styles.secondaryAction}
                disabled={busy || !summary.runId}
                onClick={() => void undo()}
              >
                撤销本次操作
              </button>
              {summary.failures.length > 0 ? (
                <button
                  type="button"
                  className={styles.secondaryAction}
                  onClick={() => void copyFailures()}
                >
                  复制失败明细
                </button>
              ) : null}
            </div>
          </div>
        ) : null}

        {error ? (
          <p className={styles.searchError} data-testid="organize-error">
            {error}
          </p>
        ) : null}

        <div className={styles.secondaryActions}>
          <button
            type="button"
            className={styles.primaryAction}
            disabled={busy || actionable === 0}
            onClick={() => void apply()}
          >
            {`应用（${actionable} 项）`}
          </button>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={busy}
            onClick={() => void preview()}
          >
            重新预览
          </button>
        </div>
      </div>
    </div>
  );
}
