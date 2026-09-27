// 书库应用外壳：装配工具栏 / 侧栏 / 网格 / 信息面板。
// 数据流：`useLibraryData`（状态与加载）→ `useLibraryCommands`（动作）→ 本文件只做渲染。
import { useCallback, useEffect, useState } from "react";

import {
  createIpcClient,
  createMockClient,
  describeError,
  shouldUseMock,
  subscribe,
  type IpcClient,
  type YdbPreviewDto,
} from "@comic-suite/ipc";
import type { LibrarySortKey } from "@comic-suite/ipc";
import {
  AppShell,
  I18nProvider,
  ToolbarButton,
  ToolbarGroup,
  ToolbarLabel,
  useI18n,
} from "@comic-suite/ui";

import { BatchBar } from "./BatchBar";
import { AssignNumbersDialog } from "./AssignNumbersDialog";
import { ComicHoverCard } from "./ComicHoverCard";
import { DuplicatesDialog } from "./DuplicatesDialog";
import { DamagedLibraryDialog } from "./DamagedLibraryDialog";
import { MaintenanceDialog } from "./MaintenanceDialog";
import { CoverBackground } from "./CoverBackground";
import { useCoverBackground } from "./useCoverBackground";
import { StatsDialog } from "./StatsDialog";
import { YdbImportDialog } from "./YdbImportDialog";
import { ComicContextMenu } from "./ComicContextMenu";
import { ComicGrid } from "./ComicGrid";
import { ContinueReadingBanner } from "./ContinueReadingBanner";
import { Inspector } from "./Inspector";
import { ReadingListHeader } from "./ReadingListHeader";
import { SearchBar } from "./SearchBar";
import { SearchHelpDialog } from "./SearchHelpDialog";
import { ComicVineDialog } from "./ComicVineDialog";
import { MetadataEditor } from "./MetadataEditor";
import { OrganizeDialog } from "./OrganizeDialog";
import { Sidebar } from "./Sidebar";
import { startPerfProbe } from "./perf-probe";
import { distinctFolderCount } from "./library-view";
import { useLibraryCommands } from "./useLibraryCommands";
import { useLibraryData } from "./useLibraryData";
import { useAppI18n } from "./useAppI18n";
import type { LanguageSetting } from "@comic-suite/ui";
import styles from "./library.module.css";

export function createDefaultClient(): IpcClient {
  if (!shouldUseMock()) return createIpcClient();
  // 浏览器开发模式下可用 VITE_MOCK_COMICS / VITE_MOCK_FOLDERS 造合成大库做性能采样
  const comics = Number(import.meta.env.VITE_MOCK_COMICS ?? 0);
  const folders = Number(import.meta.env.VITE_MOCK_FOLDERS ?? 0);
  return createMockClient({
    appName: "Comic Library (mock)",
    libraryComicCount: Number.isFinite(comics) ? comics : 0,
    libraryFolderCount: Number.isFinite(folders) ? folders : 0,
  });
}

export interface AppProps {
  client?: IpcClient;
}

/**
 * 推断本机局域网地址（M7-7：二维码要给手机扫，`127.0.0.1` 扫了没用）。
 * WebView 没有网卡信息接口，这里用 WebRTC 的 ICE 候选取一个私网地址；
 * 拿不到时回落到 `127.0.0.1`（只需要本机浏览器访问时也够用）。
 */
export function guessLanAddress(): string {
  const RTC = (window as unknown as { RTCPeerConnection?: typeof RTCPeerConnection })
    .RTCPeerConnection;
  if (RTC === undefined) return "127.0.0.1";
  // 同步取不到：先给回环，异步结果通过自定义事件回填（见 ServerPanel 的兜底）
  return privateAddressCache ?? "127.0.0.1";
}

let privateAddressCache: string | null = null;
if (typeof window !== "undefined" && "RTCPeerConnection" in window) {
  try {
    const connection = new RTCPeerConnection({ iceServers: [] });
    connection.createDataChannel("probe");
    connection.onicecandidate = (event) => {
      const candidate = event.candidate?.candidate ?? "";
      const match = /([0-9]{1,3}(?:\.[0-9]{1,3}){3})/.exec(candidate);
      if (match?.[1] !== undefined && /^(10\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[01])\.)/.test(match[1])) {
        privateAddressCache = match[1];
      }
    };
    void connection.createOffer().then((offer) => connection.setLocalDescription(offer));
  } catch {
    // 取不到就用回环
  }
}

