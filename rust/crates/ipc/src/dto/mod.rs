//! IPC 数据传输对象。命名与字段一律 camelCase（前端直接消费）。

mod app;
mod library;
mod page;
mod reader;
mod settings;

pub use app::{AppInfo, PingResult, PlatformInfo};
pub use library::{
    AssignNumberRowDto, AssignNumbersApplyRequest, AssignNumbersApplyResultDto,
    AssignNumbersConflictDto, AssignNumbersLastRunDto, AssignNumbersOptionsDto,
    AssignNumbersPreviewDto, AssignNumbersPreviewRequest, AssignNumbersUndoRequest,
    AssignNumbersUndoResultDto, BackupEntryDto, ComicMetadataDto, ComicMetadataPatchDto,
    ComicRowDto, ComicTaxonomyDto, ComicUpdateMetadataBatchRequest, ComicUpdateMetadataRequest,
    ComicVineApplyRequest, ComicVineIssueDto, ComicVineVolumeDto, CoverCacheStatsDto,
    CoverExportRequest, CoverExportSummaryDto, DuplicateCopyDto, DuplicateGroupDto,
    DuplicateIgnoreRequest, DuplicatesDeleteRequest, DuplicatesDeleteResultDto,
    DuplicatesExportRequest, DuplicatesReportDto, DuplicatesRequest, FolderNodeDto, LabelDto,
    LargestComicDto, LibraryCreateRequest, LibraryDiagnosisDto, LibraryEntryDto, LibraryFilter,
    LibraryImportRequest, LibraryImportResultDto, LibraryInfoDto, LibraryNavigationStateDto,
    LibraryPreferenceDto, LibraryProgressRequest, LibraryRatingRequest,
    LibraryRegistryRenameRequest, LibraryRelocateRequest, LibrarySearchRequest,
    LibrarySortDirection, LibrarySortKey, LibraryStatsDto, MaintenanceBackupRequest,
    MaintenanceRepairRequest, MaintenanceRestoreRequest, MetadataExportRequest,
    MetadataWritebackResultDto, NameCreateRequest, OrganizeApplyRequest, OrganizeApplyResultDto,
    OrganizePreviewRequest, OrganizeRenameRowDto, OrganizeUndoRequest, OrganizeUndoResultDto,
    ReadingListDto, ReadingListReorderRequest, RebuildReportDto, RenameRequest, RepairReportDto,
    RestoreOutcomeDto, ScanProgressDto, ScanSummaryDto, SearchFieldDto, StatsBucketDto,
    TaxonomyAssignRequest, ThirdPartyStatusDto, UnfinishedOrganizeDto, ViewCountsDto,
    YdbExportRequest, YdbExportResultDto, YdbImportRequest, YdbImportResultDto, YdbPreviewDto,
    YdbPreviewEntryDto,
};
pub use page::Page;
pub use reader::{
    LayoutDto, OpenComicRequest, OpenComicResult, PageInfoDto, PageProblemDto, PageSize,
    ReaderExportNaming, ReaderExportRequest, ReaderExportSummaryDto, ReaderFiltersRequest,
    ReaderMemoryDto, ReaderPageCacheStatsDto, ReaderProblemKind, ReaderQueueDto,
    ReaderRotationRequest, ReaderSkipProblemRequest, ReaderStateDto, ReadingDirection,
    RecentComicDto, SetLayoutRequest, ViewMode,
};
pub use settings::{SettingKey, SettingValue, SettingsSetRequest};
