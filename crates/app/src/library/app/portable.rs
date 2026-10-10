//! 阅读进度便携导出 / 导入（`docs/17` #18）：书库侧 JSON + 阅读器状态库里的书签。
//!
//! 编排：`comic_library_core::portable`（进度 / 评分 / 标签 / 列表） +
//! `comic_reader_core::ReaderStateStore`（书签读写）。文件 IO 只在这里做，逻辑都在 core，
//! 所以两个纯函数 `export_progress_to` / `import_progress_from` 可以脱离 UI 直接测。
//! 消费方：书库应用「文件 → 导出 / 导入阅读进度…」菜单。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use comic_library_core::portable::{PortableEntry, PortableProgress};
use comic_library_core::{ImportSummary, LibraryStore};
use comic_reader_core::ReaderStateStore;

use super::refresh::*;
use super::*;

/// 便携进度导出 / 导入的错误（消息可直接给用户看）。
#[derive(Debug)]
pub enum PortableError {
    /// 书库 / 阅读器层的领域错误（`Display` 已是可读文案）。
    Domain(String),
    Io(std::io::Error),
    Json(String),
}

impl std::fmt::Display for PortableError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PortableError::Domain(message) => write!(formatter, "{message}"),
            PortableError::Io(error) => {
                write!(formatter, "{}", crate::tr!("读写文件失败：{}", error))
            }
            PortableError::Json(detail) => {
                write!(
                    formatter,
                    "{}",
                    crate::tr!("进度文件不是有效 JSON：{}", detail)
                )
            }
        }
    }
}

impl From<comic_library_core::LibraryError> for PortableError {
    fn from(error: comic_library_core::LibraryError) -> Self {
        PortableError::Domain(error.to_string())
    }
}

impl From<comic_reader_core::ReaderError> for PortableError {
    fn from(error: comic_reader_core::ReaderError) -> Self {
        PortableError::Domain(error.to_string())
    }
}

impl From<std::io::Error> for PortableError {
    fn from(error: std::io::Error) -> Self {
        PortableError::Io(error)
    }
}

/// 导出结果（提示文案用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportOutcome {
    /// 导出的漫画条数。
    pub entries: u32,
    /// 其中带书签的条数。
    pub with_bookmarks: u32,
}

/// 导入结果（提示文案用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportOutcome {
    pub summary: ImportSummary,
    /// 写进阅读器状态库的书签条数（有书签且漫画在本库里）。
    pub bookmarks: u32,
}

/// 把库内阅读进度（+ 阅读器状态库里的书签）写成 JSON 文件（先临时文件再原子改名）。
pub fn export_progress_to(
    store: &LibraryStore,
    reader_state_db: &Path,
    target: &Path,
    now: i64,
) -> Result<ExportOutcome, PortableError> {
    let mut progress = store.export_portable_progress(now)?;
    let mut with_bookmarks = 0;
    // 状态库不存在（从没用过阅读器）时跳过书签，不去建一个空库
    if reader_state_db.exists() {
        let reader = ReaderStateStore::open(reader_state_db)?;
        for entry in &mut progress.entries {
            if let Some(bookmarks) = reader.bookmarks_of(&entry.hash)? {
                entry.bookmarks = bookmarks;
                with_bookmarks += 1;
            }
        }
    }
    let json = serde_json::to_string_pretty(&progress)
        .map_err(|error| PortableError::Json(error.to_string()))?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = target.with_extension("json.tmp");
    std::fs::write(&temp, json)?;
    std::fs::rename(&temp, target)?;
    Ok(ExportOutcome {
        entries: progress.entries.len() as u32,
        with_bookmarks,
    })
}

/// 从 JSON 文件导入：书库侧按哈希合并（口径见 `comic_library_core::portable`），
/// 书签写进阅读器状态库（没有行就建，已有槽位不覆盖）。
pub fn import_progress_from(
    store: &LibraryStore,
    reader_state_db: &Path,
    source: &Path,
) -> Result<ImportOutcome, PortableError> {
    let json = std::fs::read_to_string(source)?;
    let progress = PortableProgress::from_json(&json)?;
    let summary = store.import_portable_progress(&progress.entries)?;
    let with_bookmarks: Vec<&PortableEntry> = progress
        .entries
        .iter()
        .filter(|entry| entry.bookmarks.iter().any(|slot| *slot > 0))
        .collect();
    let mut bookmarks = 0;
    if !with_bookmarks.is_empty() {
        let reader = ReaderStateStore::open(reader_state_db)?;
        for entry in with_bookmarks {
            // 这部漫画不在本库里：书签没有地方挂，跳过（进度那边已计入 unknown）
            let Some((path, title, page_count)) = store.comic_identity_by_hash(&entry.hash)? else {
                continue;
            };
            reader.import_bookmarks(&entry.hash, &path, &title, page_count, entry.bookmarks)?;
            bookmarks += 1;
        }
    }
    Ok(ImportOutcome { summary, bookmarks })
}

impl App {
    /// 菜单「文件 → 导出阅读进度…」：选目标文件，后台写 JSON（含书签）。
    pub(super) fn export_progress(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(target) = rfd::FileDialog::new()
            .set_title(crate::tr!("导出阅读进度"))
            .set_file_name("kwcomic-progress.json")
            .save_file()
        else {
            return;
        };
        let reader_state_db = comic_core::paths::reader_state_db_path(&self.inner.data_root);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let message =
                match export_progress_to(&store, &reader_state_db, &target, util::now_unix()) {
                    Ok(outcome) => crate::tr!(
                        "已导出 {} 本的阅读进度（含 {} 本的书签）到 {}",
                        outcome.entries,
                        outcome.with_bookmarks,
                        target.display()
                    ),
                    Err(error) => crate::tr!("导出阅读进度失败：{}", error),
                };
            tracing::info!("{message}");
            set_toast(&weak, message);
        });
    }

    /// 菜单「文件 → 导入阅读进度…」：选 JSON 文件，按内容哈希合并；书签写回阅读器状态库。
    pub(super) fn import_progress(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(source) = rfd::FileDialog::new()
            .set_title(crate::tr!("导入阅读进度"))
            .add_filter(crate::tr!("KWComic 阅读进度"), &["json"])
            .pick_file()
        else {
            return;
        };
        let reader_state_db = comic_core::paths::reader_state_db_path(&self.inner.data_root);
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let message = match import_progress_from(&store, &reader_state_db, &source) {
                Ok(outcome) => crate::tr!(
                    "导入完成：匹配 {} 本（不在库中 {} 本）· 进度 {} · 评分 {} · 标签 {} · 列表 {} · 书签 {}",
                    outcome.summary.matched,
                    outcome.summary.unknown,
                    outcome.summary.progress,
                    outcome.summary.ratings,
                    outcome.summary.labels,
                    outcome.summary.lists,
                    outcome.bookmarks
                ),
                Err(error) => crate::tr!("导入阅读进度失败：{}", error),
            };
            tracing::info!("{message}");
            set_toast(&weak, message.clone());
            // 进度 / 评分 / 标签都变了：整表刷新（网格 + 计数 + 侧栏）
            let weak_for_refresh = weak.clone();
            refresh_all_async(inner, weak_for_refresh);
        });
    }
}
