// 保存当前页 / 导出页码范围（见 docs/06 READ-22）。
//
// 数据来源：`App` 传入的会话与当前页；输出：调用 `reader_export_pages` 并消费
// `reader-export-progress` / `reader-export-done` / `reader-export-failed` 事件。
// 交互：先做同名文件预检，冲突时提示「覆盖 / 全部覆盖 / 跳过 / 取消」；导出中可取消。
import { useCallback, useEffect, useRef, useState } from "react";

import {
  describeError,
  subscribe,
  type IpcClient,
  type ReaderExportNaming,
  type ReaderExportSummaryDto,
  type ReaderStateDto,
} from "@comic-suite/ipc";

import styles from "./reader.module.css";
import { checkPageRange, type ExportFormatKey } from "./reader-view";

/** 导出参数（`mode="save"` 表示 ⌘S 已由系统保存对话框确定路径，直接开跑）。 */
export interface ExportPreset {
  mode: "range" | "save";
  range: string;
  dir: string;
  format: ExportFormatKey;
  quality: number;
  applyFilters: boolean;
  naming: ReaderExportNaming;
}

export interface ExportPagesDialogProps {
  ipc: IpcClient;
  session: ReaderStateDto;
  /** 「系列 期号」前缀（范围导出的文件名用）。 */
  namePrefix: string;
  preset: ExportPreset;
  onClose: () => void;
  onStatus: (message: string) => void;
}

interface ExportProgressState {
  done: number;
  total: number;
  page: number;
}

type ExportPhase = "form" | "conflict" | "running" | "done";

