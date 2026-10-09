//! 漫画文件读取层：把各种容器统一成"页序列"（见 `docs/04-formats-and-imaging.md`）。
//!
//! 关键约束：
//! - `PageSource` 必须 `Send + Sync`，可被多个 worker 并发使用；
//! - 打开压缩包时不建立完整页索引；
//! - 过滤规则、自然排序、跨页识别在此层统一实现，其它层复用，禁止重复实现。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod epub;
pub mod error;
pub mod external;
pub mod filter;
pub mod folder;
pub mod hash;
pub mod natural_sort;
pub mod open;
pub mod pdf;
pub mod rar;
pub mod sevenz;
pub mod source;
pub mod tar;
pub mod zip;

pub use epub::EpubPageSource;
pub use error::ArchiveError;
pub use external::{ExternalKind, ExternalPageSource, ExternalTool};
pub use filter::{
    ArchiveFormat, decode_entry_name, should_skip_entry, sniff_format, supported_file_extensions,
};
pub use folder::FolderPageSource;
pub use hash::{HASH_PREFIX_BYTES, content_hash};
pub use natural_sort::{natural_cmp, natural_sort_by};
pub use open::{
    open_path, open_path_with_fallback, open_path_with_fallback_and_password,
    open_path_with_password, open_source_with_pdfium,
};
pub use pdf::PdfPageSource;
pub use rar::RarPageSource;
pub use sevenz::SevenZipPageSource;
pub use source::{OutlineEntry, PageMeta, PageSource, SourceMetadata};
pub use zip::ZipPageSource;
