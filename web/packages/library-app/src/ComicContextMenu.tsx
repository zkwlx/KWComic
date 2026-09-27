// 卡片右键菜单（见 docs/05 LIB-15/LIB-16/LIB-17“添加到…”与 LIB-18 删除语义）。
// 标签/阅读列表带勾选态；删除与移除分开，避免误删。
import type { ComicRowDto, LabelDto, ReadingListDto } from "@comic-suite/ipc";
import { useI18n } from "@comic-suite/ui";

import styles from "./library.module.css";

export interface ContextMenuScopeRemove {
  label: string;
  onRemove: () => void;
}

export interface ComicContextMenuProps {
  comic: ComicRowDto;
  x: number;
  y: number;
  labels: readonly LabelDto[];
  lists: readonly ReadingListDto[];
  assignedLabelIds: readonly number[];
  assignedListIds: readonly number[];
  scopeRemove?: ContextMenuScopeRemove;
  onToggleLabel: (labelId: number) => void;
  onToggleList: (listId: number) => void;
  onOpen: () => void;
  onMarkRead: (read: boolean) => void;
  onToggleFavorite: (favorite: boolean) => void;
  onDeleteMetadata: () => void;
  /** 导出元数据到目录（LIB-21 手动入口，不改原文件）。 */
  onExportMetadata: () => void;
  /** 保存封面为图片（LIB-23）。 */
  onExportCovers: () => void;
  /** 从 Comic Vine 获取元数据（LIB-24）。 */
  onComicVine: () => void;
  /** 按元数据重命名文件（LIB-26）。 */
  onRenameFiles: () => void;
  /** 按元数据整理到文件夹（LIB-27）。 */
  onOrganizeFolder: () => void;
  /** 按当前顺序分配期号（LIB-28）。 */
  onAssignNumbers: () => void;
  /** 在访达中显示（macOS `open -R`：打开 Finder 并选中该文件）。 */
  onRevealInFinder: () => void;
  /** 用第三方阅读器打开（LIB-34）：仅在配置了命令模板时传入。 */
  onOpenThirdParty?: () => void;
  onRescan: () => void;
  onRemove: (deleteFile: boolean) => void;
}

function MenuButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" className={styles.menuItem} onClick={onClick}>
      {label}
    </button>
  );
}

export function ComicContextMenu({
  comic,
  x,
  y,
  labels,
  lists,
  assignedLabelIds,
  assignedListIds,
  scopeRemove,
  onToggleLabel,
  onToggleList,
  onOpen,
  onMarkRead,
  onToggleFavorite,
  onDeleteMetadata,
  onExportMetadata,
  onExportCovers,
  onComicVine,
  onRenameFiles,
  onOrganizeFolder,
  onAssignNumbers,
  onRevealInFinder,
  onOpenThirdParty,
  onRescan,
  onRemove,
}: ComicContextMenuProps) {
  const { t } = useI18n();
  return (
    <div
      data-testid="comic-menu"
      className={styles.contextMenu}
      style={{ top: y, left: x }}
      onClick={(event) => event.stopPropagation()}
    >
      <div className={styles.menuGroupTitle}>{comic.fileName}</div>
      <MenuButton label="用阅读器打开" onClick={onOpen} />
      {onOpenThirdParty ? (
        <MenuButton label="用第三方阅读器打开" onClick={onOpenThirdParty} />
      ) : null}
      <MenuButton label="标记已读" onClick={() => onMarkRead(true)} />
      <MenuButton label="标记未读" onClick={() => onMarkRead(false)} />
      <MenuButton
        label={comic.favorite ? "取消收藏" : "收藏"}
        onClick={() => onToggleFavorite(!comic.favorite)}
      />

      <div className={styles.menuGroupTitle}>添加到标签</div>
      {labels.length === 0 ? (
        <div className={styles.menuHint}>还没有标签</div>
      ) : (
        labels.map((label) => (
          <MenuButton
            key={label.id}
            label={`${assignedLabelIds.includes(label.id) ? "☑" : "☐"} ${label.name}`}
            onClick={() => onToggleLabel(label.id)}
          />
        ))
      )}

      <div className={styles.menuGroupTitle}>添加到阅读列表</div>
      {lists.length === 0 ? (
        <div className={styles.menuHint}>还没有列表</div>
      ) : (
        lists.map((list) => (
          <MenuButton
            key={list.id}
            label={`${assignedListIds.includes(list.id) ? "☑" : "☐"} ${list.name}`}
            onClick={() => onToggleList(list.id)}
          />
        ))
      )}

      {scopeRemove ? (
        <>
          <div className={styles.menuGroupTitle}>当前视图</div>
          <MenuButton label={scopeRemove.label} onClick={scopeRemove.onRemove} />
        </>
      ) : null}

      <div className={styles.menuGroupTitle}>维护</div>
      <MenuButton label="强制重扫（忽略时间戳）" onClick={onRescan} />
      <MenuButton label="删除漫画信息…" onClick={onDeleteMetadata} />
      <MenuButton label="导出元数据到文件…" onClick={onExportMetadata} />
      <MenuButton label="保存封面为图片…" onClick={onExportCovers} />
      <MenuButton label="从 Comic Vine 获取…" onClick={onComicVine} />
      <MenuButton label="重命名文件…" onClick={onRenameFiles} />
      <MenuButton label="整理到文件夹…" onClick={onOrganizeFolder} />
      <MenuButton label="按当前顺序分配期号…" onClick={onAssignNumbers} />

      <div className={styles.menuGroupTitle}>文件</div>
      <MenuButton label={t("library.context_menu.reveal_in_finder")} onClick={onRevealInFinder} />
      <MenuButton label="移入废纸篓…" onClick={() => onRemove(true)} />
      <MenuButton label="从库中移除…" onClick={() => onRemove(false)} />
    </div>
  );
}
