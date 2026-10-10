//! 书库核心：建库、扫描入库、封面提取与查询（见 `docs/05` L1/L2/L7、`docs/03` 第 1–2 节）。
//!
//! 数据来源：用户指定的库根目录。
//! 被谁消费：Slint 版书库应用与整理/维护功能。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod assign_numbers;
pub mod comicvine;
pub mod cover;
pub mod cover_export;
pub mod cover_ops;
pub mod display_name;
pub mod duplicates;
pub mod error;
pub mod favorites;
pub mod filename_metadata;
pub mod folder;
pub mod folder_ops;
pub mod import;
mod ingest;
pub mod maintenance;
pub mod metadata;
pub mod metadata_edit;
pub mod metadata_ops;
pub mod metadata_writeback;
pub mod organize;
pub mod portable;
pub mod query;
pub mod reading_list_io;
pub mod registry;
pub mod remove;
pub mod scan;
pub mod search;
pub mod series;
pub mod smart_list;
pub mod state;
pub mod stats;
pub mod store;
pub mod taxonomy;
pub mod third_party;

pub use assign_numbers::{
    AssignNumberRow, AssignNumberStatus, AssignNumbersLastRun, AssignNumbersOptions,
    AssignNumbersPreview, AssignNumbersSummary,
};
pub use comicvine::{ComicVineClient, ComicVinePolicy, IssueHit, VolumeHit};
pub use cover_export::{CoverExportFormat, CoverExportSummary};
pub use duplicates::{
    DUPLICATE_IGNORES_KEY, DuplicateCopy, DuplicateDeleteSummary, DuplicateGroup, DuplicatesReport,
};
pub use error::LibraryError;
pub use folder::{FolderNode, ViewCounts};
pub use folder_ops::validate_folder_name;
pub use import::{ImportResult, is_supported_file};
pub use maintenance::{
    BackupEntry, BackupKind, LibraryDiagnosis, MaintenanceLock, RebuildReport, RepairReport,
    RestoreOutcome,
};
pub use metadata::{ComicMetadata, read_metadata};
pub use metadata_edit::{MAX_COUNT, MAX_YEAR, MIN_YEAR, MetadataDetail, MetadataPatch};
pub use metadata_writeback::{
    WritebackMode, WritebackOutcome, comicinfo_xml, sidecar_path, write_zip_in_place,
};
pub use organize::{RenameRow, RenameStatus, RenameSummary, UndoSummary, render_template};
pub use portable::{ImportSummary, PortableEntry, PortableProgress};
pub use query::{ComicRow, LibraryCounts, LibraryFilter, SearchQuery, SortDirection, SortKey};
pub use reading_list_io::{ListEntry, ListImportSummary};
pub use registry::{LibraryEntry, LibraryRegistry};
pub use scan::{ScanOptions, ScanSummary, path_in_subtree, rescan_comic, scan_library};
pub use search::{
    FIELDS as SEARCH_FIELDS, FieldKind as SearchFieldKind, FieldSpec as SearchFieldSpec,
};
pub use series::SeriesSummary;
pub use smart_list::SmartList;
pub use state::ReadingState;
pub use stats::{LargestComic, LibraryStats, ReadingRank, SeriesProgress, StatsBucket};
pub use store::{LibraryInfo, LibraryStore, METADATA_DIR};
pub use taxonomy::{ComicTaxonomy, LABEL_COLORS, Label, ReadingList};
pub use third_party::{
    ThirdPartyCommand, ThirdPartyValues, build_third_party_command, spawn_third_party,
    validate_third_party_template,
};
