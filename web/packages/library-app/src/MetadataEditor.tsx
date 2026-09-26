// 元数据编辑器（见 docs/05 LIB-20 / M5-1）：单条 + 批量，只提交改动过的字段。
//
// 数据来源：`library_comic_metadata` 读取的当前值；草稿在组件内维护。
// 消费方：`App`（⌘E 或信息面板按钮打开）；保存走 `library_comic_update_metadata(_batch)`。
import { useCallback, useEffect, useMemo, useState } from "react";

import {
  describeError,
  type ComicMetadataDto,
  type ComicMetadataPatchDto,
  type IpcClient,
} from "@comic-suite/ipc";

import styles from "./library.module.css";
import { comicTypeLabel } from "./library-view";

/** 可编辑字段（与 `ComicMetadataDto` 对应；分组与 YACReader 信息分组一致）。 */
interface FieldSpec {
  key: keyof ComicMetadataDto;
  label: string;
  group: string;
  kind: "text" | "number" | "type";
}

const FIELDS: readonly FieldSpec[] = [
  { key: "series", label: "系列", group: "常规", kind: "text" },
  { key: "title", label: "标题", group: "常规", kind: "text" },
  { key: "number", label: "期号", group: "常规", kind: "text" },
  { key: "count", label: "总册数", group: "常规", kind: "number" },
  { key: "volume", label: "卷", group: "常规", kind: "text" },
  { key: "typeId", label: "类型", group: "常规", kind: "type" },
  { key: "alternateSeries", label: "副刊系列", group: "常规", kind: "text" },
  { key: "alternateNumber", label: "副刊期号", group: "常规", kind: "text" },
  { key: "alternateCount", label: "副刊总册数", group: "常规", kind: "number" },
  { key: "writer", label: "编剧", group: "创作", kind: "text" },
  { key: "penciller", label: "线稿", group: "创作", kind: "text" },
  { key: "inker", label: "墨线", group: "创作", kind: "text" },
  { key: "colorist", label: "上色", group: "创作", kind: "text" },
  { key: "letterer", label: "嵌字", group: "创作", kind: "text" },
  { key: "coverArtist", label: "封面作者", group: "创作", kind: "text" },
  { key: "editor", label: "编辑", group: "创作", kind: "text" },
  { key: "publisher", label: "出版社", group: "出版", kind: "text" },
  { key: "year", label: "年份", group: "出版", kind: "number" },
  { key: "genre", label: "类型标签（Genre）", group: "出版", kind: "text" },
  { key: "summary", label: "简介", group: "剧情", kind: "text" },
  { key: "notes", label: "备注", group: "剧情", kind: "text" },
];

const GROUPS = ["常规", "创作", "出版", "剧情"] as const;
const TYPES = [0, 1, 2, 3, 4] as const;

export interface MetadataEditorProps {
  ipc: IpcClient;
  /** 单条编辑的漫画 id；批量模式为 null（用 batchIds）。 */
  comicId: number | null;
  /** 批量编辑的漫画 id 列表（> 1 时只提交用户触碰的字段）。 */
  batchIds?: readonly number[];
  /** 单条编辑时的标题（用于对话框标题）。 */
  fileName?: string;
  onClose: () => void;
  onSaved: (message: string) => void;
}

