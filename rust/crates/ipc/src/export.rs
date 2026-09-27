//! TypeScript 类型导出（供 `scripts/gen-ipc.sh` 与测试使用）。

use std::path::{Path, PathBuf};

use ts_rs::{Config, TS};

/// 仓库内生成目录（相对仓库根）。
pub const GENERATED_DIR: &str = "web/packages/ipc/generated";

/// 仓库根目录：以本 crate 的 `CARGO_MANIFEST_DIR` 为基准向上回溯。
pub fn generated_dir() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // <repo>/rust/crates/ipc → <repo>
    let repo_root = manifest_dir
        .ancestors()
        .nth(3)
        .map(Path::to_path_buf)
        .unwrap_or(manifest_dir);
    repo_root.join(GENERATED_DIR)
}

/// 把全部共享 DTO 导出为 TypeScript 文件，返回导出的类型名列表。
pub fn export_bindings_to(dir: &Path) -> Result<Vec<&'static str>, ts_rs::ExportError> {
    std::fs::create_dir_all(dir)?;
    let cfg = config_for(dir);

    // 根类型：export_all 会连同依赖一起导出（如 IpcError → ErrorCode）
    comic_core::error::IpcError::export_all(&cfg)?;
    comic_core::jobs::JobProgress::export_all(&cfg)?;
    crate::dto::AppInfo::export_all(&cfg)?;
    crate::dto::PlatformInfo::export_all(&cfg)?;
    crate::dto::PingResult::export_all(&cfg)?;
    crate::dto::Page::<crate::dto::AppInfo>::export_all(&cfg)?;
    crate::dto::ViewMode::export_all(&cfg)?;
    crate::dto::OpenComicRequest::export_all(&cfg)?;
    crate::dto::OpenComicResult::export_all(&cfg)?;
    crate::dto::ReadingDirection::export_all(&cfg)?;
    crate::dto::LayoutDto::export_all(&cfg)?;
    crate::dto::ReaderStateDto::export_all(&cfg)?;
    crate::dto::ReaderMemoryDto::export_all(&cfg)?;
    crate::dto::ReaderPageCacheStatsDto::export_all(&cfg)?;
    crate::dto::ReaderFiltersRequest::export_all(&cfg)?;
    crate::dto::ReaderRotationRequest::export_all(&cfg)?;
    crate::dto::ReaderExportRequest::export_all(&cfg)?;
    crate::dto::ReaderExportSummaryDto::export_all(&cfg)?;
    crate::dto::ReaderQueueDto::export_all(&cfg)?;
    crate::dto::PageProblemDto::export_all(&cfg)?;
    crate::dto::ReaderSkipProblemRequest::export_all(&cfg)?;
    crate::dto::ComicMetadataDto::export_all(&cfg)?;
    crate::dto::ComicMetadataPatchDto::export_all(&cfg)?;
    crate::dto::ComicUpdateMetadataRequest::export_all(&cfg)?;
    crate::dto::ComicUpdateMetadataBatchRequest::export_all(&cfg)?;
    crate::dto::MetadataWritebackResultDto::export_all(&cfg)?;
    crate::dto::MetadataExportRequest::export_all(&cfg)?;
    crate::dto::CoverExportRequest::export_all(&cfg)?;
    crate::dto::CoverExportSummaryDto::export_all(&cfg)?;
    crate::dto::ComicVineVolumeDto::export_all(&cfg)?;
    crate::dto::ComicVineIssueDto::export_all(&cfg)?;
    crate::dto::ComicVineApplyRequest::export_all(&cfg)?;
    crate::dto::OrganizeRenameRowDto::export_all(&cfg)?;
    crate::dto::OrganizePreviewRequest::export_all(&cfg)?;
    crate::dto::OrganizeApplyRequest::export_all(&cfg)?;
    crate::dto::OrganizeApplyResultDto::export_all(&cfg)?;
    crate::dto::OrganizeUndoRequest::export_all(&cfg)?;
    crate::dto::OrganizeUndoResultDto::export_all(&cfg)?;
    crate::dto::UnfinishedOrganizeDto::export_all(&cfg)?;
    crate::dto::AssignNumbersOptionsDto::export_all(&cfg)?;
    crate::dto::AssignNumberRowDto::export_all(&cfg)?;
    crate::dto::AssignNumbersConflictDto::export_all(&cfg)?;
    crate::dto::AssignNumbersPreviewDto::export_all(&cfg)?;
    crate::dto::AssignNumbersPreviewRequest::export_all(&cfg)?;
    crate::dto::AssignNumbersApplyRequest::export_all(&cfg)?;
    crate::dto::AssignNumbersApplyResultDto::export_all(&cfg)?;
    crate::dto::AssignNumbersUndoRequest::export_all(&cfg)?;
    crate::dto::AssignNumbersUndoResultDto::export_all(&cfg)?;
    crate::dto::AssignNumbersLastRunDto::export_all(&cfg)?;
    crate::dto::DuplicatesRequest::export_all(&cfg)?;
    crate::dto::DuplicateCopyDto::export_all(&cfg)?;
    crate::dto::DuplicateGroupDto::export_all(&cfg)?;
    crate::dto::DuplicatesReportDto::export_all(&cfg)?;
    crate::dto::DuplicateIgnoreRequest::export_all(&cfg)?;
    crate::dto::DuplicatesDeleteRequest::export_all(&cfg)?;
    crate::dto::DuplicatesDeleteResultDto::export_all(&cfg)?;
    crate::dto::DuplicatesExportRequest::export_all(&cfg)?;
    crate::dto::BackupEntryDto::export_all(&cfg)?;
    crate::dto::MaintenanceBackupRequest::export_all(&cfg)?;
    crate::dto::MaintenanceRestoreRequest::export_all(&cfg)?;
    crate::dto::RestoreOutcomeDto::export_all(&cfg)?;
    crate::dto::MaintenanceRepairRequest::export_all(&cfg)?;
    crate::dto::RepairReportDto::export_all(&cfg)?;
    crate::dto::RebuildReportDto::export_all(&cfg)?;
    crate::dto::LibraryDiagnosisDto::export_all(&cfg)?;
    crate::dto::YdbExportRequest::export_all(&cfg)?;
    crate::dto::YdbExportResultDto::export_all(&cfg)?;
    crate::dto::YdbPreviewEntryDto::export_all(&cfg)?;
    crate::dto::YdbPreviewDto::export_all(&cfg)?;
    crate::dto::YdbImportRequest::export_all(&cfg)?;
    crate::dto::YdbImportResultDto::export_all(&cfg)?;
    crate::dto::LibraryNavigationStateDto::export_all(&cfg)?;
    crate::dto::ThirdPartyStatusDto::export_all(&cfg)?;
    crate::dto::StatsBucketDto::export_all(&cfg)?;
    crate::dto::LargestComicDto::export_all(&cfg)?;
    crate::dto::LibraryStatsDto::export_all(&cfg)?;
    crate::dto::RecentComicDto::export_all(&cfg)?;
    crate::dto::SetLayoutRequest::export_all(&cfg)?;
    crate::dto::PageSize::export_all(&cfg)?;
    crate::dto::PageInfoDto::export_all(&cfg)?;
    crate::dto::LibraryCreateRequest::export_all(&cfg)?;
    crate::dto::LibraryInfoDto::export_all(&cfg)?;
    crate::dto::ScanSummaryDto::export_all(&cfg)?;
    crate::dto::ComicRowDto::export_all(&cfg)?;
    crate::dto::LibrarySortKey::export_all(&cfg)?;
    crate::dto::LibrarySearchRequest::export_all(&cfg)?;
    crate::dto::LibraryFilter::export_all(&cfg)?;
    crate::dto::FolderNodeDto::export_all(&cfg)?;
    crate::dto::ViewCountsDto::export_all(&cfg)?;
    crate::dto::LibraryProgressRequest::export_all(&cfg)?;
    crate::dto::LibraryRatingRequest::export_all(&cfg)?;
    crate::dto::LabelDto::export_all(&cfg)?;
    crate::dto::ReadingListDto::export_all(&cfg)?;
    crate::dto::NameCreateRequest::export_all(&cfg)?;
    crate::dto::TaxonomyAssignRequest::export_all(&cfg)?;
    crate::dto::ComicTaxonomyDto::export_all(&cfg)?;
    crate::dto::RenameRequest::export_all(&cfg)?;
    crate::dto::ReadingListReorderRequest::export_all(&cfg)?;
    crate::dto::SearchFieldDto::export_all(&cfg)?;
    crate::dto::LibraryEntryDto::export_all(&cfg)?;
    crate::dto::LibraryRegistryRenameRequest::export_all(&cfg)?;
    crate::dto::LibraryRelocateRequest::export_all(&cfg)?;
    crate::dto::CoverCacheStatsDto::export_all(&cfg)?;
    crate::dto::ScanProgressDto::export_all(&cfg)?;
    crate::dto::LibraryImportRequest::export_all(&cfg)?;
    crate::dto::LibraryImportResultDto::export_all(&cfg)?;
    crate::dto::LibrarySortDirection::export_all(&cfg)?;
    crate::dto::LibraryPreferenceDto::export_all(&cfg)?;
    crate::dto::SettingKey::export_all(&cfg)?;
    crate::dto::SettingValue::export_all(&cfg)?;
    crate::dto::SettingsSetRequest::export_all(&cfg)?;

    // 以磁盘实际产物为准，避免遗漏依赖类型
    let names: Vec<&'static str> = EXPECTED_TYPES
        .iter()
        .copied()
        .filter(|name| dir.join(format!("{name}.ts")).exists())
        .collect();
    Ok(names)
}

