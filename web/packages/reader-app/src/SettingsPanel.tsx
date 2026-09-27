// 阅读器设置面板（见 docs/06 R12 / READ-19 渲染设置）。
//
// 数据来源：`settings_get` / `settings_set`（Rust 侧 AppSettings 校验并持久化）。
// 消费方：`App`（⌘, 打开）；改动立即生效，缩放算法切换会清空交付缓存。
import { useCallback, useEffect, useState } from "react";

import {
  describeError,
  type IpcClient,
  type ReaderPageCacheStatsDto,
  type SettingKey,
  type SettingValue,
} from "@comic-suite/ipc";
import { useI18n } from "@comic-suite/ui";

import styles from "./reader.module.css";
import type { ScalingAlgorithmKey, ThemeMode } from "./reader-view";

export interface ReaderSettingsValues {
  themeMode: ThemeMode;
  backgroundColor: string;
  prefetchPages: number;
  memoryBudgetMb: number;
  /** 磁盘交付缓存上限（MB，0 = 关闭；READ-31）。 */
  pageCacheMb: number;
  imageFiltersDefault: string;
  imageScaling: ScalingAlgorithmKey;
  imageVsync: boolean;
  lowPerformanceMode: boolean;
  continuousMode: "normal" | "webtoon";
  thumbnailFlowSoftware: boolean;
  thumbnailFlowPreset: "stripe" | "overlapped";
  /** M8-3：内置后端失败时退到系统 7z/unrar。 */
  externalArchiveFallback: boolean;
}

export interface SettingsPanelProps {
  ipc: IpcClient;
  values: ReaderSettingsValues;
  onChange: (key: SettingKey, value: SettingValue) => void;
  /** 打开快捷键编辑器（⌘⌥,）。 */
  onOpenShortcuts: () => void;
  onClose: () => void;
  onStatus: (message: string) => void;
}

const SCALING_OPTIONS: readonly { value: ScalingAlgorithmKey; label: string }[] = [
  { value: "nearest", label: "Nearest（最快，画质最差）" },
  { value: "bilinear", label: "Bilinear" },
  { value: "lanczos3", label: "Lanczos3（默认，最佳）" },
];

/** 字节数 → 「12.3 MB」这样的展示串（设置面板只用到 MB/KB 两档）。 */
function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

