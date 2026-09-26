// 文件问题面板（见 docs/06 READ-30）：列出问题页与原因，支持复制详情与跳过损坏页。
//
// 数据来源：`reader_problems`（损坏/加密/截断的页，原因已脱敏）。
// 消费方：`App` 在渲染失败或点击警告浮层时展示；「跳过」由父组件写回并跳页。
import { useCallback, useState } from "react";

import { describeError, type PageProblemDto, type ReaderProblemKind } from "@comic-suite/ipc";

import styles from "./reader.module.css";

export interface ProblemsPanelProps {
  /** 文件名（复制详情用，不含路径）。 */
  fileName: string;
  problems: PageProblemDto[];
  /** 跳过某页并返回下一可读页；由父组件负责跳转。 */
  onSkip: (page: number) => Promise<void>;
  onClose: () => void;
  onStatus: (message: string) => void;
}

const KIND_LABELS: Record<ReaderProblemKind, string> = {
  encrypted: "已加密",
  corrupt: "内容损坏",
  truncated: "文件截断",
  unsupported: "格式不支持",
  unknown: "未知问题",
};

export function ProblemsPanel({
  fileName,
  problems,
  onSkip,
  onClose,
  onStatus,
}: ProblemsPanelProps) {
  const [busyPage, setBusyPage] = useState<number | null>(null);

  const copyDetails = useCallback(async () => {
    const lines = [
      `文件：${fileName}`,
      `问题页：${problems.length} 页`,
      ...problems.map(
        (problem) =>
          `第 ${problem.page} 页 · ${KIND_LABELS[problem.kind]}${problem.skipped ? "（已跳过）" : ""} · ${problem.reason}`,
      ),
    ];
    try {
      await navigator.clipboard.writeText(lines.join("\n"));
      onStatus("已复制问题详情（不含完整路径）");
    } catch (cause) {
      onStatus(`复制失败：${describeError(cause)}`);
    }
  }, [fileName, onStatus, problems]);

  return (
    <div className={styles.exportOverlay} data-testid="problems-panel">
      <div className={styles.exportPanel}>
        <div className={styles.exportTitle}>文件问题</div>
        {problems.length === 0 ? (
          <p className={styles.exportHint}>当前没有检测到问题页。</p>
        ) : (
          <ul className={styles.problemList}>
            {problems.map((problem) => (
              <li key={problem.page} className={styles.problemItem} data-testid="problem-item">
                <span className={styles.problemPage}>{`第 ${problem.page} 页`}</span>
                <span className={styles.problemKind}>{KIND_LABELS[problem.kind]}</span>
                <span className={styles.problemReason}>{problem.reason}</span>
                {problem.skipped ? (
                  <span className={styles.problemSkipped}>已跳过</span>
                ) : (
                  <button
                    type="button"
                    className={styles.exportAction}
                    disabled={busyPage === problem.page}
                    onClick={() => {
                      setBusyPage(problem.page);
                      void onSkip(problem.page).finally(() => setBusyPage(null));
                    }}
                  >
                    跳过此页
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}
        <div className={styles.exportActions}>
          <button type="button" className={styles.exportAction} onClick={() => void copyDetails()}>
            复制详情
          </button>
          <button
            type="button"
            className={styles.exportAction}
            onClick={() => {
              const first = problems.find((problem) => !problem.skipped) ?? problems[0];
              if (!first) return;
              setBusyPage(first.page);
              void onSkip(first.page).finally(() => setBusyPage(null));
            }}
          >
            跳过损坏页继续阅读
          </button>
          <button type="button" className={styles.exportAction} onClick={onClose}>
            关闭
          </button>
        </div>
      </div>
    </div>
  );
}
