// 搜索框（见 docs/05 LIB-10）：⌘F 聚焦、Esc 清空、快捷预设、语法帮助入口与错误提示。
// 数据来源：`useLibraryData` 的 searchText / searchError；查询在数据层去抖 180ms 后提交。
import { useEffect, useRef, type ChangeEvent } from "react";

import { SEARCH_PRESETS } from "./library-view";
import styles from "./library.module.css";

export interface SearchBarProps {
  value: string;
  error: string | null;
  disabled: boolean;
  onChange: (text: string) => void;
  onOpenHelp: () => void;
}

export function SearchBar({ value, error, disabled, onChange, onOpenHelp }: SearchBarProps) {
  const inputRef = useRef<HTMLInputElement>(null);

  // ⌘F 聚焦搜索框；输入框内按 Esc 清空（见 docs/07 快捷键表）
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "f") {
        event.preventDefault();
        inputRef.current?.focus();
        inputRef.current?.select();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, []);

  const handleChange = (event: ChangeEvent<HTMLInputElement>) => {
    onChange(event.target.value);
  };

  return (
    <div className={styles.searchBar}>
      <div className={styles.searchRow}>
        <input
          ref={inputRef}
          className={styles.searchInput}
          aria-label="搜索漫画"
          placeholder="搜索：关键词或 series:星落 rating>=4"
          value={value}
          disabled={disabled}
          onChange={handleChange}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              onChange("");
            }
          }}
        />
        <select
          className={styles.searchPreset}
          aria-label="搜索预设"
          value=""
          disabled={disabled}
          onChange={(event) => {
            if (event.target.value) onChange(event.target.value);
            event.target.value = "";
          }}
        >
          <option value="">预设…</option>
          {SEARCH_PRESETS.map((preset) => (
            <option key={preset.label} value={preset.query}>
              {preset.label}
            </option>
          ))}
        </select>
        <button
          type="button"
          className={styles.secondaryAction}
          disabled={disabled}
          onClick={onOpenHelp}
          title="搜索语法帮助"
        >
          语法帮助
        </button>
      </div>
      {error ? (
        <div className={styles.searchError} data-testid="search-error" role="alert">
          {error}
        </div>
      ) : null}
    </div>
  );
}
