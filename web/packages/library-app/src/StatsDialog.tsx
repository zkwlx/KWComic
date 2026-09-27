// 统计面板（见 docs/05 LIB-43）：总量、分布与最近 30 天阅读量。
//
// 数据来源：`ipc.stats()`（后端 SQL 聚合，大库自动采样并标记）。
// 消费方：`App` 的工具栏「统计」。
import { useEffect, useState } from "react";

import { describeError, type IpcClient, type LibraryStatsDto, type StatsBucketDto } from "@comic-suite/ipc";
import { useI18n } from "@comic-suite/ui";

import styles from "./library.module.css";

export interface StatsDialogProps {
  ipc: IpcClient;
  onClose: () => void;
}

function formatBytes(bytes: number): string {
  const mib = 1024 * 1024;
  if (bytes >= mib) return `${(bytes / mib).toFixed(1)} MB`;
  const kib = 1024;
  if (bytes >= kib) return `${Math.round(bytes / kib)} KB`;
  return `${bytes} B`;
}

/** 横向条形：宽度按该维度最大值归一（空数据不画条）。 */
function BucketRows({ buckets }: { buckets: readonly StatsBucketDto[] }) {
  const { t } = useI18n();
  const max = buckets.reduce((peak, bucket) => Math.max(peak, bucket.count), 0);
  if (buckets.length === 0) {
    return <p className={styles.dialogHint}>{t("library.stats.no_data")}</p>;
  }
  return (
    <div className={styles.statsRows}>
      {buckets.map((bucket) => (
        <div key={bucket.label} className={styles.statsRow} data-testid="stats-bucket">
          <span className={styles.organizeCurrent}>{bucket.label}</span>
          <span className={styles.statsBar} aria-hidden="true">
            <span
              className={styles.statsBarFill}
              style={{ width: `${max === 0 ? 0 : Math.round((bucket.count / max) * 100)}%` }}
            />
          </span>
          <span className={styles.dialogHint}>{bucket.count}</span>
        </div>
      ))}
    </div>
  );
}

export function StatsDialog({ ipc, onClose }: StatsDialogProps) {
  const { t } = useI18n();
  const [stats, setStats] = useState<LibraryStatsDto | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const next = await ipc.stats();
        if (!cancelled) setStats(next);
      } catch (cause) {
        if (!cancelled) setError(describeError(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc]);

  return (
    <div className={styles.dialogBackdrop} data-testid="stats-dialog">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          <strong>{t("library.stats.title")}</strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            {t("common.action.close")}
          </button>
        </div>

        {stats === null ? <p className={styles.dialogHint}>{t("library.stats.loading")}</p> : null}
        {stats ? (
          <>
            <p className={styles.dialogHint} data-testid="stats-totals">
              {t("library.stats.totals", {
                comics: stats.comics,
                folders: stats.folders,
                size: formatBytes(stats.sizeBytes),
                pages: stats.pages,
              })}
            </p>
            <p className={styles.dialogHint} data-testid="stats-reading">
              {t("library.stats.reading", {
                read: stats.read,
                inProgress: stats.inProgress,
                unread: stats.unread,
                favorite: stats.favorite,
              })}
            </p>
            {stats.sampled ? (
              <p className={styles.searchError} data-testid="stats-sampled">
                {t("library.stats.sampled", { step: stats.sampleStep })}
              </p>
            ) : null}

            <div className={styles.dialogSectionTitle}>{t("library.stats.by_type")}</div>
            <BucketRows buckets={stats.byType} />
            <div className={styles.dialogSectionTitle}>{t("library.stats.by_publisher")}</div>
            <BucketRows buckets={stats.byPublisher} />
            <div className={styles.dialogSectionTitle}>{t("library.stats.by_decade")}</div>
            <BucketRows buckets={stats.byDecade} />
            <div className={styles.dialogSectionTitle}>{t("library.stats.by_rating")}</div>
            <BucketRows buckets={stats.byRating} />
            <div className={styles.dialogSectionTitle}>{t("library.stats.recent_days")}</div>
            <BucketRows buckets={stats.recentDays.filter((bucket) => bucket.count > 0)} />
            <div className={styles.dialogSectionTitle}>{t("library.stats.largest")}</div>
            <div className={styles.organizeTable} data-testid="stats-largest">
              {stats.largest.map((comic) => (
                <div key={comic.comicId} className={styles.backupRow}>
                  <span className={styles.dialogHint}>{formatBytes(comic.sizeBytes)}</span>
                  <span className={styles.organizeCurrent}>{comic.fileName}</span>
                  <span className={styles.dialogHint}>
                    {comic.pageCount === undefined
                      ? t("library.stats.pages_unknown")
                      : t("library.stats.pages", { count: comic.pageCount })}
                  </span>
                </div>
              ))}
            </div>
          </>
        ) : null}

        {error ? (
          <p className={styles.searchError} data-testid="stats-error">
            {error}
          </p>
        ) : null}
      </div>
    </div>
  );
}
