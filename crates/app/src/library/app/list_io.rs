//! 阅读列表 CBL / CSV 导出 / 导入的应用层编排（`docs/17` #22）。
//!
//! 逻辑都在 `comic_library_core::reading_list_io`；这里只做「按文件扩展名选格式 + 文件 IO +
//! 界面提示」。两个纯函数可以直接脱离 UI 测，App 方法只负责文件对话框与刷新。
//! 消费方：书库「标签与阅读列表」管理对话框里的「导出…」「导入 CBL / CSV…」。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use comic_library_core::LibraryStore;
use comic_library_core::ListImportSummary;

use super::refresh::*;
use super::*;

/// 导出 / 导入错误（消息可直接给用户看）。
#[derive(Debug)]
pub enum ListIoError {
    /// 书库层的领域错误（`Display` 已是可读文案）。
    Domain(String),
    Io(std::io::Error),
}

impl std::fmt::Display for ListIoError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ListIoError::Domain(message) => write!(formatter, "{message}"),
            ListIoError::Io(error) => {
                write!(formatter, "{}", crate::tr!("读写文件失败：{}", error))
            }
        }
    }
}

impl From<comic_library_core::LibraryError> for ListIoError {
    fn from(error: comic_library_core::LibraryError) -> Self {
        ListIoError::Domain(error.to_string())
    }
}

impl From<std::io::Error> for ListIoError {
    fn from(error: std::io::Error) -> Self {
        ListIoError::Io(error)
    }
}

/// 导出结果（提示文案用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportListOutcome {
    /// 写出的条目数（CBL 不含没有元数据被跳过的）。
    pub entries: u32,
    /// CBL 里因为连 series / number 都没有而跳过的条数（CSV 恒为 0）。
    pub skipped: u32,
    /// 是否写成了 CSV（否则 CBL）。
    pub csv: bool,
}

/// 导出阅读列表到文件：按目标扩展名选格式（`.csv` → CSV，其它 → CBL）；先临时文件再原子改名。
pub fn export_reading_list_to(
    store: &LibraryStore,
    list_id: i64,
    target: &Path,
) -> Result<ExportListOutcome, ListIoError> {
    let csv = target
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"));
    let (text, outcome) = if csv {
        let (text, rows) = store.export_reading_list_csv(list_id)?;
        (
            text,
            ExportListOutcome {
                entries: rows,
                skipped: 0,
                csv: true,
            },
        )
    } else {
        let (text, written, skipped) = store.export_reading_list_cbl(list_id)?;
        (
            text,
            ExportListOutcome {
                entries: written,
                skipped,
                csv: false,
            },
        )
    };
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = target.with_extension("list.tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, target)?;
    Ok(outcome)
}

/// 从文件导入阅读列表：`.csv` → CSV，其余（`.cbl` / `.xml` / 无扩展名）→ CBL。
/// `fallback_name` 在文件里没写名字时用（一般是文件名）。
pub fn import_reading_list_from(
    store: &LibraryStore,
    source: &Path,
    fallback_name: &str,
) -> Result<ListImportSummary, ListIoError> {
    let text = std::fs::read_to_string(source)?;
    let csv = source
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"));
    let summary = if csv {
        store.import_reading_list_csv(&text, fallback_name)?
    } else {
        store.import_reading_list_cbl(&text, fallback_name)?
    };
    Ok(summary)
}

impl App {
    /// 管理对话框里某一行的「导出…」：选目标文件（默认 `名字.cbl`），按扩展名选格式。
    pub(super) fn export_reading_list(self: &Rc<Self>, list_id: i32, list_name: SharedString) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let file_name = format!("{}.cbl", list_name.trim());
        let Some(target) = rfd::FileDialog::new()
            .set_title(crate::tr!("导出阅读列表"))
            .set_file_name(file_name)
            .add_filter(crate::tr!("ComicRack 阅读列表"), &["cbl"])
            .add_filter(crate::tr!("CSV 表格"), &["csv"])
            .save_file()
        else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        match export_reading_list_to(&store, list_id as i64, &target) {
            Ok(outcome) => {
                tracing::info!(list_id, path = %target.display(), "已导出阅读列表");
                ui.set_taxo_status(SharedString::from(crate::tr!(
                    "已导出「{}」：{} 条到 {}",
                    list_name,
                    outcome.entries,
                    target.display()
                )));
            }
            Err(error) => {
                ui.set_taxo_status(SharedString::from(crate::tr!("导出失败：{}", error)));
            }
        }
    }

    /// 「导入 CBL / CSV…」：选文件 → 新建一个阅读列表（按元数据 / 哈希匹配）。
    pub(super) fn import_reading_list(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(source) = rfd::FileDialog::new()
            .set_title(crate::tr!("导入阅读列表"))
            .add_filter(crate::tr!("阅读列表（CBL / CSV）"), &["cbl", "xml", "csv"])
            .pick_file()
        else {
            return;
        };
        let fallback_name = source
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| crate::tr!("导入的阅读列表"));
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        match import_reading_list_from(&store, &source, &fallback_name) {
            Ok(summary) => {
                tracing::info!(?summary, path = %source.display(), "已导入阅读列表");
                ui.set_taxo_status(SharedString::from(if summary.unmatched > 0 {
                    crate::tr!(
                        "已导入为「{}」：{} 条匹配，{} 条没找到（元数据对不上）",
                        summary.list_name,
                        summary.matched,
                        summary.unmatched
                    )
                } else {
                    crate::tr!(
                        "已导入为「{}」：{} 条全部匹配",
                        summary.list_name,
                        summary.matched
                    )
                }));
                self.refresh_taxonomy_models();
                refresh_rows_async(Arc::clone(&self.inner), self.ui.clone());
            }
            Err(error) => {
                ui.set_taxo_status(SharedString::from(crate::tr!("导入失败：{}", error)));
            }
        }
    }
}
