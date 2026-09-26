//! IPC 数据传输对象。命名与字段一律 camelCase（前端直接消费）。

mod app;
mod library;
mod page;
mod reader;
mod settings;

pub use app::{AppInfo, PingResult, PlatformInfo};
pub use library::{
    ComicMetadataDto, ComicMetadataPatchDto, ComicRowDto, ComicTaxonomyDto,
    ComicUpdateMetadataBatchRequest, ComicUpdateMetadataRequest, ComicVineApplyRequest,
    ComicVineIssueDto, ComicVineVolumeDto, CoverCacheStatsDto, CoverExportRequest,
    CoverExportSummaryDto, FolderNodeDto, LabelDto, LibraryCreateRequest, LibraryEntryDto,
    LibraryFilter, LibraryImportRequest, LibraryImportResultDto, LibraryInfoDto,
    LibraryPreferenceDto, LibraryProgressRequest, LibraryRatingRequest,
    LibraryRegistryRenameRequest, LibraryRelocateRequest, LibrarySearchRequest,
    LibrarySetTypeRequest, LibrarySortDirection, LibrarySortKey, MetadataExportRequest,
    MetadataWritebackResultDto, NameCreateRequest, OrganizeApplyRequest, OrganizeApplyResultDto,
    OrganizePreviewRequest, OrganizeRenameRowDto, OrganizeUndoRequest, OrganizeUndoResultDto,
    ReadingListDto, ReadingListReorderRequest, RenameRequest, ScanProgressDto, ScanSummaryDto,
    SearchFieldDto, TaxonomyAssignRequest, UnfinishedOrganizeDto, ViewCountsDto,
};
pub use page::Page;
pub use reader::{
    LayoutDto, OpenComicRequest, OpenComicResult, PageInfoDto, PageProblemDto, PageSize,
    ReaderExportNaming, ReaderExportRequest, ReaderExportSummaryDto, ReaderFiltersRequest,
    ReaderMemoryDto, ReaderProblemKind, ReaderQueueDto, ReaderRotationRequest,
    ReaderSkipProblemRequest, ReaderStateDto, ReadingDirection, RecentComicDto, SetLayoutRequest,
    ViewMode,
};
pub use settings::{SettingKey, SettingValue, SettingsSetRequest};
