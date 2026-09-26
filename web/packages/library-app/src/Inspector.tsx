// 右侧信息面板（见 docs/05 LIB-14）：当前库、选中漫画/目录详情、封面管理、缺失记录。
// 数据来源：`App` 持有的库信息、扫描结果、选中项与标签/列表归属。
import type {
  AppInfo,
  ComicRowDto,
  ComicTaxonomyDto,
  FolderNodeDto,
  LabelDto,
  LibraryInfoDto,
  ReadingListDto,
  ScanSummaryDto,
} from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface InspectorProps {
  info: AppInfo | null;
  library: LibraryInfoDto | null;
  scanSummary: ScanSummaryDto | null;
  activeComic: ComicRowDto | null;
  activeFolder: FolderNodeDto | null;
  activeTaxonomy: ComicTaxonomyDto | null;
  labels: readonly LabelDto[];
  lists: readonly ReadingListDto[];
  missingCount: number;
  onSetCoverPage: (comicId: number, page: number) => void;
  onSetCustomCover: (comicId: number) => void;
  onResetCover: (comicId: number) => void;
  onPurgeMissing: () => void;
  cacheStats: { files: number; bytes: number } | null;
  onClearCache: () => void;
}

export function Inspector({
  info,
  library,
  scanSummary,
  activeComic,
  activeFolder,
  activeTaxonomy,
  labels,
  lists,
  missingCount,
  onSetCoverPage,
  onSetCustomCover,
  onResetCover,
  onPurgeMissing,
  cacheStats,
  onClearCache,
}: InspectorProps) {
  const labelNames = labels
    .filter((label) => activeTaxonomy?.labelIds.includes(label.id))
    .map((label) => label.name);
  const listNames = lists
    .filter((list) => activeTaxonomy?.listIds.includes(list.id))
    .map((list) => list.name);

  return (
    <>
      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>当前库</div>
        <div className={styles.inspectorValue} data-testid="library-name">
          {library?.name ?? "未创建"}
        </div>
      </div>
      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>路径</div>
        <div className={styles.inspectorValue}>{library?.rootPath ?? "—"}</div>
      </div>
      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>漫画 / 目录</div>
        <div className={styles.inspectorValue}>
          {library ? `${library.comicCount} / ${library.folderCount}` : "—"}
        </div>
      </div>
      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>最近一次扫描</div>
        <div className={styles.inspectorValue}>
          {scanSummary
            ? `新增 ${scanSummary.added} · 更新 ${scanSummary.updated} · 跳过 ${scanSummary.skipped} · 失败 ${scanSummary.failed}${
                scanSummary.missing > 0 ? ` · 缺失 ${scanSummary.missing}` : ""
              }`
            : "—"}
        </div>
      </div>

      {activeFolder ? (
        <div className={styles.inspectorBlock}>
          <div className={styles.inspectorLabel}>选中目录</div>
          <div className={styles.inspectorValue} data-testid="active-folder">
            {activeFolder.path}
          </div>
          <div className={styles.inspectorValue}>
            {`${activeFolder.totalComicCount} 部漫画 · ${activeFolder.folderCount} 个子目录`}
          </div>
        </div>
      ) : null}

      {activeComic ? (
        <>
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>选中漫画</div>
            <div className={styles.inspectorValue} data-testid="active-comic">
              {activeComic.series
                ? `${activeComic.series}${activeComic.number ? ` #${activeComic.number}` : ""}`
                : activeComic.fileName}
            </div>
          </div>
          {(
            [
              ["标题", activeComic.title],
              ["文件名", activeComic.fileName],
              ["作者", activeComic.writer],
              ["出版社", activeComic.publisher],
              ["年份", activeComic.year ? String(activeComic.year) : ""],
              ["页数", `${activeComic.pageCount}`],
              ["封面页", `第 ${activeComic.coverPage} 页`],
              [
                "阅读状态",
                activeComic.read
                  ? "已读"
                  : activeComic.currentPage > 1
                    ? `读到第 ${activeComic.currentPage} 页`
                    : "未读",
              ],
              ["评分", activeComic.rating > 0 ? `${activeComic.rating} 星` : "未评分"],
              ["收藏", activeTaxonomy?.favorite ? "已收藏" : ""],
              ["标签", labelNames.join("、")],
              ["阅读列表", listNames.join("、")],
            ] as const
          ).map(([label, value]) =>
            value ? (
              <div key={label} className={styles.inspectorBlock}>
                <div className={styles.inspectorLabel}>{label}</div>
                <div className={styles.inspectorValue}>{value}</div>
              </div>
            ) : null,
          )}
          <div className={styles.inspectorBlock}>
            <div className={styles.inspectorLabel}>封面</div>
            <button
              type="button"
              className={styles.sidebarItem}
              onClick={() => {
                const input = window.prompt("设为第几页？", String(activeComic.coverPage));
                const page = Number(input);
                if (!page || page < 1) return;
                onSetCoverPage(activeComic.id, page);
              }}
            >
              设为封面页…
            </button>
            <button
              type="button"
              className={styles.sidebarItem}
              onClick={() => onSetCustomCover(activeComic.id)}
            >
              自定义封面…
            </button>
            <button
              type="button"
              className={styles.sidebarItem}
              onClick={() => onResetCover(activeComic.id)}
            >
              重置封面
            </button>
          </div>
        </>
      ) : null}

      {missingCount > 0 ? (
        <div className={styles.inspectorBlock}>
          <div className={styles.inspectorLabel}>缺失记录</div>
          <div className={styles.inspectorValue}>{`${missingCount} 条`}</div>
          <button type="button" className={styles.sidebarItem} onClick={onPurgeMissing}>
            清理缺失记录
          </button>
        </div>
      ) : null}

      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>封面缓存</div>
        <div className={styles.inspectorValue} data-testid="cache-stats">
          {cacheStats
            ? `${cacheStats.files} 个文件 · ${(cacheStats.bytes / 1024 / 1024).toFixed(1)} MB`
            : "—"}
        </div>
        <button type="button" className={styles.sidebarItem} onClick={onClearCache}>
          清理封面缓存
        </button>
      </div>
      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>应用</div>
        <div className={styles.inspectorValue} data-testid="app-name">
          {info?.name ?? "加载中…"}
        </div>
      </div>
    </>
  );
}
