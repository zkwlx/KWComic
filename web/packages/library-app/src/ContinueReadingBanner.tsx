// 「继续阅读」横幅（见 docs/05 LIB-17）：展示最近在读的 3 部，点击直接用阅读器续读。
// 数据来源：`library_continue_reading`（在读 + 最近打开倒序）。
import type { ComicRowDto } from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface ContinueReadingBannerProps {
  comics: readonly ComicRowDto[];
  onContinue: (comic: ComicRowDto) => void;
  onDismiss: () => void;
}

export function ContinueReadingBanner({
  comics,
  onContinue,
  onDismiss,
}: ContinueReadingBannerProps) {
  if (comics.length === 0) return null;
  return (
    <div className={styles.continueBanner} data-testid="continue-banner">
      <span className={styles.continueTitle}>继续阅读</span>
      {comics.map((comic) => (
        <button
          key={comic.id}
          type="button"
          className={styles.continueItem}
          onClick={() => onContinue(comic)}
        >
          {`${comic.series ? `${comic.series}${comic.number ? ` #${comic.number}` : ""}` : comic.fileName} · 第 ${comic.currentPage} 页`}
        </button>
      ))}
      <button
        type="button"
        className={styles.continueDismiss}
        aria-label="收起继续阅读"
        onClick={onDismiss}
      >
        ×
      </button>
    </div>
  );
}
