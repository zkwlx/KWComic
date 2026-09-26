// 阅读列表详情头（见 docs/05 LIB-16）：名称、数量、重命名/删除、拖拽排序提示。
import type { ReadingListDto } from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface ReadingListHeaderProps {
  list: ReadingListDto;
  visibleCount: number;
  onRename: () => void;
  onDelete: () => void;
}

export function ReadingListHeader({ list, visibleCount, onRename, onDelete }: ReadingListHeaderProps) {
  return (
    <div className={styles.listHeader} data-testid="list-header">
      <div>
        <div className={styles.listHeaderTitle} data-testid="list-header-name">
          {list.name}
        </div>
        <div className={styles.sidebarCount}>
          {`${visibleCount} 部漫画 · 拖拽封面可调整顺序`}
        </div>
      </div>
      <div>
        <button type="button" className={styles.secondaryAction} onClick={onRename}>
          重命名
        </button>
        <button type="button" className={styles.secondaryAction} onClick={onDelete}>
          删除列表
        </button>
      </div>
    </div>
  );
}
