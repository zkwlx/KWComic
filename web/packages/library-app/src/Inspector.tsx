// 右侧信息面板（见 docs/05 LIB-14）：当前库、选中漫画/目录详情、封面管理、缺失记录、外观与第三方阅读器。
// 数据来源：`App` 持有的库信息、扫描结果、选中项与标签/列表归属。
import { useEffect, useState } from "react";

import { useI18n, type LanguageSetting } from "@comic-suite/ui";

import { comicTypeLabel } from "./library-view";
import { formatAddedAt, formatBytes } from "./ComicHoverCard";
import { ServerPanel } from "./ServerPanel";
import { validateThirdPartyTemplate } from "./thirdParty";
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
  /** 多选时的批量统计（LIB-14）。 */
  selectedComics: readonly ComicRowDto[];
  onRevealInFinder: (comicId: number) => void;
  /** 编辑信息（LIB-20 / M5-1：⌘E 的入口）。 */
  onEditMetadata: () => void;
  /** 背景图（LIB-37）：用当前选中封面作为窗口背景。 */
  background: {
    enabled: boolean;
    opacity: number;
    blur: number;
    autoDisabled: boolean;
  };
  onSetBackgroundEnabled: (enabled: boolean) => void;
  onSetBackgroundOpacity: (opacity: number) => void;
  onSetBackgroundBlur: (blur: number) => void;
  /** 第三方阅读器（LIB-34）：命令模板与保存结果。 */
  thirdParty: { command: string; message: string | null };
  onSaveThirdPartyCommand: (command: string) => void;
  /** 界面语言（INF-06）。 */
  languageSetting: LanguageSetting;
  onSetLanguageSetting: (setting: LanguageSetting) => void;
  /** 后台与托盘（LIB-35）。 */
  tray: { closeToTray: boolean; startHidden: boolean; scanPaused: boolean };
  onSetTraySetting: (key: "closeToTray" | "startHidden", value: boolean) => void;
  onSetScanPaused: (paused: boolean) => void;
  /** 服务器设置（M7-7）：绑定/端口/配对开关 + 手机访问二维码。 */
  server: {
    bind: string;
    port: number;
    pairingRequired: boolean;
    lanAddress: string;
    onSetBind: (bind: string) => void;
    onSetPort: (port: number) => void;
    onSetPairingRequired: (required: boolean) => void;
  };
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
  selectedComics,
  onRevealInFinder,
  onEditMetadata,
  background,
  onSetBackgroundEnabled,
  onSetBackgroundOpacity,
  onSetBackgroundBlur,
  thirdParty,
  onSaveThirdPartyCommand,
  languageSetting,
  onSetLanguageSetting,
  tray,
  onSetTraySetting,
  onSetScanPaused,
  server,
}: InspectorProps) {
  const { t } = useI18n();
  /** 命令模板的本地输入（保存前允许不合法，保存时给提示）。 */
  const [thirdPartyDraft, setThirdPartyDraft] = useState(thirdParty.command);
  useEffect(() => {
    setThirdPartyDraft(thirdParty.command);
  }, [thirdParty.command]);
  const thirdPartyError = validateThirdPartyTemplate(thirdPartyDraft);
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

      {selectedComics.length > 1 ? (
        <div className={styles.inspectorBlock} data-testid="multi-select-panel">
          <div className={styles.inspectorLabel}>已选 {selectedComics.length} 部</div>
          <div className={styles.inspectorValue}>
            {`总体积 ${formatBytes(
              selectedComics.reduce((sum, comic) => sum + comic.sizeBytes, 0),
            )} · 总页数 ${selectedComics.reduce((sum, comic) => sum + comic.pageCount, 0)}`}
          </div>
          <div className={styles.inspectorValue}>
            {`平均评分 ${(
              selectedComics.reduce((sum, comic) => sum + comic.rating, 0) / selectedComics.length
            ).toFixed(1)}`}
          </div>
          <div className={styles.inspectorValue}>
            {`类型：${Array.from(new Set(selectedComics.map((comic) => comicTypeLabel(comic.typeId)))).join("、")}`}
          </div>
        </div>
      ) : null}

      {activeComic && selectedComics.length <= 1 ? (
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
              ["类型", comicTypeLabel(activeComic.typeId)],
              ["体积", formatBytes(activeComic.sizeBytes)],
              ["添加时间", formatAddedAt(activeComic.addedAt)],
              [
                "阅读进度",
                activeComic.pageCount > 0
                  ? `${activeComic.currentPage}/${activeComic.pageCount}（${Math.round(
                      (activeComic.currentPage / activeComic.pageCount) * 100,
                    )}%）`
                  : "",
              ],
              ["路径", activeComic.path],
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
            <button
              type="button"
              className={styles.sidebarItem}
              onClick={() => {
                void navigator.clipboard?.writeText(activeComic.path).catch(() => undefined);
              }}
            >
              复制路径
            </button>
            <button
              type="button"
              className={styles.sidebarItem}
              onClick={() => onRevealInFinder(activeComic.id)}
            >
              在该目录中显示
            </button>
            <button
              type="button"
              className={styles.sidebarItem}
              data-testid="edit-metadata"
              onClick={onEditMetadata}
            >
              编辑信息…（⌘E）
            </button>
          </div>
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
      {/* 背景图（LIB-37）：模糊/不透明度可调；帧率不足时本次会话自动关闭 */}
      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>外观</div>
        <div className={styles.inspectorField}>
          <span className={styles.inspectorFieldLabel}>{t("common.language.label")}</span>
          <div className={styles.inspectorControlRow}>
          <select
            aria-label={t("common.language.label")}
            className={styles.sortSelect}
            value={languageSetting}
            onChange={(event) => onSetLanguageSetting(event.target.value as LanguageSetting)}
          >
            <option value="system">{t("common.language.system")}</option>
            <option value="zh-CN">{t("common.language.zh-CN")}</option>
            <option value="en">{t("common.language.en")}</option>
          </select>
          </div>
        </div>
        <div className={styles.inspectorField}>
          <label className={styles.inspectorControlRow}>
            <input
              type="checkbox"
              aria-label="背景图用当前封面"
              checked={background.enabled}
              onChange={(event) => onSetBackgroundEnabled(event.target.checked)}
            />
            <span>背景图用当前封面</span>
          </label>
        </div>
        <div className={styles.inspectorField}>
          <span
            className={styles.inspectorFieldLabel}
          >{`不透明度 ${Math.round(background.opacity * 100)}%`}</span>
          <div className={styles.inspectorControlRow}>
            <input
              type="range"
              aria-label="背景不透明度"
              min={5}
              max={80}
              value={Math.round(background.opacity * 100)}
              disabled={!background.enabled}
              onChange={(event) => onSetBackgroundOpacity(Number(event.target.value) / 100)}
            />
          </div>
        </div>
        <div className={styles.inspectorField}>
          <span
            className={styles.inspectorFieldLabel}
          >{`模糊 ${Math.round(background.blur)} px`}</span>
          <div className={styles.inspectorControlRow}>
            <input
              type="range"
              aria-label="背景模糊"
              min={0}
              max={40}
              value={Math.round(background.blur)}
              disabled={!background.enabled}
              onChange={(event) => onSetBackgroundBlur(Number(event.target.value))}
            />
          </div>
        </div>
        {background.autoDisabled ? (
          <div className={styles.inspectorValue} data-testid="background-auto-disabled">
            帧率不足，已在本次会话关闭背景
          </div>
        ) : null}
      </div>
      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>应用</div>
        <div className={styles.inspectorValue} data-testid="app-name">
          {info?.name ?? "加载中…"}
        </div>
      </div>
      {/* 后台与托盘（LIB-35）：两个开关写设置，暂停开关与托盘菜单共用同一状态 */}
      <div className={styles.inspectorBlock} data-testid="tray-settings">
        <div className={styles.inspectorLabel}>{t("library.background.section")}</div>
        <label className={styles.inspectorValue}>
          <input
            type="checkbox"
            aria-label={t("library.background.close_to_tray")}
            checked={tray.closeToTray}
            onChange={(event) => onSetTraySetting("closeToTray", event.target.checked)}
          />
          <span> {t("library.background.close_to_tray")}</span>
        </label>
        <label className={styles.inspectorValue}>
          <input
            type="checkbox"
            aria-label={t("library.background.start_hidden")}
            checked={tray.startHidden}
            onChange={(event) => onSetTraySetting("startHidden", event.target.checked)}
          />
          <span> {t("library.background.start_hidden")}</span>
        </label>
        <label className={styles.inspectorValue}>
          <input
            type="checkbox"
            aria-label={t("library.background.pause_updates")}
            checked={tray.scanPaused}
            onChange={(event) => onSetScanPaused(event.target.checked)}
          />
          <span> {t("library.background.pause_updates")}</span>
        </label>
        {tray.scanPaused ? (
          <div className={styles.inspectorValue} data-testid="scan-paused-hint">
            {t("library.background.paused_hint")}
          </div>
        ) : null}
      </div>
      {/* 第三方阅读器（LIB-34）：模板里有 {comic_file_path} 才会出现在右键菜单 */}
      <ServerPanel
        bind={server.bind}
        port={server.port}
        pairingRequired={server.pairingRequired}
        lanAddress={server.lanAddress}
        onSetBind={server.onSetBind}
        onSetPort={server.onSetPort}
        onSetPairingRequired={server.onSetPairingRequired}
      />
      <div className={styles.inspectorBlock}>
        <div className={styles.inspectorLabel}>第三方阅读器</div>
        <input
          aria-label="第三方阅读器命令模板"
          className={styles.inspectorInput}
          placeholder={`/Applications/Panels.app/Contents/MacOS/Panels "${"{comic_file_path}"}"`}
          value={thirdPartyDraft}
          onChange={(event) => setThirdPartyDraft(event.target.value)}
        />
        <div className={styles.inspectorValue}>
          占位符：{`{comic_file_path}`} / {`{page}`} / {`{library_root}`}
        </div>
        <button
          type="button"
          className={styles.sidebarItem}
          data-testid="save-third-party"
          disabled={thirdPartyError !== null && thirdPartyDraft.trim() !== ""}
          onClick={() => onSaveThirdPartyCommand(thirdPartyDraft)}
        >
          保存命令模板
        </button>
        {thirdPartyDraft.trim() !== "" && thirdPartyError !== null ? (
          <div className={styles.inspectorValue} data-testid="third-party-error">
            {thirdPartyError}
          </div>
        ) : null}
        {thirdParty.message !== null ? (
          <div className={styles.inspectorValue} data-testid="third-party-message">
            {thirdParty.message}
          </div>
        ) : null}
      </div>
    </>
  );
}