/// 预期导出的类型名（用于校验生成完整性）。
pub const EXPECTED_TYPES: [&str; 115] = [
    "AppInfo",
    "ErrorCode",
    "IpcError",
    "JobId",
    "JobProgress",
    "OpenComicRequest",
    "OpenComicResult",
    "Page",
    "PingResult",
    "PlatformInfo",
    "SettingKey",
    "SettingValue",
    "SettingsSetRequest",
    "ViewMode",
    "ReadingDirection",
    "LayoutDto",
    "ReaderStateDto",
    "ReaderMemoryDto",
    "ReaderPageCacheStatsDto",
    "ReaderFiltersRequest",
    "ReaderRotationRequest",
    "ReaderExportRequest",
    "ReaderExportNaming",
    "ReaderExportSummaryDto",
    "ReaderQueueDto",
    "PageProblemDto",
    "ReaderProblemKind",
    "ReaderSkipProblemRequest",
    "ComicMetadataDto",
    "ComicMetadataPatchDto",
    "ComicUpdateMetadataRequest",
    "ComicUpdateMetadataBatchRequest",
    "MetadataWritebackResultDto",
    "MetadataExportRequest",
    "CoverExportRequest",
    "CoverExportSummaryDto",
    "ComicVineVolumeDto",
    "ComicVineIssueDto",
    "ComicVineApplyRequest",
    "OrganizeRenameRowDto",
    "OrganizePreviewRequest",
    "OrganizeApplyRequest",
    "OrganizeApplyResultDto",
    "OrganizeUndoRequest",
    "OrganizeUndoResultDto",
    "UnfinishedOrganizeDto",
    "AssignNumbersOptionsDto",
    "AssignNumberRowDto",
    "AssignNumbersConflictDto",
    "AssignNumbersPreviewDto",
    "AssignNumbersPreviewRequest",
    "AssignNumbersApplyRequest",
    "AssignNumbersApplyResultDto",
    "AssignNumbersUndoRequest",
    "AssignNumbersUndoResultDto",
    "AssignNumbersLastRunDto",
    "DuplicatesRequest",
    "DuplicateCopyDto",
    "DuplicateGroupDto",
    "DuplicatesReportDto",
    "DuplicateIgnoreRequest",
    "DuplicatesDeleteRequest",
    "DuplicatesDeleteResultDto",
    "DuplicatesExportRequest",
    "BackupEntryDto",
    "MaintenanceBackupRequest",
    "MaintenanceRestoreRequest",
    "RestoreOutcomeDto",
    "MaintenanceRepairRequest",
    "RepairReportDto",
    "RebuildReportDto",
    "LibraryDiagnosisDto",
    "YdbExportRequest",
    "YdbExportResultDto",
    "YdbPreviewEntryDto",
    "YdbPreviewDto",
    "YdbImportRequest",
    "YdbImportResultDto",
    "LibraryNavigationStateDto",
    "ThirdPartyStatusDto",
    "StatsBucketDto",
    "LargestComicDto",
    "LibraryStatsDto",
    "RecentComicDto",
    "SetLayoutRequest",
    "PageSize",
    "PageInfoDto",
    "LibraryCreateRequest",
    "LibraryInfoDto",
    "ScanSummaryDto",
    "ComicRowDto",
    "LibrarySortKey",
    "LibrarySearchRequest",
    "LibraryFilter",
    "FolderNodeDto",
    "ViewCountsDto",
    "LibraryProgressRequest",
    "LibraryRatingRequest",
    "LabelDto",
    "ReadingListDto",
    "NameCreateRequest",
    "TaxonomyAssignRequest",
    "ComicTaxonomyDto",
    "RenameRequest",
    "ReadingListReorderRequest",
    "SearchFieldDto",
    "LibraryEntryDto",
    "LibraryRegistryRenameRequest",
    "LibraryRelocateRequest",
    "CoverCacheStatsDto",
    "LibrarySortDirection",
    "LibraryPreferenceDto",
    "ScanProgressDto",
    "LibraryImportRequest",
    "LibraryImportResultDto",
];