export function ExportPagesDialog({
  ipc,
  session,
  namePrefix,
  preset,
  onClose,
  onStatus,
}: ExportPagesDialogProps) {
  const [phase, setPhase] = useState<ExportPhase>(preset.mode === "save" ? "running" : "form");
  const [range, setRange] = useState(preset.range);
  const [dir, setDir] = useState(preset.dir);
  const [format, setFormat] = useState<ExportFormatKey>(preset.format);
  const [quality, setQuality] = useState(preset.quality);
  const [applyFilters, setApplyFilters] = useState(preset.applyFilters);
  const [conflicts, setConflicts] = useState<string[]>([]);
  const [progress, setProgress] = useState<ExportProgressState>({ done: 0, total: 0, page: 0 });
  const [summary, setSummary] = useState<ReaderExportSummaryDto | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const started = useRef(false);
  const rangeError = checkPageRange(range, session.pageCount);

  // 事件先于命令订阅：导出很快结束时也不会漏掉 done/failed
  useEffect(() => {
    const unsubscribers: Array<() => void> = [];
    void (async () => {
      try {
        unsubscribers.push(
          await subscribe<ExportProgressState>("reader-export-progress", (payload) =>
            setProgress(payload),
          ),
          await subscribe<ReaderExportSummaryDto>("reader-export-done", (payload) => {
            setSummary(payload);
            setPhase("done");
          }),
          await subscribe<string>("reader-export-failed", (payload) => {
            setFailure(payload);
            setPhase("done");
          }),
        );
      } catch {
        // 浏览器模式 / 单测没有 Tauri 事件总线：忽略订阅失败
      }
    })();
    return () => {
      for (const unsubscribe of unsubscribers) unsubscribe();
    };
  }, []);

  const request = useCallback(
    (overwrite: "overwrite" | "skip", naming: ReaderExportNaming) => ({
      sessionId: session.sessionId,
      range,
      dir,
      format,
      quality,
      applyFilters,
      naming,
      overwrite,
    }),
    [applyFilters, dir, format, quality, range, session.sessionId],
  );

  const start = useCallback(
    async (overwrite: "overwrite" | "skip", naming: ReaderExportNaming = preset.naming) => {
      setPhase("running");
      setFailure(null);
      setSummary(null);
      try {
        await ipc.exportPages(request(overwrite, naming));
      } catch (cause) {
        setFailure(describeError(cause));
        setPhase("done");
      }
    },
    [ipc, preset.naming, request],
  );

  // ⌘S：系统保存对话框已经确认过覆盖，直接开始
  useEffect(() => {
    if (preset.mode !== "save" || started.current) return;
    started.current = true;
    void start("overwrite");
  }, [preset.mode, start]);

  const beginRangeExport = useCallback(async () => {
    if (rangeError) return;
    const naming: ReaderExportNaming = { kind: "pattern", prefix: namePrefix };
    try {
      const existing = await ipc.exportConflicts(request("skip", naming));
      if (existing.length > 0) {
        setConflicts(existing);
        setPhase("conflict");
        return;
      }
    } catch (cause) {
      setFailure(describeError(cause));
      setPhase("done");
      return;
    }
    await start("skip", naming);
  }, [ipc, namePrefix, rangeError, request, start]);

  const pickDirectory = useCallback(async () => {
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, multiple: false });
      if (typeof picked === "string") setDir(picked);
    } catch {
      onStatus("目录选择仅在桌面应用中可用");
    }
  }, [onStatus]);

  useEffect(() => {
    if (phase !== "done" || !summary) return;
    const parts = [`已导出 ${summary.written} 张`];
    if (summary.skipped > 0) parts.push(`跳过 ${summary.skipped} 张`);
    if (summary.failed > 0) parts.push(`失败 ${summary.failed} 张`);
    if (summary.cancelled) parts.push("（已取消）");
    onStatus(`${parts.join("，")} · ${summary.dir}`);
  }, [onStatus, phase, summary]);

  const progressText =
    progress.total > 0 ? `正在导出 ${progress.done}/${progress.total} 页（第 ${progress.page} 页）` : "正在准备…";

  return (
    <div className={styles.exportOverlay} data-testid="export-dialog">
      <div className={styles.exportPanel}>
        <div className={styles.exportTitle}>
          {preset.mode === "save" ? "保存当前页" : "导出页码范围"}
        </div>

        {phase === "form" ? (
          <>
            <label className={styles.exportRow}>
              <span className={styles.exportLabel}>页码范围</span>
              <input
                aria-label="页码范围"
                value={range}
                placeholder="如 5-12 或 1,3,5-9（留空 = 全部）"
                onChange={(event) => setRange(event.target.value)}
              />
            </label>
            <label className={styles.exportRow}>
              <span className={styles.exportLabel}>目录</span>
              <input
                aria-label="导出目录"
                value={dir}
                onChange={(event) => setDir(event.target.value)}
              />
              <button type="button" className={styles.exportAction} onClick={() => void pickDirectory()}>
                选择…
              </button>
            </label>
            <label className={styles.exportRow}>
              <span className={styles.exportLabel}>格式</span>
              <select
                aria-label="导出格式"
                value={format}
                onChange={(event) => setFormat(event.target.value as ExportFormatKey)}
              >
                <option value="jpg">JPG</option>
                <option value="png">PNG</option>
                <option value="webp">WebP（无损）</option>
              </select>
              {format === "jpg" ? (
                <>
                  <span className={styles.exportLabel}>质量</span>
                  <input
                    type="range"
                    min={1}
                    max={100}
                    value={quality}
                    aria-label="导出质量"
                    onChange={(event) => setQuality(Number(event.target.value))}
                  />
                  <span className={styles.exportValue}>{quality}</span>
                </>
              ) : null}
            </label>
            <label className={styles.exportRow}>
              <input
                type="checkbox"
                checked={applyFilters}
                aria-label="应用当前图像调整"
                onChange={(event) => setApplyFilters(event.target.checked)}
              />
              <span>应用当前图像调整与旋转</span>
            </label>
            {rangeError ? (
              <p className={styles.exportError} data-testid="export-range-error">
                {rangeError}
              </p>
            ) : null}
            <p className={styles.exportHint}>
              {`导出原始分辨率（不是当前显示尺寸）· 已存在同名文件会先询问 · 共 ${session.pageCount} 页`}
            </p>
            <div className={styles.exportActions}>
              <button
                type="button"
                className={styles.exportAction}
                disabled={rangeError !== null || dir.trim().length === 0}
                onClick={() => void beginRangeExport()}
              >
                开始导出
              </button>
              <button type="button" className={styles.exportAction} onClick={onClose}>
                关闭
              </button>
            </div>
          </>
        ) : null}

        {phase === "conflict" ? (
          <>
            <p data-testid="export-conflict">{`有 ${conflicts.length} 个同名文件已存在（首个：${conflicts[0]}）`}</p>
            <div className={styles.exportActions}>
              <button
                type="button"
                className={styles.exportAction}
                onClick={() => void start("overwrite")}
              >
                覆盖
              </button>
              <button
                type="button"
                className={styles.exportAction}
                onClick={() => void start("overwrite")}
              >
                全部覆盖
              </button>
              <button type="button" className={styles.exportAction} onClick={() => void start("skip")}>
                跳过
              </button>
              <button type="button" className={styles.exportAction} onClick={onClose}>
                取消
              </button>
            </div>
          </>
        ) : null}

        {phase === "running" ? (
          <>
            <p data-testid="export-progress">{progressText}</p>
            <progress
              className={styles.exportProgressBar}
              max={Math.max(1, progress.total)}
              value={progress.done}
            />
            <div className={styles.exportActions}>
              <button
                type="button"
                className={styles.exportAction}
                onClick={() => void ipc.cancelExport()}
              >
                取消
              </button>
            </div>
          </>
        ) : null}

        {phase === "done" ? (
          <>
            {summary ? (
              <p data-testid="export-summary">
                {`已导出 ${summary.written} 张，跳过 ${summary.skipped} 张，失败 ${summary.failed} 张${
                  summary.cancelled ? "（已取消）" : ""
                }`}
              </p>
            ) : null}
            {failure ? (
              <p className={styles.exportError} data-testid="export-error">
                {failure}
              </p>
            ) : null}
            <div className={styles.exportActions}>
              <button type="button" className={styles.exportAction} onClick={onClose}>
                完成
              </button>
            </div>
          </>
        ) : null}
      </div>
    </div>
  );
}
