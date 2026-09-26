// 多选批量操作条（见 docs/05 LIB-08/LIB-15/LIB-16/LIB-18）。
// 数据来源：`App` 的选中集合；动作全部回给父组件执行。
import type { LabelDto, ReadingListDto } from "@comic-suite/ipc";

import { COMIC_TYPES } from "./library-view";

import styles from "./library.module.css";

export interface BatchBarProps {
  selectedCount: number;
  labels: readonly LabelDto[];
  lists: readonly ReadingListDto[];
  /** 当前视图是阅读列表时提供“移出列表”。 */
  onRemoveFromList?: () => void;
  onMarkRead: (read: boolean) => void;
  onAssignLabel: (labelId: number) => void;
  onAssignList: (listId: number) => void;
  onAssignType: (typeId: number) => void;
  onRateSelected: (rating: number) => void;
  onDelete: () => void;
  onClear: () => void;
}

export function BatchBar({
  selectedCount,
  labels,
  lists,
  onRemoveFromList,
  onMarkRead,
  onAssignLabel,
  onAssignList,
  onAssignType,
  onRateSelected,
  onDelete,
  onClear,
}: BatchBarProps) {
  return (
    <div className={styles.scanningBar} data-testid="batch-bar">
      {`已选 ${selectedCount} 部：`}
      <button type="button" className={styles.secondaryAction} onClick={() => onMarkRead(true)}>
        标记已读
      </button>
      <button type="button" className={styles.secondaryAction} onClick={() => onMarkRead(false)}>
        标记未读
      </button>
      <select
        aria-label="批量打标签"
        defaultValue=""
        onChange={(event) => {
          const labelId = Number(event.target.value);
          if (!labelId) return;
          onAssignLabel(labelId);
          event.target.value = "";
        }}
      >
        <option value="">加入标签…</option>
        {labels.map((label) => (
          <option key={label.id} value={label.id}>
            {label.name}
          </option>
        ))}
      </select>
      <select
        aria-label="批量加入列表"
        defaultValue=""
        onChange={(event) => {
          const listId = Number(event.target.value);
          if (!listId) return;
          onAssignList(listId);
          event.target.value = "";
        }}
      >
        <option value="">加入列表…</option>
        {lists.map((list) => (
          <option key={list.id} value={list.id}>
            {list.name}
          </option>
        ))}
      </select>
      <select
        aria-label="批量设类型"
        defaultValue=""
        onChange={(event) => {
          const value = event.target.value;
          if (value === "") return;
          onAssignType(Number(value));
          event.target.value = "";
        }}
      >
        <option value="">设类型…</option>
        {COMIC_TYPES.map((type) => (
          <option key={type.id} value={type.id}>
            {type.label}
          </option>
        ))}
      </select>
      <select
        aria-label="批量评分"
        defaultValue=""
        onChange={(event) => {
          const value = event.target.value;
          if (value === "") return;
          onRateSelected(Number(value));
          event.target.value = "";
        }}
      >
        <option value="">设评分…</option>
        {[0, 0.5, 1, 1.5, 2, 2.5, 3, 3.5, 4, 4.5, 5].map((rating) => (
          <option key={rating} value={rating}>
            {rating === 0 ? "清除评分" : `${rating} 星`}
          </option>
        ))}
      </select>
      {onRemoveFromList ? (
        <button type="button" className={styles.secondaryAction} onClick={onRemoveFromList}>
          从列表移除
        </button>
      ) : null}
      <button type="button" className={styles.secondaryAction} onClick={onDelete}>
        移入废纸篓…
      </button>
      <button type="button" className={styles.secondaryAction} onClick={onClear}>
        清除选择
      </button>
    </div>
  );
}