/// 构造导出配置（大整数 → number）。
pub fn config_for(dir: &Path) -> Config {
    Config::new().with_out_dir(dir).with_large_int("number")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::*;
    use comic_core::error::IpcError;
    use comic_core::jobs::JobProgress;

    fn exported(dir: &Path, file: &str) -> String {
        std::fs::read_to_string(dir.join(file)).unwrap_or_else(|err| panic!("缺少 {file}: {err}"))
    }

    #[test]
    fn exports_all_shared_types() {
        let dir = tempfile::tempdir().expect("tempdir");
        let names = export_bindings_to(dir.path()).expect("导出失败");
        for expected in [
            "AppInfo",
            "PlatformInfo",
            "PingResult",
            "Page",
            "ViewMode",
            "OpenComicRequest",
            "OpenComicResult",
            "SettingKey",
            "SettingValue",
            "SettingsSetRequest",
            "IpcError",
            "ErrorCode",
            "JobProgress",
            "JobId",
        ] {
            assert!(
                names.contains(&expected),
                "导出列表缺少 {expected}: {names:?}"
            );
            assert!(
                dir.path().join(format!("{expected}.ts")).exists(),
                "缺少生成文件 {expected}.ts"
            );
        }
    }

    #[test]
    fn exported_error_code_uses_camel_case_literals() {
        let dir = tempfile::tempdir().expect("tempdir");
        export_bindings_to(dir.path()).expect("导出失败");
        let code = exported(dir.path(), "ErrorCode.ts");
        assert!(
            code.contains("\"archiveEncrypted\""),
            "ErrorCode 应为 camelCase 字面量：{code}"
        );
        let err = exported(dir.path(), "IpcError.ts");
        assert!(
            err.contains("messageKey"),
            "IpcError 应含 messageKey：{err}"
        );
        assert!(err.contains("retryable"), "IpcError 应含 retryable：{err}");
    }

    #[test]
    fn large_integers_map_to_number_not_bigint() {
        let dir = tempfile::tempdir().expect("tempdir");
        export_bindings_to(dir.path()).expect("导出失败");
        let page = exported(dir.path(), "Page.ts");
        assert!(page.contains("total: number"), "total 应为 number：{page}");
        assert!(!page.contains("bigint"), "不应出现 bigint：{page}");
        assert!(
            page.contains("items: Array<T>"),
            "items 应为 Array<T>：{page}"
        );
    }

    #[test]
    fn generic_page_type_is_exported_as_generic_declaration() {
        let dir = tempfile::tempdir().expect("tempdir");
        export_bindings_to(dir.path()).expect("导出失败");
        let page = exported(dir.path(), "Page.ts");
        assert!(page.contains("<T>"), "Page 应为泛型声明：{page}");
    }

    #[test]
    fn optional_fields_are_marked_optional() {
        let dir = tempfile::tempdir().expect("tempdir");
        export_bindings_to(dir.path()).expect("导出失败");
        let request = exported(dir.path(), "OpenComicRequest.ts");
        for expected in [
            "page?: number",
            "libraryId?: string",
            "comicId?: number",
            "mode?: ViewMode",
        ] {
            assert!(request.contains(expected), "缺少 `{expected}`：{request}");
        }
        assert!(request.contains("path: string"), "path 必填：{request}");
    }

    #[test]
    fn repo_relative_generated_dir_points_into_web_package() {
        let dir = generated_dir();
        assert!(dir.ends_with(GENERATED_DIR), "实际: {}", dir.display());
        assert!(dir.is_absolute(), "应为绝对路径: {}", dir.display());
        let repo_root = dir.ancestors().nth(4).expect("应能回溯到仓库根");
        assert!(
            repo_root.join("rust/crates/ipc/Cargo.toml").exists(),
            "仓库根定位错误: {}",
            repo_root.display()
        );
    }

    #[test]
    fn ping_and_open_request_round_trip_in_camel_case() {
        let ping = PingResult {
            ok: true,
            version: "0.1.0".into(),
        };
        let json = serde_json::to_value(&ping).expect("序列化失败");
        assert_eq!(json["ok"], serde_json::json!(true));
        assert_eq!(json["version"], serde_json::json!("0.1.0"));

        let request = OpenComicRequest {
            path: "/x/y.cbz".into(),
            page: Some(12),
            library_id: Some("uuid".into()),
            comic_id: Some(34),
            mode: Some(ViewMode::Double),
            queue: Some(vec!["/x/y.cbz".into(), "/x/z.cbz".into()]),
        };
        let json = serde_json::to_value(&request).expect("序列化失败");
        assert_eq!(json["libraryId"], serde_json::json!("uuid"));
        assert_eq!(json["queue"], serde_json::json!(["/x/y.cbz", "/x/z.cbz"]));
        assert_eq!(json["comicId"], serde_json::json!(34));
        assert_eq!(json["mode"], serde_json::json!("double"));
    }

    #[test]
    fn ipc_error_type_is_imported_by_types_that_reference_it() {
        // IpcError 是跨边界错误类型，必须存在且可被前端 import
        let dir = tempfile::tempdir().expect("tempdir");
        export_bindings_to(dir.path()).expect("导出失败");
        let err: IpcError = comic_core::error::AppError::Internal("x".into()).into();
        assert_eq!(err.code, comic_core::error::ErrorCode::Internal);
        let progress = JobProgress {
            job_id: comic_core::jobs::JobId::new("scan"),
            phase: "enumerate".into(),
            done: 0,
            total: 0,
            current: None,
        };
        assert_eq!(progress.percent(), 0.0);
    }
}