export function MetadataEditor({
  ipc,
  comicId,
  batchIds = [],
  fileName,
  onClose,
  onSaved,
}: MetadataEditorProps) {
  const batchMode = comicId === null;
  const [values, setValues] = useState<Partial<ComicMetadataDto>>({});
  const [touched, setTouched] = useState<Partial<Record<keyof ComicMetadataDto, boolean>>>({});
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [loading, setLoading] = useState(!batchMode);

  // 单条编辑：加载当前值；批量编辑：留空（占位提示"未修改"）
  useEffect(() => {
    if (comicId === null) {
      setValues({});
      setTouched({});
      setLoading(false);
      return;
    }
    let cancelled = false;
    void (async () => {
      try {
        const detail = await ipc.comicMetadata(comicId);
        if (!cancelled) setValues(detail);
      } catch (cause) {
        if (!cancelled) setError(describeError(cause));
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [comicId, ipc]);

  const dirtyKeys = useMemo(
    () => (Object.keys(touched) as Array<keyof ComicMetadataDto>).filter((key) => touched[key]),
    [touched],
  );

  const markTouched = useCallback((key: keyof ComicMetadataDto) => {
    setTouched((current) => ({ ...current, [key]: true }));
  }, []);

  /** 草稿 → 补丁：只包含触碰过的字段（数字清空 = null）。 */
  const buildPatch = useCallback((): ComicMetadataPatchDto => {
    const patch: ComicMetadataPatchDto = {};
    for (const key of dirtyKeys) {
      const value = values[key];
      if (key === "count" || key === "alternateCount" || key === "year") {
        const text = typeof value === "number" ? String(value) : (value ?? "");
        patch[key] = text === "" ? null : Number(text);
        continue;
      }
      if (key === "typeId") {
        patch.typeId = typeof value === "number" ? value : 0;
        continue;
      }
      const text = typeof value === "string" ? value : "";
      if (key === "title") patch.title = text;
      if (key === "series") patch.series = text;
      if (key === "number") patch.number = text;
      if (key === "volume") patch.volume = text;
      if (key === "alternateSeries") patch.alternateSeries = text;
      if (key === "alternateNumber") patch.alternateNumber = text;
      if (key === "writer") patch.writer = text;
      if (key === "penciller") patch.penciller = text;
      if (key === "inker") patch.inker = text;
      if (key === "colorist") patch.colorist = text;
      if (key === "letterer") patch.letterer = text;
      if (key === "coverArtist") patch.coverArtist = text;
      if (key === "editor") patch.editor = text;
      if (key === "publisher") patch.publisher = text;
      if (key === "genre") patch.genre = text;
      if (key === "summary") patch.summary = text;
      if (key === "notes") patch.notes = text;
    }
    return patch;
  }, [dirtyKeys, values]);

  const save = useCallback(async () => {
    if (dirtyKeys.length === 0) {
      setError("没有修改任何字段");
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const patch = buildPatch();
      if (batchMode) {
        const updated = await ipc.updateMetadataBatch({ comicIds: [...batchIds], patch });
        // 批量保存后逐部写回文件（LIB-21：写回失败不影响库内数据）
        let writebackFailed = 0;
        for (const id of batchIds) {
          const outcome = await ipc.writebackMetadata(id).catch(() => null);
          if (outcome === null) writebackFailed += 1;
        }
        onSaved(
          `已更新 ${updated} 部漫画的 ${dirtyKeys.length} 个字段${
            writebackFailed > 0 ? `（${writebackFailed} 部写回文件失败，已保存到库内）` : ""
          }`,
        );
      } else {
        await ipc.updateMetadata({
          comicId: comicId ?? 0,
          patch,
          ...(typeof values.lastTimeMetadataSet === "number"
            ? { expectedEditedAt: values.lastTimeMetadataSet }
            : {}),
        });
        const outcome = await ipc.writebackMetadata(comicId ?? 0).catch(() => null);
        onSaved(
          outcome === null
            ? `已保存 ${dirtyKeys.length} 个字段（写回文件失败，已保存到库内）`
            : outcome.mergedInto !== undefined
              ? `已保存 ${dirtyKeys.length} 个字段（与库中已有副本内容相同，记录已合并）`
              : `已保存 ${dirtyKeys.length} 个字段${outcome.target ? "，并写回 ComicInfo.xml" : ""}`,
        );
      }
      onClose();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setSaving(false);
    }
  }, [batchIds, batchMode, buildPatch, comicId, dirtyKeys.length, ipc, onClose, onSaved, values]);

  return (
    <div className={styles.dialogBackdrop} data-testid="metadata-editor">
      <div className={styles.dialog}>
        <div className={styles.dialogHeader}>
          {batchMode ? `批量编辑（${batchIds.length} 部）` : `编辑信息 · ${fileName ?? ""}`}
        </div>
        {loading ? <p className={styles.dialogHint}>正在读取元数据…</p> : null}
        {GROUPS.map((group) => (
          <div key={group} className={styles.metadataGroup} data-testid={`metadata-group-${group}`}>
            <div className={styles.dialogSectionTitle}>{group}</div>
            {FIELDS.filter((field) => field.group === group).map((field) => {
              const raw = values[field.key];
              const text = typeof raw === "number" || typeof raw === "string" ? String(raw) : "";
              const common = {
                "aria-label": field.label,
                "data-testid": `metadata-field-${field.key}`,
                className: touched[field.key] ? styles.metadataDirty : undefined,
              };
              if (field.kind === "type") {
                return (
                  <label key={field.key} className={styles.metadataRow}>
                    <span className={styles.inspectorLabel}>{field.label}</span>
                    <select
                      {...common}
                      value={typeof raw === "number" ? raw : 0}
                      onChange={(event) => {
                        markTouched(field.key);
                        setValues((current) => ({
                          ...current,
                          [field.key]: Number(event.target.value),
                        }));
                      }}
                    >
                      {TYPES.map((typeId) => (
                        <option key={typeId} value={typeId}>
                          {comicTypeLabel(typeId)}
                        </option>
                      ))}
                    </select>
                  </label>
                );
              }
              return (
                <label key={field.key} className={styles.metadataRow}>
                  <span className={styles.inspectorLabel}>{field.label}</span>
                  <input
                    {...common}
                    value={text}
                    placeholder={batchMode ? "未修改（留空 = 不动）" : ""}
                    inputMode={field.kind === "number" ? "numeric" : undefined}
                    onChange={(event) => {
                      markTouched(field.key);
                      const next = event.target.value;
                      setValues((current) => ({
                        ...current,
                        [field.key]:
                          field.kind === "number"
                            ? next === ""
                              ? null
                              : Number(next)
                            : next,
                      }));
                    }}
                  />
                </label>
              );
            })}
          </div>
        ))}
        {error ? (
          <p className={styles.searchError} data-testid="metadata-error">
            {error}
          </p>
        ) : null}
        <div className={styles.secondaryActions}>
          <button
            type="button"
            className={styles.secondaryAction}
            disabled={saving || dirtyKeys.length === 0}
            onClick={() => void save()}
          >
            {`保存（${dirtyKeys.length} 个字段）`}
          </button>
          <button type="button" className={styles.secondaryAction} onClick={onClose}>
            取消
          </button>
          <span className={styles.dialogHint}>
            只提交修改过的字段；Year 1800–2100，越界会提示且不保存
          </span>
        </div>
      </div>
    </div>
  );
}
