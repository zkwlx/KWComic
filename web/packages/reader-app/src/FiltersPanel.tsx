// 图像调整面板（见 docs/06 READ-19）：亮度/对比度/伽马 -100..100，实时预览 + 重置 + 设为默认。
// 数据来源：`App` 持有的当前调整值（来自 `reader_state`，改动后防抖写回后端）。
import type { ImageFilters } from "./reader-view";
import styles from "./reader.module.css";

export interface FiltersPanelProps {
  filters: ImageFilters;
  /** 拖动中（父组件用低分辨率预览 + 80ms 防抖）。 */
  onChange: (next: ImageFilters, dragging: boolean) => void;
  onReset: () => void;
  onSetDefault: () => void;
  onClose: () => void;
}

const SLIDERS: readonly { key: keyof ImageFilters; label: string }[] = [
  { key: "brightness", label: "亮度" },
  { key: "contrast", label: "对比度" },
  { key: "gamma", label: "伽马" },
];

export function FiltersPanel({
  filters,
  onChange,
  onReset,
  onSetDefault,
  onClose,
}: FiltersPanelProps) {
  return (
    <div className={styles.filtersPanel} data-testid="filters-panel">
      {SLIDERS.map(({ key, label }) => (
        <label key={key} className={styles.filtersRow}>
          <span className={styles.filtersLabel}>{label}</span>
          <input
            type="range"
            min={-100}
            max={100}
            step={1}
            value={filters[key]}
            aria-label={label}
            onChange={(event) =>
              onChange({ ...filters, [key]: Number(event.target.value) }, true)
            }
            onPointerUp={() => onChange(filters, false)}
            onKeyUp={() => onChange(filters, false)}
          />
          <span className={styles.filtersValue}>{filters[key]}</span>
        </label>
      ))}
      <div className={styles.filtersActions}>
        <button type="button" className={styles.filtersAction} onClick={onReset}>
          重置
        </button>
        <button
          type="button"
          className={styles.filtersAction}
          title="把当前调整值作为新漫画的默认值"
          onClick={onSetDefault}
        >
          设为默认
        </button>
        <button
          type="button"
          className={styles.filtersAction}
          aria-label="关闭图像调整"
          onClick={onClose}
        >
          ×
        </button>
      </div>
    </div>
  );
}
