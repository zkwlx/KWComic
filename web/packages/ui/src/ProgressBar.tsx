export interface ProgressBarProps {
  /** 0..=100 */
  percent: number;
  label?: string;
  /** 是否可取消（显示取消按钮） */
  onCancel?: () => void;
}

export function ProgressBar({ percent, label, onCancel }: ProgressBarProps) {
  const clamped = Math.min(100, Math.max(0, percent));
  return (
    <div className="flex items-center gap-2" data-testid="progress-bar">
      <div
        role="progressbar"
        aria-valuenow={Math.round(clamped)}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-label={label ?? "进度"}
        className="h-1.5 min-w-24 flex-1 overflow-hidden rounded-full"
        style={{ background: "var(--cs-surface-2)" }}
      >
        <div
          className="h-full rounded-full transition-[width]"
          style={{ width: `${clamped}%`, background: "var(--cs-accent)" }}
        />
      </div>
      {label ? <span className="text-[11px]">{label}</span> : null}
      {onCancel ? (
        <button
          type="button"
          onClick={onCancel}
          className="text-[11px] underline"
          style={{ color: "var(--cs-text-2)" }}
        >
          取消
        </button>
      ) : null}
    </div>
  );
}
