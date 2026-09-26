// 按当前顺序分配期号对话框（见 docs/05 LIB-28）：参数 → 预览（含冲突）→ 应用 → 可撤销。
//
// 数据来源：`assignNumbersPreview`（只读计算，按传入顺序生成新期号）与 `assignNumbersApply` / `assignNumbersUndo`。
// 消费方：`App`（右键「按当前顺序分配期号…」）。
import { useCallback, useEffect, useMemo, useState } from "react";

import {
  describeError,
  type AssignNumberRowDto,
  type AssignNumbersApplyResultDto,
  type AssignNumbersConflictDto,
  type AssignNumbersLastRunDto,
  type ComicRowDto,
  type IpcClient,
} from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface AssignNumbersDialogProps {
  ipc: IpcClient;
  /** 当前视图顺序下的目标漫画（多选时只含选中的，顺序即序号顺序）。 */
  comics: readonly ComicRowDto[];
  onClose: () => void;
  onStatus: (message: string) => void;
  onApplied: () => void;
}

/** 五种状态的中文说明（与后端 `AssignNumberStatus` 一一对应）。 */
const STATUS_LABELS: Record<string, string> = {
  will_change: "将编号",
  unchanged: "无需变更",
  skipped: "已跳过",
  conflict: "冲突",
  missing: "无法处理",
};