export function SettingsPanel({
  ipc,
  values,
  onChange,
  onOpenShortcuts,
  onClose,
  onStatus,
}: SettingsPanelProps) {
  const { t } = useI18n();
  const [error, setError] = useState<string | null>(null);
  const [pageCache, setPageCache] = useState<ReaderPageCacheStatsDto | null>(null);

  // 打开面板时读一次磁盘缓存占用；改动大小/清空后再刷新
  useEffect(() => {
    let cancelled = false;
    void ipc
      .pageCacheStats()
      .then((stats) => {
        if (!cancelled) setPageCache(stats);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [ipc]);

  /** 改磁盘缓存上限：走专用命令（会把新预算应用到正在运行的缓存上并落盘）。 */
  const applyPageCacheMb = useCallback(
    (mb: number) => {
      onChange("pageCacheMb", mb);
      void ipc
        .setPageCacheMb(mb)
        .then((stats) => {
          setPageCache(stats);
          onStatus(
            mb === 0
              ? t("reader.settings.page_cache_status_off")
              : t("reader.settings.page_cache_status_set", { mb }),
          );
        })
        .catch((cause) => setError(describeError(cause)));
    },
    [ipc, onChange, onStatus, t],
  );

  const clearPageCache = useCallback(() => {
    void ipc
      .clearPageCache()
      .then((freed) => {
        onStatus(t("reader.settings.page_cache_status_cleared", { size: formatBytes(freed) }));
        return ipc.pageCacheStats();
      })
      .then(setPageCache)
      .catch((cause) => setError(describeError(cause)));
  }, [ipc, onStatus, t]);

  /** 写入一个设置：失败提示并保留原值（READ-19 的边界：坏值不生效）。 */
  const write = useCallback(
    (key: SettingKey, value: SettingValue, message: string) => {
      onChange(key, value);
      void ipc
        .settingsSet(key, value)
        .then(() => {
          setError(null);
          onStatus(message);
        })
        .catch((cause) => setError(describeError(cause)));
    },
    [ipc, onChange, onStatus],
  );

  return (
    <div className={styles.exportOverlay} data-testid="settings-panel">
      <div className={styles.exportPanel}>
        <div className={styles.exportTitle}>选项</div>

        <div className={styles.settingsGroup} data-testid="settings-group-显示">
          <div className={styles.settingsGroupTitle}>显示</div>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>主题</span>
            <select
              aria-label="主题"
              value={values.themeMode}
              onChange={(event) =>
                write("themeMode", event.target.value, `主题：${event.target.value}`)
              }
            >
              <option value="system">跟随系统</option>
              <option value="light">浅色</option>
              <option value="dark">深色</option>
              <option value="paper">纸张</option>
            </select>
          </label>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>阅读区背景</span>
            <input
              aria-label="阅读区背景"
              type="color"
              value={values.backgroundColor}
              onChange={(event) => write("backgroundColor", event.target.value, "已更新背景色")}
            />
          </label>
        </div>

        <div className={styles.settingsGroup} data-testid="settings-group-图像">
          <div className={styles.settingsGroupTitle}>图像</div>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>缩放算法</span>
            <select
              aria-label="缩放算法"
              value={values.imageScaling}
              onChange={(event) =>
                write(
                  "imageScaling",
                  event.target.value,
                  `缩放算法：${event.target.value}（已清空交付缓存）`,
                )
              }
            >
              {SCALING_OPTIONS.map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </select>
          </label>
          <label className={styles.exportRow}>
            <input
              type="checkbox"
              aria-label="低性能模式"
              checked={values.lowPerformanceMode}
              onChange={(event) =>
                write(
                  "lowPerformanceMode",
                  event.target.checked,
                  event.target.checked
                    ? "低性能模式：交付分辨率 -30%、关闭动画、自动滚动禁用"
                    : "已退出低性能模式",
                )
              }
            />
            <span>低性能模式（降低交付分辨率 30%、关闭动画）</span>
          </label>
          <label className={styles.exportRow}>
            <input
              type="checkbox"
              aria-label={t("reader.settings.external_fallback_label")}
              checked={values.externalArchiveFallback}
              onChange={(event) =>
                write(
                  "externalArchiveFallback",
                  event.target.checked,
                  event.target.checked
                    ? t("reader.settings.external_fallback_on")
                    : t("reader.settings.external_fallback_off"),
                )
              }
            />
            <span>{t("reader.settings.external_fallback")}</span>
          </label>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>默认图像调整</span>
            <input
              aria-label="默认图像调整"
              value={values.imageFiltersDefault}
              placeholder="如 b-10c0g20（留空 = 不调整）"
              onChange={(event) => write("imageFiltersDefault", event.target.value, "已保存默认调整")}
            />
          </label>
        </div>

        <div className={styles.settingsGroup} data-testid="settings-group-性能">
          <div className={styles.settingsGroupTitle}>性能</div>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>预取页数</span>
            <input
              aria-label="预取页数"
              type="range"
              min={0}
              max={8}
              value={values.prefetchPages}
              onChange={(event) =>
                write("prefetchPages", Number(event.target.value), "已更新预取页数")
              }
            />
            <span className={styles.exportValue}>{values.prefetchPages}</span>
          </label>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>内存预算</span>
            <input
              aria-label="内存预算"
              type="range"
              min={128}
              max={4096}
              step={64}
              value={values.memoryBudgetMb}
              onChange={(event) =>
                write("memoryBudgetMb", Number(event.target.value), "已更新内存预算（重启后完全生效）")
              }
            />
            <span className={styles.exportValue}>{`${values.memoryBudgetMb} MB`}</span>
          </label>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>{t("reader.settings.page_cache_label")}</span>
            <input
              aria-label={t("reader.settings.page_cache_aria")}
              type="range"
              min={0}
              max={8192}
              step={256}
              value={values.pageCacheMb}
              onChange={(event) => applyPageCacheMb(Number(event.target.value))}
            />
            <span className={styles.exportValue}>
              {values.pageCacheMb === 0
                ? t("reader.settings.page_cache_off")
                : `${values.pageCacheMb} MB`}
            </span>
          </label>
          <div className={styles.exportRow} data-testid="page-cache-usage">
            <span className={styles.exportLabel}>{t("reader.settings.page_cache_used")}</span>
            <span className={styles.dialogHint}>
              {pageCache
                ? t("reader.settings.page_cache_usage", {
                    used: formatBytes(pageCache.bytes),
                    capacity: formatBytes(pageCache.capacityBytes),
                    entries: pageCache.entries,
                  })
                : t("reader.settings.page_cache_loading")}
            </span>
            <button
              type="button"
              className={styles.secondaryAction}
              data-testid="page-cache-clear"
              onClick={clearPageCache}
            >
              {t("reader.settings.page_cache_clear")}
            </button>
          </div>
          <p className={styles.dialogHint}>{t("reader.settings.page_cache_hint")}</p>
          <label className={styles.exportRow}>
            <input
              type="checkbox"
              aria-label="合成层滚动"
              checked={values.imageVsync}
              onChange={(event) =>
                write(
                  "imageVsync",
                  event.target.checked,
                  event.target.checked ? "连续滚动改用合成层" : "连续滚动改为重绘",
                )
              }
            />
            <span>连续滚动使用合成层（VSync）</span>
          </label>
        </div>

        <div className={styles.settingsGroup} data-testid="settings-group-阅读">
          <div className={styles.settingsGroupTitle}>阅读</div>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>连续滚动</span>
            <select
              aria-label="连续滚动模式"
              value={values.continuousMode}
              onChange={(event) =>
                write(
                  "continuousMode",
                  event.target.value,
                  event.target.value === "webtoon" ? "条漫模式" : "普通连续滚动",
                )
              }
            >
              <option value="normal">普通（页间距）</option>
              <option value="webtoon">条漫（无间距 + 长图切片）</option>
            </select>
          </label>
          <label className={styles.exportRow}>
            <span className={styles.exportLabel}>缩略图流</span>
            <select
              aria-label="缩略图流预设"
              value={values.thumbnailFlowPreset}
              onChange={(event) =>
                write("thumbnailFlowPreset", event.target.value, "已更新缩略图流预设")
              }
            >
              <option value="stripe">条纹</option>
              <option value="overlapped">叠层</option>
            </select>
          </label>
          <label className={styles.exportRow}>
            <input
              type="checkbox"
              aria-label="缩略图流软件渲染"
              checked={values.thumbnailFlowSoftware}
              onChange={(event) =>
                write("thumbnailFlowSoftware", event.target.checked, "已更新缩略图流渲染方式")
              }
            />
            <span>缩略图流使用软件渲染（低性能设备）</span>
          </label>
        </div>

        <div className={styles.settingsGroup}>
          <div className={styles.settingsGroupTitle}>快捷键</div>
          <div className={styles.exportActions}>
            <button type="button" className={styles.exportAction} onClick={onOpenShortcuts}>
              快捷键设置…（⌘⌥,）
            </button>
          </div>
        </div>

        {error ? (
          <p className={styles.exportError} data-testid="settings-error">
            {error}
          </p>
        ) : null}
        <div className={styles.exportActions}>
          <button type="button" className={styles.exportAction} onClick={onClose}>
            关闭
          </button>
        </div>
      </div>
    </div>
  );
}
