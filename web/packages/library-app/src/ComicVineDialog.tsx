// Comic Vine 三步向导（见 docs/05 LIB-24）：配置 Key → 选择卷 → 匹配期号并写入。
//
// 数据来源：`comicVineSearchVolumes` / `comicVineListIssues`（后端已做限流与退避）。
// 消费方：`App`（右键「从 Comic Vine 获取…」）；写入默认只填空字段，可显式勾选覆盖。
import { useCallback, useEffect, useMemo, useState } from "react";

import {
  describeError,
  type ComicRowDto,
  type ComicVineIssueDto,
  type ComicVineVolumeDto,
  type IpcClient,
  type SettingValue,
} from "@comic-suite/ipc";

import styles from "./library.module.css";

export interface ComicVineDialogProps {
  ipc: IpcClient;
  /** 参与抓取的漫画（多选时按顺序自动匹配期号）。 */
  comics: readonly ComicRowDto[];
  onClose: () => void;
  onStatus: (message: string) => void;
  /** 写入完成后刷新网格。 */
  onApplied: () => void;
}

type Step = "key" | "volume" | "issue";

export function ComicVineDialog({
  ipc,
  comics,
  onClose,
  onStatus,
  onApplied,
}: ComicVineDialogProps) {
  const [step, setStep] = useState<Step>("key");
  const [apiKey, setApiKey] = useState("");
  const [query, setQuery] = useState(comics[0]?.series ?? comics[0]?.title ?? "");
  const [volumes, setVolumes] = useState<ComicVineVolumeDto[]>([]);
  const [selectedVolume, setSelectedVolume] = useState<ComicVineVolumeDto | null>(null);
  const [issues, setIssues] = useState<ComicVineIssueDto[]>([]);
  /** 每部漫画匹配到的期号 id（可手工改）。 */
  const [matches, setMatches] = useState<Record<number, number>>({});
  const [overwrite, setOverwrite] = useState(false);
  const [downloadCover, setDownloadCover] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // 已保存的 Key 直接进入选卷步骤
  useEffect(() => {
    void (async () => {
      try {
        const saved = await ipc.settingsGet("comicVineApiKey");
        if (typeof saved === "string" && saved.trim().length > 0) {
          setApiKey(saved);
          setStep("volume");
        }
      } catch {
        // 读取失败时仍显示配置步骤
      }
    })();
  }, [ipc]);

  const saveKey = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      await ipc.settingsSet("comicVineApiKey", apiKey.trim());
      // 用预填关键词做一次连通性测试（失败会在这里直接暴露）
      const found = await ipc.comicVineSearchVolumes(query);
      setVolumes(found);
      setStep("volume");
      onStatus(found.length > 0 ? `API Key 可用，找到 ${found.length} 个卷` : "API Key 可用，但没找到卷");
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [apiKey, ipc, onStatus, query]);

  const search = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      setVolumes(await ipc.comicVineSearchVolumes(query));
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [ipc, query]);

  const chooseVolume = useCallback(
    async (volume: ComicVineVolumeDto) => {
      setBusy(true);
      setError(null);
      try {
        const list = await ipc.comicVineListIssues(volume.id);
        setSelectedVolume(volume);
        setIssues(list);
        // 按序自动匹配：先用期号相等，再按顺序补齐
        const byNumber = new Map(list.map((issue) => [issue.issueNumber, issue.id]));
        const next: Record<number, number> = {};
        comics.forEach((comic, index) => {
          const bySeries = byNumber.get(comic.number);
          const fallback = list[index]?.id;
          const matched = bySeries ?? fallback;
          if (matched !== undefined) next[comic.id] = matched;
        });
        setMatches(next);
        setStep("issue");
      } catch (cause) {
        setError(describeError(cause));
      } finally {
        setBusy(false);
      }
    },
    [comics, ipc],
  );

  const apply = useCallback(async () => {
    if (!selectedVolume) return;
    const byId = new Map(issues.map((issue) => [issue.id, issue]));
    setBusy(true);
    setError(null);
    let written = 0;
    let failures = 0;
    try {
      for (const comic of comics) {
        const issueId = matches[comic.id];
        const issue = issueId === undefined ? undefined : byId.get(issueId);
        if (!issue) continue;
        try {
          written += await ipc.comicVineApply({
            comicId: comic.id,
            volume: selectedVolume,
            issue,
            overwrite,
            downloadCover,
          });
        } catch {
          failures += 1;
        }
      }
      onApplied();
      onStatus(
        `Comic Vine 写入 ${written} 个字段${failures > 0 ? `（${failures} 部失败）` : ""}`,
      );
      onClose();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [comics, downloadCover, ipc, issues, matches, onApplied, onClose, onStatus, overwrite, selectedVolume]);

  const matchCount = useMemo(
    () => comics.filter((comic) => matches[comic.id] !== undefined).length,
    [comics, matches],
  );

  return (
    <div className={styles.dialogBackdrop} data-testid="comicvine-dialog">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          <strong>
            {step === "key"
              ? "Comic Vine：配置 API Key"
              : step === "volume"
                ? "Comic Vine：选择卷"
                : "Comic Vine：匹配期号"}
          </strong>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            取消
          </button>
        </div>

        {step === "key" ? (
          <>
            <p className={styles.dialogHint}>
              需要一个免费 API Key（comicvine.gamespot.com/api）。Key 保存在本机，仅用于抓取元数据。
            </p>
            <label className={styles.metadataRow}>
              <span className={styles.inspectorLabel}>API Key</span>
              <input
                aria-label="Comic Vine API Key"
                value={apiKey}
                onChange={(event) => setApiKey(event.target.value)}
                placeholder="粘贴 API Key"
              />
            </label>
            <label className={styles.metadataRow}>
              <span className={styles.inspectorLabel}>搜索关键词</span>
              <input
                aria-label="搜索关键词"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </label>
            <div className={styles.secondaryActions}>
              <button
                type="button"
                className={styles.secondaryAction}
                disabled={busy || apiKey.trim().length === 0}
                onClick={() => void saveKey()}
              >
                保存并测试
              </button>
            </div>
          </>
        ) : null}

        {step === "volume" ? (
          <>
            <label className={styles.metadataRow}>
              <span className={styles.inspectorLabel}>关键词</span>
              <input
                aria-label="卷搜索关键词"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </label>
            <div className={styles.secondaryActions}>
              <button
                type="button"
                className={styles.secondaryAction}
                disabled={busy}
                onClick={() => void search()}
              >
                搜索
              </button>
              <button
                type="button"
                className={styles.secondaryAction}
                onClick={() => setStep("key")}
              >
                重新配置 Key
              </button>
            </div>
            <div className={styles.comicVineList} data-testid="volume-list">
              {volumes.map((volume) => (
                <button
                  key={volume.id}
                  type="button"
                  className={styles.comicVineItem}
                  disabled={busy}
                  onClick={() => void chooseVolume(volume)}
                >
                  <span className={styles.comicVineTitle}>{volume.name}</span>
                  <span className={styles.comicVineMeta}>
                    {[volume.startYear ?? "", volume.publisher, volume.countOfIssues ? `${volume.countOfIssues} 期` : ""]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                </button>
              ))}
              {volumes.length === 0 ? (
                <p className={styles.dialogHint}>
                  没找到结果：换个关键词，或直接输入更完整的卷名。
                </p>
              ) : null}
            </div>
          </>
        ) : null}

        {step === "issue" ? (
          <>
            <p className={styles.dialogHint}>
              {`卷：${selectedVolume?.name ?? ""} · 共 ${issues.length} 期 · 已匹配 ${matchCount}/${comics.length} 部`}
            </p>
            <div className={styles.comicVineList} data-testid="issue-match-list">
              {comics.map((comic) => (
                <label key={comic.id} className={styles.metadataRow}>
                  <span className={styles.inspectorLabel}>
                    {comic.series || comic.fileName}
                    {comic.number ? ` #${comic.number}` : ""}
                  </span>
                  <select
                    aria-label={`匹配 ${comic.fileName}`}
                    value={matches[comic.id] ?? ""}
                    onChange={(event) =>
                      setMatches((current) => ({
                        ...current,
                        [comic.id]: Number(event.target.value),
                      }))
                    }
                  >
                    <option value="">不写入</option>
                    {issues.map((issue) => (
                      <option key={issue.id} value={issue.id}>
                        {`#${issue.issueNumber} ${issue.title}`.trim()}
                      </option>
                    ))}
                  </select>
                </label>
              ))}
            </div>
            <label className={styles.metadataRow}>
              <input
                type="checkbox"
                aria-label="除空字段外也覆盖已有值"
                checked={overwrite}
                onChange={(event) => setOverwrite(event.target.checked)}
              />
              <span>覆盖已有值（默认只填空字段）</span>
            </label>
            <label className={styles.metadataRow}>
              <input
                type="checkbox"
                aria-label="下载封面"
                checked={downloadCover}
                onChange={(event) => setDownloadCover(event.target.checked)}
              />
              <span>把封面写为自定义封面（不改原文件）</span>
            </label>
            <div className={styles.secondaryActions}>
              <button
                type="button"
                className={styles.secondaryAction}
                disabled={busy || matchCount === 0}
                onClick={() => void apply()}
              >
                {`写入 ${matchCount} 部`}
              </button>
              <button
                type="button"
                className={styles.secondaryAction}
                onClick={() => setStep("volume")}
              >
                返回选卷
              </button>
            </div>
          </>
        ) : null}

        {error ? (
          <p className={styles.searchError} data-testid="comicvine-error">
            {error}
          </p>
        ) : null}
      </div>
    </div>
  );
}

/** 设置键类型收窄（避免在组件里散落字符串断言）。 */
export function isComicVineKey(value: SettingValue): boolean {
  return typeof value === "string";
}