export function AssignNumbersDialog({
  ipc,
  comics,
  onClose,
  onStatus,
  onApplied,
}: AssignNumbersDialogProps) {
  const [start, setStart] = useState("1");
  const [step, setStep] = useState("1");
  const [onlyEmpty, setOnlyEmpty] = useState(false);
  const [rows, setRows] = useState<AssignNumberRowDto[]>([]);
  const [conflicts, setConflicts] = useState<AssignNumbersConflictDto[]>([]);
  const [lastRun, setLastRun] = useState<AssignNumbersLastRunDto | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [summary, setSummary] = useState<AssignNumbersApplyResultDto | null>(null);

  /** 输入框里的数字（非整数或空 → null，交给后端报错前先禁用预览）。 */
  const options = useMemo(() => {
    const startValue = Number.parseInt(start, 10);
    const stepValue = Number.parseInt(step, 10);
    if (!Number.isFinite(startValue) || !Number.isFinite(stepValue)) return null;
    return { start: startValue, step: stepValue, onlyEmpty };
  }, [onlyEmpty, start, step]);

  const preview = useCallback(async () => {
    if (options === null) {
      setError("起始编号与步长必须是整数");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const next = await ipc.assignNumbersPreview({
        comicIds: comics.map((comic) => comic.id),
        options,
      });
      setRows(next.rows);
      setConflicts(next.conflicts);
      setSummary(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [comics, ipc, options]);

  // 参数变化后 300 ms 重新预览（只读计算，代价低）
  useEffect(() => {
    const timer = setTimeout(() => void preview(), 300);
    return () => clearTimeout(timer);
  }, [preview]);

  // 「撤销上一次批量编号」入口：打开对话框时查最近一次未撤销的批次
  const refreshLastRun = useCallback(async () => {
    try {
      setLastRun(await ipc.assignNumbersLast());
    } catch {
      setLastRun(null);
    }
  }, [ipc]);

  useEffect(() => {
    void refreshLastRun();
  }, [refreshLastRun]);

  const actionable = rows.filter((row) => row.status === "will_change").length;

  const apply = useCallback(async () => {
    if (options === null) return;
    setBusy(true);
    setError(null);
    try {
      const result = await ipc.assignNumbersApply({ rows, options });
      setSummary(result);
      onApplied();
      onStatus(
        `分配期号完成：${result.assigned} 部已编号 / ${result.skipped} 部跳过${result.failed > 0 ? ` / ${result.failed} 部失败` : ""}`,
      );
      void refreshLastRun();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, onApplied, onStatus, options, refreshLastRun, rows]);

  const undo = useCallback(
    async (runId: number) => {
      setBusy(true);
      setError(null);
      try {
        const result = await ipc.assignNumbersUndo(runId);
        onStatus(
          `已撤销 ${result.restored} 部的期号${result.failed > 0 ? `，${result.failed} 部失败` : ""}`,
        );
        if (result.failed > 0) {
          setError(result.failures.join("\n"));
        } else {
          setSummary(null);
        }
        onApplied();
        void refreshLastRun();
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    },
    [ipc, onApplied, onStatus, refreshLastRun],
  );

  return (
    <div className={styles.dialogBackdrop} data-testid="assign-numbers-dialog">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          <strong>按当前顺序分配期号</strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            关闭
          </button>
        </div>

        <div className={styles.dialogSection}>
          <label className={styles.metadataRow}>
            <span className={styles.inspectorLabel}>起始编号</span>
            <input
              aria-label="起始编号"
              value={start}
              inputMode="numeric"
              onChange={(event) => setStart(event.target.value)}
            />
          </label>
          <label className={styles.metadataRow}>
            <span className={styles.inspectorLabel}>步长</span>
            <input
              aria-label="步长"
              value={step}
              inputMode="numeric"
              onChange={(event) => setStep(event.target.value)}
            />
          </label>
          <label className={styles.metadataRow}>
            <input
              type="checkbox"
              aria-label="只处理未编号项"
              checked={onlyEmpty}
              onChange={(event) => setOnlyEmpty(event.target.checked)}
            />
            <span>只处理未编号项</span>
          </label>
          <p className={styles.dialogHint}>
            按下面列表的顺序（当前视图/拖拽顺序）依次写入期号；有冲突的行会被跳过。
          </p>
        </div>

        <div className={styles.organizeTable} data-testid="assign-rows">
          {rows.map((row, index) => (
            <div key={row.comicId} className={styles.assignRow} data-testid="assign-row">
              <span className={styles.assignIndex}>{index + 1}</span>
              <span className={styles.organizeStatus} data-status={row.status}>
                {STATUS_LABELS[row.status] ?? row.status}
              </span>
              <span className={styles.organizeCurrent}>
                {row.fileName || row.series || `#${row.comicId}`}
              </span>
              <span className={styles.organizeTarget}>
                {`${row.oldNumber || "无"} → ${row.newNumber || "—"}`}
                {row.detail ? ` · ${row.detail}` : ""}
              </span>
              <span />
            </div>
          ))}
          {rows.length === 0 ? (
            <p className={styles.dialogHint}>没有可分配的漫画。</p>
          ) : null}
        </div>

        {conflicts.length > 0 ? (
          <div data-testid="assign-conflicts">
            <p className={styles.dialogHint}>{`${conflicts.length} 项冲突（将跳过）：`}</p>
            {conflicts.map((conflict) => (
              <p key={conflict.comicId} className={styles.organizeCurrent}>
                {`${conflict.series || "（无系列）"} #${conflict.number} 已被 ${conflict.occupiedBy.join("、")} 占用`}
              </p>
            ))}
          </div>
        ) : null}

        {summary ? (
          <div data-testid="assign-summary">
            <p className={styles.dialogHint}>
              {`${summary.assigned} 部已编号 / ${summary.skipped} 部跳过 / ${summary.failed} 部失败`}
            </p>
            <div className={styles.secondaryActions}>
              <button
                type="button"
                className={styles.secondaryAction}
                disabled={busy || !summary.runId}
                onClick={() => {
                  if (summary.runId) void undo(summary.runId);
                }}
              >
                撤销本次编号
              </button>
            </div>
          </div>
        ) : null}

        {error ? (
          <p className={styles.searchError} data-testid="assign-error">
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
            {`应用（${actionable} 部）`}
          </button>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={busy}
            onClick={() => void preview()}
          >
            重新预览
          </button>
          {lastRun ? (
            <button
              type="button"
              className={styles.secondaryAction}
              disabled={busy}
              data-testid="assign-undo-last"
              onClick={() => void undo(lastRun.runId)}
            >
              {`撤销上一次批量编号（${lastRun.assigned} 部）`}
            </button>
          ) : null}
        </div>
      </div>
    </div>
  );
}