/** 书库应用入口：装 i18n（语言来自设置）后交给 `LibraryApp`。 */
export function App({ client }: AppProps) {
  const [ipc] = useState(() => client ?? createDefaultClient());
  const { i18n, languageSetting, setLanguageSetting } = useAppI18n(ipc);
  return (
    <I18nProvider i18n={i18n}>
      <LibraryApp
        ipc={ipc}
        languageSetting={languageSetting}
        onSetLanguageSetting={setLanguageSetting}
      />
    </I18nProvider>
  );
}

/** 书库应用主体：建库 → 扫描 → 网格（见 docs/05 L1/L2/L7）。 */
function LibraryApp({
  ipc,
  languageSetting,
  onSetLanguageSetting,
}: {
  ipc: IpcClient;
  languageSetting: LanguageSetting;
  onSetLanguageSetting: (setting: LanguageSetting) => void;
}) {
  const { t } = useI18n();
  const data = useLibraryData(ipc);
  const commands = useLibraryCommands(data);
  const [hover, setHover] = useState<{
    comicId: number;
    x: number;
    y: number;
    labelNames: string[];
  } | null>(null);
  /** 继续阅读横幅是否已被用户收起（LIB-17）。 */
  const [continueDismissed, setContinueDismissed] = useState(false);
  /** 目录右键菜单（LIB-09）。 */
  const [folderMenu, setFolderMenu] = useState<{
    folderId: number;
    x: number;
    y: number;
  } | null>(null);
  /** 一次性提示（元数据保存等操作的反馈，LIB-20）。 */
  const [notice, setNotice] = useState<string | null>(null);
  /** 重复项检测对话框（LIB-29）。 */
  const [duplicatesOpen, setDuplicatesOpen] = useState(false);
  /** 库维护对话框（LIB-30）。 */
  const [maintenanceOpen, setMaintenanceOpen] = useState(false);
  /** 统计对话框（LIB-43）。 */
  const [statsOpen, setStatsOpen] = useState(false);
  /** 导入漫画信息包对话框（LIB-31）：null = 关闭。 */
  const [ydbImport, setYdbImport] = useState<{
    path: string;
    preview: YdbPreviewDto;
  } | null>(null);
  /** 背景图（LIB-37）：用当前选中漫画的封面。 */
  const backgroundComic =
    data.comics.find((comic) => comic.id === data.activeComicId) ??
    data.comics.find((comic) => data.selected.includes(comic.id)) ??
    null;
  const background = useCoverBackground(ipc, backgroundComic, () =>
    setNotice("帧率不足，已在本次会话关闭背景图（设置保持不变）"),
  );
  /** 第三方阅读器命令模板（LIB-34）：非空时右键菜单才出现入口。 */
  const [thirdParty, setThirdParty] = useState<{ command: string; message: string | null }>({
    command: "",
    message: null,
  });
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const command = await ipc.settingsGet("thirdPartyReaderCommand");
        if (!cancelled) {
          setThirdParty((current) => ({
            command: typeof command === "string" ? command : "",
            message: current.message,
          }));
        }
      } catch {
        // 读不到设置时视为未配置
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc]);

  /** 后台行为（LIB-35）：关闭到托盘 / 启动隐藏 / 暂停自动更新。 */
  const [traySettings, setTraySettings] = useState({
    closeToTray: false,
    startHidden: false,
    scanPaused: false,
  });
  /** 服务器设置（M7-7）：绑定 / 端口 / 配对开关。 */
  const [serverSettings, setServerSettings] = useState({
    bind: "127.0.0.1",
    port: 8737,
    pairingRequired: true,
  });
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [bind, port, pairingRequired] = await Promise.all([
          ipc.settingsGet("serverBind"),
          ipc.settingsGet("serverPort"),
          ipc.settingsGet("serverPairingRequired"),
        ]);
        if (cancelled) return;
        setServerSettings({
          bind: typeof bind === "string" && bind.trim() !== "" ? bind : "127.0.0.1",
          port: typeof port === "number" ? port : 8737,
          pairingRequired: pairingRequired !== false,
        });
      } catch {
        // 读不到就用默认值
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc]);

  const setServerSetting = useCallback(
    async (
      key: "serverBind" | "serverPort" | "serverPairingRequired",
      value: string | number | boolean,
    ) => {
      setServerSettings((current) => ({
        ...current,
        [key === "serverBind" ? "bind" : key === "serverPort" ? "port" : "pairingRequired"]:
          value,
      }) as typeof serverSettings);
      try {
        await ipc.settingsSet(key, value);
      } catch (cause) {
        setNotice(describeError(cause));
      }
    },
    [ipc],
  );
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [closeToTray, startHidden, scanPaused] = await Promise.all([
          ipc.settingsGet("closeToTray"),
          ipc.settingsGet("startHidden"),
          ipc.scanPaused(),
        ]);
        if (cancelled) return;
        setTraySettings({
          closeToTray: closeToTray === true,
          startHidden: startHidden === true,
          scanPaused,
        });
      } catch {
        // 读不到时保持默认（不关闭到托盘、不暂停）
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc]);

  // 托盘里切换「暂停自动更新」后同步界面开关
  useEffect(() => {
    let cancelled = false;
    let stop: (() => void) | undefined;
    void (async () => {
      try {
        const unsubscribe = await subscribe<boolean>("library-scan-paused", (paused) => {
          setTraySettings((current) => ({ ...current, scanPaused: paused }));
        });
        if (cancelled) unsubscribe();
        else stop = unsubscribe;
      } catch {
        // 浏览器/单测没有事件总线：忽略
      }
    })();
    return () => {
      cancelled = true;
      stop?.();
    };
  }, []);

  const setTraySetting = useCallback(
    async (key: "closeToTray" | "startHidden", value: boolean) => {
      setTraySettings((current) => ({ ...current, [key]: value }));
      try {
        await ipc.settingsSet(key, value);
      } catch (cause) {
        setNotice(describeError(cause));
      }
    },
    [ipc],
  );

  const setScanPaused = useCallback(
    async (paused: boolean) => {
      setTraySettings((current) => ({ ...current, scanPaused: paused }));
      try {
        await ipc.setScanPaused(paused);
      } catch (cause) {
        setNotice(describeError(cause));
      }
    },
    [ipc],
  );

  /** 保存模板：本地先校验，再问后端程序是否存在（不存在也保存，只提示）。 */
  const saveThirdParty = useCallback(
    async (command: string) => {
      try {
        await ipc.settingsSet("thirdPartyReaderCommand", command.trim());
        const status = await ipc.checkThirdParty(command.trim());
        setThirdParty({
          command: command.trim(),
          message: status.error
            ? `模板不可用：${status.error}`
            : status.configured
              ? status.exists
                ? `已保存：${status.program}`
                : `已保存，但找不到程序：${status.program}`
              : "已清空命令模板",
        });
      } catch (cause) {
        setThirdParty((current) => ({ ...current, message: describeError(cause) }));
      }
    },
    [ipc],
  );

  // ⌘A 全选 / Esc 清空选择（LIB-08 与 docs/07 快捷键表）
  /** 导出漫画信息包（LIB-31）：有选中时只导选中，否则导出当前视图。 */
  const exportYdb = useCallback(async () => {
    try {
      const { save } = await import("@tauri-apps/plugin-dialog");
      const target = await save({
        defaultPath: `${data.library?.name ?? "library"}-info.ydb`,
        filters: [{ name: "漫画信息包", extensions: ["ydb"] }],
      });
      if (typeof target !== "string") return;
      const comicIds =
        data.selected.length > 0 ? data.selected : data.comics.map((comic) => comic.id);
      const result = await ipc.exportYdb({ path: target, comicIds });
      setNotice(`已导出 ${result.exported} 条到 ${result.path}`);
    } catch (cause) {
      setNotice(describeError(cause));
    }
  }, [data.comics, data.library, data.selected, ipc]);

  /** 选择 .ydb → 预览匹配结果（不写数据）。 */
  const importYdb = useCallback(async () => {
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({
        multiple: false,
        filters: [{ name: "漫画信息包", extensions: ["ydb"] }],
      });
      if (typeof picked !== "string") return;
      setYdbImport({ path: picked, preview: await ipc.ydbPreview(picked) });
    } catch (cause) {
      setNotice(describeError(cause));
    }
  }, [ipc]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing =
        target instanceof HTMLInputElement ||
        target instanceof HTMLTextAreaElement ||
        target instanceof HTMLSelectElement;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "a" && !typing) {
        event.preventDefault();
        data.selectAll();
      }
      // ⌘E：编辑信息（单条或批量，LIB-20 / M5-1）
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "e" && !typing) {
        event.preventDefault();
        commands.openMetadataEditor();
      }
      if (event.key === "Escape" && !typing) {
        data.setSelected([]);
        setHover(null);
      }
      // 导航前进/后退（LIB-38：⌘[ / ⌘]）
      if ((event.metaKey || event.ctrlKey) && event.key === "[") {
        event.preventDefault();
        data.goBack();
      }
      if ((event.metaKey || event.ctrlKey) && event.key === "]") {
        event.preventDefault();
        data.goForward();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [commands, data]);

  // 开发期性能探针（VITE_PERF_PROBE=1 才生效，见 docs/08 的 M3 性能门槛）
  useEffect(() => {
    startPerfProbe((message) => {
      void ipc.log("info", message).catch(() => undefined);
    });
  }, [ipc]);

  return (
    <AppShell
      toolbar={
        <>
          <ToolbarGroup>
            {data.registry.length > 0 ? (
              <select
                aria-label="切换库"
                className={styles.sortSelect}
                value={data.library?.rootPath ?? ""}
                disabled={data.busy}
                onChange={(event) => commands.switchLibrary(event.target.value)}
              >
                {data.library === null ? <option value="">选择库…</option> : null}
                {data.registry.map((entry) => (
                  <option key={entry.path} value={entry.path}>
                    {entry.name}
                  </option>
                ))}
              </select>
            ) : null}
            {data.library ? (
              <>
                <ToolbarButton disabled={data.busy} onClick={commands.renameCurrentLibrary}>
                  {t("library.toolbar.rename_library")}
                </ToolbarButton>
                <ToolbarButton disabled={data.busy} onClick={commands.relocateCurrentLibrary}>
                  {t("library.toolbar.relocate_library")}
                </ToolbarButton>
                <ToolbarButton disabled={data.busy} onClick={commands.removeCurrentLibrary}>
                  {t("library.toolbar.remove_library")}
                </ToolbarButton>
              </>
            ) : null}
            <ToolbarButton disabled={data.busy} onClick={() => void data.createLibrary()}>
              {t("library.toolbar.new_library")}
            </ToolbarButton>
            <ToolbarButton disabled={data.busy} onClick={() => void data.openExistingLibrary()}>
              {t("library.toolbar.open_library")}
            </ToolbarButton>
            {data.scanProgress ? (
              <ToolbarButton onClick={commands.cancelScan}>
                {t("library.toolbar.cancel_scan", {
                  scanned: data.scanProgress.scanned,
                  total: data.scanProgress.total,
                })}
              </ToolbarButton>
            ) : (
              <ToolbarButton
                disabled={data.busy || !data.library}
                shortcut="⌘R"
                onClick={commands.startScan}
              >
                {t("library.toolbar.update")}
              </ToolbarButton>
            )}
            <ToolbarButton
              disabled={data.busy || !data.library}
              onClick={commands.syncReaderProgress}
            >
              {t("library.toolbar.sync_progress")}
            </ToolbarButton>
            <ToolbarButton
              disabled={data.busy || !data.library}
              onClick={() => setDuplicatesOpen(true)}
            >
              {t("library.toolbar.duplicates")}
            </ToolbarButton>
            <ToolbarButton
              disabled={!data.canGoBack}
              title="后退（⌘[）"
              onClick={data.goBack}
            >
              {t("library.toolbar.back")}
            </ToolbarButton>
            <ToolbarButton
              disabled={!data.canGoForward}
              title="前进（⌘]）"
              onClick={data.goForward}
            >
              {t("library.toolbar.forward")}
            </ToolbarButton>
            <ToolbarButton
              disabled={data.busy || !data.library}
              onClick={() => setMaintenanceOpen(true)}
            >
              {t("library.toolbar.maintenance")}
            </ToolbarButton>
            <ToolbarButton
              disabled={data.busy || !data.library}
              onClick={() => setStatsOpen(true)}
            >
              {t("library.toolbar.stats")}
            </ToolbarButton>
            <ToolbarButton
              disabled={data.busy || !data.library}
              onClick={() => void exportYdb()}
            >
              {t("library.toolbar.export_ydb")}
            </ToolbarButton>
            <ToolbarButton
              disabled={data.busy || !data.library}
              onClick={() => void importYdb()}
            >
              {t("library.toolbar.import_ydb")}
            </ToolbarButton>
          </ToolbarGroup>
          <SearchBar
            value={data.searchText}
            error={data.searchError}
            disabled={!data.library}
            onChange={commands.setQuery}
            onOpenHelp={commands.openHelp}
          />
          <ToolbarGroup>
            <select
              aria-label="排序"
              className={styles.sortSelect}
              value={data.view.sort}
              disabled={!data.library}
              onChange={(event) => commands.setSort(event.target.value as LibrarySortKey)}
            >
              {(
                [
                  ["fileName", "文件名"],
                  ["title", "标题"],
                  ["series", "系列 + 期号"],
                  ["number", "期号"],
                  ["volume", "卷"],
                  ["publisher", "出版社"],
                  ["year", "年份"],
                  ["rating", "评分"],
                  ["pageCount", "页数"],
                  ["size", "体积"],
                  ["added", "添加时间"],
                  ["lastOpened", "最近打开"],
                ] as const
              ).map(([key, label]) => (
                <option key={key} value={key}>
                  {label}
                </option>
              ))}
            </select>
            <ToolbarButton
              disabled={!data.library}
              onClick={commands.toggleSortDirection}
              title={
                data.view.direction === "asc"
                  ? t("library.toolbar.sort_asc_title")
                  : t("library.toolbar.sort_desc_title")
              }
            >
              {data.view.direction === "asc"
                ? t("library.toolbar.sort_asc")
                : t("library.toolbar.sort_desc")}
            </ToolbarButton>
          </ToolbarGroup>
          <ToolbarLabel>
            <span data-testid="backend-status">
              {data.ping
                ? t("common.status.ready", { version: data.ping.version })
                : data.error
                  ? t("common.status.error", { message: data.error })
                  : t("common.status.connecting")}
            </span>
          </ToolbarLabel>
        </>
      }
      sidebar={
        <Sidebar
          views={[
            {
              key: "全部漫画",
              label: t("library.sidebar.all"),
              count: data.viewCounts?.all ?? data.comics.length,
            },
            { key: "收藏", label: t("library.sidebar.favorites"), count: data.viewCounts?.favorites ?? 0 },
            { key: "未读", label: t("library.sidebar.unread"), count: data.viewCounts?.unread ?? 0 },
            { key: "在读", label: t("library.sidebar.in_progress"), count: data.viewCounts?.inProgress ?? 0 },
            { key: "高评分", label: t("library.sidebar.highly_rated"), count: data.viewCounts?.highlyRated ?? 0 },
            { key: "最近添加", label: t("library.sidebar.recent"), count: data.viewCounts?.recent ?? 0 },
          ]}
          activeView={data.activeView}
          onSelectView={data.selectDefaultView}
          labels={data.labels}
          lists={data.lists}
          activeScope={data.view.scope}
          onSelectLabel={data.selectLabel}
          onSelectList={data.selectList}
          onCreateLabel={commands.createLabel}
          onCreateList={commands.createList}
          onRenameLabel={(label) => commands.renameLabel(label.id, label.name)}
          onSetLabelColor={(label, color) => commands.setLabelColor(label.id, color)}
          canEdit={data.library !== null}
          folders={data.folders}
          activeFolderId={data.view.folderId}
          expandedFolderIds={data.expandedFolders}
          onSelectFolder={data.selectFolder}
          onToggleFolder={data.toggleFolder}
          onFolderContextMenu={(folderId, x, y) => setFolderMenu({ folderId, x, y })}
        />
      }
      inspector={
        <Inspector
          info={data.info}
          library={data.library}
          scanSummary={data.scanSummary}
          activeComic={commands.activeComic}
          activeFolder={commands.activeFolder}
          activeTaxonomy={commands.activeTaxonomy}
          labels={data.labels}
          lists={data.lists}
          missingCount={data.missingCount}
          onSetCoverPage={commands.setCoverPage}
          onSetCustomCover={commands.setCustomCover}
          onResetCover={commands.resetCover}
          onPurgeMissing={commands.purgeMissing}
          cacheStats={data.cacheStats}
          onClearCache={commands.clearCoverCache}
          selectedComics={data.comics.filter((comic) => data.selected.includes(comic.id))}
          onRevealInFinder={commands.revealInFinder}
          onEditMetadata={commands.openMetadataEditor}
          background={{
            enabled: background.settings.enabled && !background.autoDisabled,
            opacity: background.settings.opacity,
            blur: background.settings.blur,
            autoDisabled: background.autoDisabled,
          }}
          onSetBackgroundEnabled={background.setEnabled}
          onSetBackgroundOpacity={background.setOpacity}
          onSetBackgroundBlur={background.setBlur}
          thirdParty={thirdParty}
          onSaveThirdPartyCommand={(command) => void saveThirdParty(command)}
          languageSetting={languageSetting}
          onSetLanguageSetting={onSetLanguageSetting}
          tray={traySettings}
          onSetTraySetting={(key, value) => void setTraySetting(key, value)}
          onSetScanPaused={(paused) => void setScanPaused(paused)}
          server={{
            bind: serverSettings.bind,
            port: serverSettings.port,
            pairingRequired: serverSettings.pairingRequired,
            lanAddress: guessLanAddress(),
            onSetBind: (bind) => void setServerSetting("serverBind", bind),
            onSetPort: (port) => void setServerSetting("serverPort", port),
            onSetPairingRequired: (required) =>
              void setServerSetting("serverPairingRequired", required),
          }}
        />
      }
      statusBar={
        <>
          <span>
            {notice
              ? notice
              : data.navigationNotice
                ? data.navigationNotice
                : data.view.query
                  ? t("library.status.found", {
                      count: data.resultCount ?? data.comics.length,
                      folders: distinctFolderCount(data.comics.map((comic) => comic.path)),
                    })
                  : t("library.status.comics", { count: data.comics.length })}
          </span>
          <span>
            {data.scanProgress
              ? t("library.toolbar.scanning_progress", {
                  scanned: data.scanProgress.scanned,
                  total: data.scanProgress.total,
                  added: data.scanProgress.added,
                })
              : data.busy
                ? t("library.status.busy")
                : data.selected.length > 0
                  ? t("library.status.selected", { count: data.selected.length })
                  : t("library.status.double_click_hint")}
          </span>
        </>
      }
    >
      <div
        className={styles.content}
        onClick={() => {
          commands.closeMenu();
          setFolderMenu(null);
        }}
      >
        <CoverBackground layers={background.layers} settings={background.settings} />
        {commands.helpOpen ? (
          <SearchHelpDialog fields={commands.searchFields} onClose={commands.closeHelp} />
        ) : null}
        {commands.metadataEditor ? (
          <MetadataEditor
            ipc={ipc}
            comicId={commands.metadataEditor.comicId}
            batchIds={commands.metadataEditor.batchIds}
            fileName={commands.metadataEditor.fileName}
            onClose={commands.closeMetadataEditor}
            onSaved={(message) => {
              // 保存后重新查询当前视图，网格与信息面板立即反映新值
              setNotice(message);
              void data.loadComics(data.view);
            }}
          />
        ) : null}
        {commands.comicVineOpen ? (
          <ComicVineDialog
            ipc={ipc}
            comics={commands.comicVineTargets}
            onClose={commands.closeComicVine}
            onStatus={setNotice}
            onApplied={() => void data.loadComics(data.view)}
          />
        ) : null}
        {commands.organizeDialog ? (
          <OrganizeDialog
            ipc={ipc}
            mode={commands.organizeDialog.mode}
            comics={commands.organizeDialog.targets}
            onClose={commands.closeOrganize}
            onStatus={setNotice}
            onApplied={() => void data.loadComics(data.view)}
          />
        ) : null}
        {commands.assignNumbersDialog ? (
          <AssignNumbersDialog
            ipc={ipc}
            comics={commands.assignNumbersDialog.targets}
            onClose={commands.closeAssignNumbers}
            onStatus={setNotice}
            onApplied={() => void data.loadComics(data.view)}
          />
        ) : null}
        {duplicatesOpen ? (
          <DuplicatesDialog
            ipc={ipc}
            onClose={() => setDuplicatesOpen(false)}
            onStatus={setNotice}
            onApplied={() => {
              void data.loadComics(data.view);
              void data.refreshLibraryInfo();
            }}
          />
        ) : null}
        {maintenanceOpen ? (
          <MaintenanceDialog
            ipc={ipc}
            onClose={() => setMaintenanceOpen(false)}
            onStatus={setNotice}
            onApplied={() => {
              void data.loadComics(data.view);
              void data.refreshSidebar();
              void data.refreshLibraryInfo();
            }}
          />
        ) : null}
        {statsOpen ? (
          <StatsDialog ipc={ipc} onClose={() => setStatsOpen(false)} />
        ) : null}
        {data.damagedLibrary ? (
          <DamagedLibraryDialog
            ipc={ipc}
            diagnosis={data.damagedLibrary.diagnosis}
            onClose={data.closeDamagedLibrary}
            onRetry={() => void data.retryDamagedLibrary()}
          />
        ) : null}
        {ydbImport ? (
          <YdbImportDialog
            ipc={ipc}
            path={ydbImport.path}
            preview={ydbImport.preview}
            onClose={() => setYdbImport(null)}
            onStatus={setNotice}
            onApplied={() => {
              void data.loadComics(data.view);
              void data.refreshSidebar();
            }}
          />
        ) : null}
        <div className={styles.breadcrumb} data-testid="breadcrumb">
          <button
            type="button"
            className={styles.breadcrumbLink}
            onClick={() => data.selectDefaultView("全部漫画")}
          >
            全部漫画
          </button>
          {commands.breadcrumb.length === 0 ? (
            data.activeView === "全部漫画" ? null : <span>{` / ${data.activeView}`}</span>
          ) : (
            commands.breadcrumb.map((folder) => (
              <span key={folder.id}>
                {" / "}
                <button
                  type="button"
                  className={styles.breadcrumbLink}
                  onClick={() => data.selectFolder(folder.id)}
                >
                  {folder.name}
                </button>
              </span>
            ))
          )}
          <span className={styles.breadcrumbMeta}>
            {commands.activeFolder
              ? `${commands.activeFolder.totalComicCount} 部漫画 · ${commands.activeFolder.folderCount} 个子目录`
              : `${data.comics.length} 部漫画`}
          </span>
        </div>

        {folderMenu ? (
          <div
            className={styles.contextMenu}
            style={{ top: folderMenu.y, left: folderMenu.x }}
            data-testid="folder-menu"
            onClick={(event) => event.stopPropagation()}
          >
            <div className={styles.menuGroupTitle}>文件夹</div>
            <button
              type="button"
              className={styles.menuItem}
              onClick={() => {
                const folderId = folderMenu.folderId;
                setFolderMenu(null);
                data.selectFolder(folderId);
                void data.rescan();
              }}
            >
              更新此文件夹
            </button>
            <button
              type="button"
              className={styles.menuItem}
              onClick={() => {
                const folderId = folderMenu.folderId;
                setFolderMenu(null);
                void ipc.revealFolder(folderId).catch(() => undefined);
              }}
            >
              在访达中显示
            </button>
            <button
              type="button"
              className={styles.menuItem}
              onClick={() => {
                const folderId = folderMenu.folderId;
                setFolderMenu(null);
                commands.createFolder(folderId);
              }}
            >
              新建文件夹…
            </button>
            <button
              type="button"
              className={styles.menuItem}
              onClick={() => {
                const folder = data.folders.find((item) => item.id === folderMenu.folderId);
                setFolderMenu(null);
                if (folder) commands.renameFolder(folder.id, folder.name);
              }}
            >
              重命名…
            </button>
            <button
              type="button"
              className={styles.menuItem}
              onClick={() => {
                const folder = data.folders.find((item) => item.id === folderMenu.folderId);
                setFolderMenu(null);
                if (folder) commands.deleteFolder(folder.id, folder.name);
              }}
            >
              移入废纸篓…
            </button>
          </div>
        ) : null}
        {!continueDismissed && !data.view.query ? (
          <ContinueReadingBanner
            comics={data.continueReading}
            onContinue={(comic) => void commands.openInReader(comic.path)}
            onDismiss={() => setContinueDismissed(true)}
          />
        ) : null}
        {hover ? (
          (() => {
            const comic = data.comics.find((item) => item.id === hover.comicId);
            return comic ? (
              <ComicHoverCard
                comic={comic}
                labelNames={hover.labelNames}
                x={hover.x}
                y={hover.y}
              />
            ) : null;
          })()
        ) : null}
        {data.menu && commands.menuComic ? (
          <ComicContextMenu
            comic={commands.menuComic}
            x={data.menu.x}
            y={data.menu.y}
            labels={data.labels}
            lists={data.lists}
            assignedLabelIds={commands.menuTaxonomy?.labelIds ?? []}
            assignedListIds={commands.menuTaxonomy?.listIds ?? []}
            {...(data.view.scope.kind === "list" || data.view.scope.kind === "label"
              ? {
                  scopeRemove: {
                    label:
                      data.view.scope.kind === "list" ? "从该列表移除" : "从该标签移除",
                    onRemove: () => {
                      const comicId = data.menu?.comicId;
                      commands.closeMenu();
                      if (comicId !== undefined) commands.removeFromCurrentScope(comicId);
                    },
                  },
                }
              : {})}
            onToggleLabel={commands.toggleMenuLabel}
            onToggleList={commands.toggleMenuList}
            onOpen={() => {
              const comic = commands.menuComic;
              commands.closeMenu();
              if (comic) commands.openInReader(comic.path);
            }}
            onMarkRead={(read) => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.markRead(comicId, read);
            }}
            onToggleFavorite={(favorite) => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.setFavorite(comicId, favorite);
            }}
            onDeleteMetadata={() => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.deleteMetadata(comicId);
            }}
            onExportMetadata={() => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.exportMetadata(comicId);
            }}
            onExportCovers={() => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.exportCovers(comicId);
            }}
            onComicVine={() => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.openComicVine(comicId);
            }}
            onRenameFiles={() => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.openOrganize(comicId, "rename");
            }}
            onOrganizeFolder={() => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.openOrganize(comicId, "folder");
            }}
            onAssignNumbers={() => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.openAssignNumbers(comicId);
            }}
            {...(thirdParty.command.trim() !== ""
              ? {
                  onOpenThirdParty: () => {
                    const comicId = data.menu?.comicId;
                    commands.closeMenu();
                    if (comicId === undefined) return;
                    void ipc
                      .openThirdParty(comicId)
                      .catch((cause: unknown) => setNotice(describeError(cause)));
                  },
                }
              : {})}
            onRescan={() => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.rescanComic(comicId);
            }}
            onRemove={(deleteFile) => {
              const comicId = data.menu?.comicId;
              commands.closeMenu();
              if (comicId !== undefined) commands.removeComic(comicId, deleteFile);
            }}
          />
        ) : null}

        {data.selected.length > 0 ? (
          <BatchBar
            selectedCount={data.selected.length}
            labels={data.labels}
            lists={data.lists}
            {...(data.view.scope.kind === "list" || data.view.scope.kind === "label"
              ? { onRemoveFromList: commands.removeSelectedFromScope }
              : {})}
            onMarkRead={commands.batchMarkRead}
            onAssignLabel={commands.batchAssignLabel}
            onAssignList={commands.batchAssignList}
            onAssignType={commands.batchAssignType}
            onRateSelected={commands.batchRate}
            onDelete={commands.batchDelete}
            onClear={commands.clearSelection}
          />
        ) : null}

        {commands.activeList ? (
          <ReadingListHeader
            list={commands.activeList}
            visibleCount={data.comics.length}
            onRename={commands.renameActiveList}
            onDelete={commands.deleteActiveList}
          />
        ) : null}

        {data.busy ? (
          <div className={styles.scanningBar}>{t("library.toolbar.scanning")}</div>
        ) : null}
        {data.error ? <div className={styles.scanningBar}>{data.error}</div> : null}

        <div className={styles.gridArea}>
          {data.comics.length === 0 ? (
            <div className={styles.emptyWrap}>
              <div className={styles.emptyCard}>
                <p className={styles.emptyTitle}>
                  {data.library
                    ? t("library.empty.no_comics_title")
                    : t("library.empty.no_library_title")}
                </p>
                <p className={styles.emptyHint}>
                  {data.library
                    ? t("library.empty.no_comics_hint")
                    : t("library.empty.no_library_hint")}
                </p>
                {data.library ? (
                  <button
                    type="button"
                    className={styles.secondaryAction}
                    onClick={() => data.selectDefaultView("全部漫画")}
                  >
                    {t("library.empty.back_to_all")}
                  </button>
                ) : (
                  <>
                    <button
                      type="button"
                      className={styles.primaryAction}
                      disabled={data.busy}
                      onClick={() => void data.createLibrary()}
                    >
                      创建库
                    </button>
                    <button
                      type="button"
                      className={styles.secondaryAction}
                      disabled={data.busy}
                      onClick={() => void data.openExistingLibrary()}
                    >
                      打开已有库
                    </button>
                  </>
                )}
              </div>
            </div>
          ) : (
            <ComicGrid
              comics={data.comics}
              selected={data.selected}
              {...(data.view.scope.kind === "list"
                ? { onReorder: commands.reorderList }
                : {})}
              onToggleSelected={commands.toggleSelected}
              onActivate={data.selectComic}
              onHover={(comicId, position) => {
                if (comicId === null) {
                  setHover(null);
                  return;
                }
                const comic = data.comics.find((item) => item.id === comicId);
                if (!comic) return;
                setHover({ comicId, x: position.x, y: position.y, labelNames: [] });
                // 标签按需拉取（600ms 之后才发生，代价可接受）
                void ipc
                  .comicTaxonomy(comicId)
                  .then((taxonomy) => {
                    const names = data.labels
                      .filter((label) => taxonomy.labelIds.includes(label.id))
                      .map((label) => label.name);
                    setHover((current) =>
                      current && current.comicId === comicId ? { ...current, labelNames: names } : current,
                    );
                  })
                  .catch(() => undefined);
              }}
              onFocusComic={data.setActiveComicId}
              onOpen={(comic) => commands.openInReader(comic.path)}
              onContextMenu={commands.openMenu}
              onRate={commands.rateComic}
              onToggleFavorite={commands.setFavorite}
              onSetType={commands.setType}
              {...(data.restoreScroll !== null ? { restoreScroll: data.restoreScroll } : {})}
              onScrollPosition={data.reportScrollPosition}
            />
          )}
        </div>
      </div>
    </AppShell>
  );
}
