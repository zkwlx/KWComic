// 左侧栏（见 docs/05 LIB-09/LIB-15/LIB-16/LIB-17）：默认列表 + 标签 + 阅读列表 + 文件夹树。
// 数据来源：`library_view_counts` / `library_labels` / `library_reading_lists` / `library_folders`。
import type { FolderNodeDto, LabelDto, ReadingListDto } from "@comic-suite/ipc";

import { FolderTree } from "./FolderTree";
import { LABEL_COLORS } from "./library-view";
import styles from "./library.module.css";

export interface SidebarView {
  key: string;
  label: string;
  count: number;
}

export interface SidebarProps {
  views: readonly SidebarView[];
  activeView: string;
  onSelectView: (view: string) => void;
  labels: readonly LabelDto[];
  lists: readonly ReadingListDto[];
  activeScope: { kind: "all" | "label" | "list"; id?: number };
  onSelectLabel: (label: LabelDto) => void;
  onSelectList: (list: ReadingListDto) => void;
  onCreateLabel: () => void;
  onCreateList: () => void;
  onRenameLabel: (label: LabelDto) => void;
  onSetLabelColor: (label: LabelDto, color: string) => void;
  /** 还没有打开库时禁用新建入口（避免无库状态下点击报错）。 */
  canEdit: boolean;
  folders: readonly FolderNodeDto[];
  activeFolderId: number | null;
  expandedFolderIds: readonly number[];
  onSelectFolder: (folderId: number) => void;
  onToggleFolder: (folderId: number) => void;
  onFolderContextMenu?: (folderId: number, x: number, y: number) => void;
}

export function Sidebar({
  views,
  activeView,
  onSelectView,
  labels,
  lists,
  activeScope,
  onSelectLabel,
  onSelectList,
  onCreateLabel,
  onCreateList,
  onRenameLabel,
  onSetLabelColor,
  canEdit,
  folders,
  activeFolderId,
  expandedFolderIds,
  onSelectFolder,
  onToggleFolder,
  onFolderContextMenu,
}: SidebarProps) {
  return (
    <nav>
      <section className={styles.sidebarSection}>
        <h2 className={styles.sidebarTitle}>图书馆</h2>
        {views.map((view) => (
          <button
            key={view.key}
            type="button"
            data-testid="view-item"
            onClick={() => onSelectView(view.key)}
            className={`${styles.sidebarItem} ${
              activeView === view.key ? styles.sidebarItemActive : ""
            }`}
          >
            {view.label}
            <span className={styles.sidebarCount}>{view.count}</span>
          </button>
        ))}
      </section>

      <section className={styles.sidebarSection}>
        <h2 className={styles.sidebarTitle}>标签</h2>
        {labels.length === 0 ? (
          <p className={styles.sidebarCount}>还没有标签</p>
        ) : (
          labels.map((label) => (
            <div key={label.id} className={styles.labelRow}>
              <button
                type="button"
                data-testid="label-item"
                onClick={() => onSelectLabel(label)}
                className={`${styles.sidebarItem} ${
                  activeScope.kind === "label" && activeScope.id === label.id
                    ? styles.sidebarItemActive
                    : ""
                }`}
              >
                <span style={{ color: label.color }}>● {label.name}</span>
                <span className={styles.sidebarCount}>{label.comicCount}</span>
              </button>
              <button
                type="button"
                className={styles.labelEdit}
                aria-label={`编辑标签 ${label.name}`}
                data-testid={`label-edit-${label.id}`}
                disabled={!canEdit}
                onClick={() => onRenameLabel(label)}
              >
                ✎
              </button>
              <div className={styles.labelColors} role="group" aria-label={`${label.name} 颜色`}>
                {LABEL_COLORS.map((color) => (
                  <button
                    key={color}
                    type="button"
                    className={styles.labelColorSwatch}
                    style={{ background: color }}
                    aria-label={`${label.name} 设为 ${color}`}
                    disabled={!canEdit}
                    onClick={() => onSetLabelColor(label, color)}
                  />
                ))}
              </div>
            </div>
          ))
        )}
        <button
          type="button"
          className={styles.sidebarItem}
          disabled={!canEdit}
          onClick={onCreateLabel}
        >
          ＋ 新建标签
        </button>
      </section>

      <section className={styles.sidebarSection}>
        <h2 className={styles.sidebarTitle}>阅读列表</h2>
        {lists.length === 0 ? (
          <p className={styles.sidebarCount}>还没有列表</p>
        ) : (
          lists.map((list) => (
            <button
              key={list.id}
              type="button"
              data-testid="list-item"
              onClick={() => onSelectList(list)}
              className={`${styles.sidebarItem} ${
                activeScope.kind === "list" && activeScope.id === list.id
                  ? styles.sidebarItemActive
                  : ""
              }`}
            >
              <span>{list.name}</span>
              <span className={styles.sidebarCount}>{list.comicCount}</span>
            </button>
          ))
        )}
        <button
          type="button"
          className={styles.sidebarItem}
          disabled={!canEdit}
          onClick={onCreateList}
        >
          ＋ 新建列表
        </button>
      </section>

      <section className={styles.sidebarSection}>
        <h2 className={styles.sidebarTitle}>文件夹</h2>
        {folders.length === 0 ? (
          <p className={styles.sidebarCount}>还没有子目录</p>
        ) : (
          <FolderTree
            folders={folders}
            activeFolderId={activeFolderId}
            expandedIds={expandedFolderIds}
            onSelect={onSelectFolder}
            onToggle={onToggleFolder}
            {...(onFolderContextMenu ? { onContextMenu: onFolderContextMenu } : {})}
          />
        )}
      </section>
    </nav>
  );
}
