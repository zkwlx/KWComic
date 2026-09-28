// 悬停简要信息卡（见 docs/05 LIB-08：鼠标停留 600 ms 后出现）。
// 数据来源：`ComicRowDto`（标题/系列/页数/体积/添加时间/阅读状态）+ 按需拉取的标签。
import type { ComicRowDto } from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface ComicHoverCardProps {
  comic: ComicRowDto;
  labelNames: readonly string[];
  x: number;
  y: number;
}

/** 字节数 → 人读体积（悬停卡与信息面板共用口径）。 */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

/** UTC 秒 → `YYYY-MM-DD`（本地时区，与信息面板一致）。 */
export function formatAddedAt(addedAt: number): string {
  if (addedAt <= 0) return "—";
  const date = new Date(addedAt * 1000);
  const month = `${date.getMonth() + 1}`.padStart(2, "0");
  const day = `${date.getDate()}`.padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

export function ComicHoverCard({ comic, labelNames, x, y }: ComicHoverCardProps) {
  const title = comic.series
    ? `${comic.series}${comic.number ? ` #${comic.number}` : ""}`
    : comic.title || comic.fileName;
  const readState = comic.read
    ? "已读"
    : comic.currentPage > 1
      ? `读到第 ${comic.currentPage} 页`
      : "未读";

  return (
    <div className={styles.hoverCard} style={{ top: y + 12, left: x + 12 }} data-testid="hover-card">
      <div className={styles.hoverTitle}>{title}</div>
      <div className={styles.hoverMeta}>{comic.fileName}</div>
      <div className={styles.hoverMeta}>
        {`${comic.pageCount} 页 · ${formatBytes(comic.sizeBytes)} · 添加于 ${formatAddedAt(comic.addedAt)}`}
      </div>
      <div className={styles.hoverMeta}>
        {readState}
        {comic.rating > 0 ? ` · ★${comic.rating}` : ""}
        {comic.favorite ? " · ♥ 收藏" : ""}
      </div>
      {labelNames.length > 0 ? (
        <div className={styles.hoverMeta}>{`标签：${labelNames.join("、")}`}</div>
      ) : null}
    </div>
  );
}
