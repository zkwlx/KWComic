//! 领域错误模型（`AppError` 与稳定的 `ErrorCode`，见 `docs/02-architecture.md`）。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    NotFound,
    PermissionDenied,
    ArchiveCorrupt,
    ArchiveEncrypted,
    UnsupportedFormat,
    DatabaseBusy,
    DatabaseCorrupt,
    JobConflict,
    JobCancelled,
    OutOfMemory,
    NetworkError,
    InvalidInput,
    Internal,
}

impl ErrorCode {
    /// 该错误码对应的 i18n key。
    pub fn message_key(self) -> &'static str {
        match self {
            ErrorCode::NotFound => crate::i18n::keys::ERR_NOT_FOUND,
            ErrorCode::PermissionDenied => crate::i18n::keys::ERR_PERMISSION_DENIED,
            ErrorCode::ArchiveCorrupt => crate::i18n::keys::ERR_ARCHIVE_CORRUPT,
            ErrorCode::ArchiveEncrypted => crate::i18n::keys::ERR_ARCHIVE_ENCRYPTED,
            ErrorCode::UnsupportedFormat => crate::i18n::keys::ERR_UNSUPPORTED_FORMAT,
            ErrorCode::DatabaseBusy => crate::i18n::keys::ERR_DATABASE_BUSY,
            ErrorCode::DatabaseCorrupt => crate::i18n::keys::ERR_DATABASE_CORRUPT,
            ErrorCode::JobConflict => crate::i18n::keys::ERR_JOB_CONFLICT,
            ErrorCode::JobCancelled => crate::i18n::keys::ERR_JOB_CANCELLED,
            ErrorCode::OutOfMemory => crate::i18n::keys::ERR_OUT_OF_MEMORY,
            ErrorCode::NetworkError => crate::i18n::keys::ERR_NETWORK,
            ErrorCode::InvalidInput => crate::i18n::keys::ERR_INVALID_INPUT,
            ErrorCode::Internal => crate::i18n::keys::ERR_INTERNAL,
        }
    }

    /// 是否值得让用户重试。
    pub fn retryable(self) -> bool {
        matches!(
            self,
            ErrorCode::DatabaseBusy
                | ErrorCode::JobConflict
                | ErrorCode::NetworkError
                | ErrorCode::OutOfMemory
        )
    }

    /// 全部错误码（顺序即定义顺序），供测试与前端枚举校验使用。
    pub const ALL: [ErrorCode; 13] = [
        ErrorCode::NotFound,
        ErrorCode::PermissionDenied,
        ErrorCode::ArchiveCorrupt,
        ErrorCode::ArchiveEncrypted,
        ErrorCode::UnsupportedFormat,
        ErrorCode::DatabaseBusy,
        ErrorCode::DatabaseCorrupt,
        ErrorCode::JobConflict,
        ErrorCode::JobCancelled,
        ErrorCode::OutOfMemory,
        ErrorCode::NetworkError,
        ErrorCode::InvalidInput,
        ErrorCode::Internal,
    ];
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("archive is corrupt: {0}")]
    ArchiveCorrupt(String),
    #[error("archive is encrypted")]
    ArchiveEncrypted,
    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),
    #[error("database is busy")]
    DatabaseBusy,
    #[error("database is corrupt: {0}")]
    DatabaseCorrupt(String),
    #[error("job conflict: {0}")]
    JobConflict(String),
    #[error("job cancelled")]
    JobCancelled,
    #[error("out of memory")]
    OutOfMemory,
    #[error("network error: {0}")]
    NetworkError(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("internal error: {0}")]
    Internal(String),
}

impl AppError {
    pub fn code(&self) -> ErrorCode {
        match self {
            AppError::NotFound(_) => ErrorCode::NotFound,
            AppError::PermissionDenied(_) => ErrorCode::PermissionDenied,
            AppError::ArchiveCorrupt(_) => ErrorCode::ArchiveCorrupt,
            AppError::ArchiveEncrypted => ErrorCode::ArchiveEncrypted,
            AppError::UnsupportedFormat(_) => ErrorCode::UnsupportedFormat,
            AppError::DatabaseBusy => ErrorCode::DatabaseBusy,
            AppError::DatabaseCorrupt(_) => ErrorCode::DatabaseCorrupt,
            AppError::JobConflict(_) => ErrorCode::JobConflict,
            AppError::JobCancelled => ErrorCode::JobCancelled,
            AppError::OutOfMemory => ErrorCode::OutOfMemory,
            AppError::NetworkError(_) => ErrorCode::NetworkError,
            AppError::InvalidInput(_) => ErrorCode::InvalidInput,
            AppError::Json(_) => ErrorCode::InvalidInput,
            AppError::Internal(_) => ErrorCode::Internal,
            AppError::Io(err) => match err.kind() {
                std::io::ErrorKind::NotFound => ErrorCode::NotFound,
                std::io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
                _ => ErrorCode::Internal,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_code_has_i18n_key() {
        for code in ErrorCode::ALL {
            let key = code.message_key();
            assert!(
                key.starts_with("errors."),
                "{code:?} key 必须以 errors. 开头，实际 {key}"
            );
            assert!(
                !key.contains(char::is_whitespace),
                "{code:?} key 不应包含空白"
            );
        }
    }

    #[test]
    fn error_code_keys_from_module_match_mapping() {
        // i18n 常量与 ErrorCode 的映射必须一一对应，避免前端拿到不存在的 key
        assert_eq!(
            ErrorCode::NotFound.message_key(),
            crate::i18n::keys::ERR_NOT_FOUND
        );
        assert_eq!(
            ErrorCode::PermissionDenied.message_key(),
            crate::i18n::keys::ERR_PERMISSION_DENIED
        );
        assert_eq!(
            ErrorCode::ArchiveCorrupt.message_key(),
            crate::i18n::keys::ERR_ARCHIVE_CORRUPT
        );
        assert_eq!(
            ErrorCode::ArchiveEncrypted.message_key(),
            crate::i18n::keys::ERR_ARCHIVE_ENCRYPTED
        );
        assert_eq!(
            ErrorCode::UnsupportedFormat.message_key(),
            crate::i18n::keys::ERR_UNSUPPORTED_FORMAT
        );
        assert_eq!(
            ErrorCode::DatabaseBusy.message_key(),
            crate::i18n::keys::ERR_DATABASE_BUSY
        );
        assert_eq!(
            ErrorCode::DatabaseCorrupt.message_key(),
            crate::i18n::keys::ERR_DATABASE_CORRUPT
        );
        assert_eq!(
            ErrorCode::JobConflict.message_key(),
            crate::i18n::keys::ERR_JOB_CONFLICT
        );
        assert_eq!(
            ErrorCode::JobCancelled.message_key(),
            crate::i18n::keys::ERR_JOB_CANCELLED
        );
        assert_eq!(
            ErrorCode::OutOfMemory.message_key(),
            crate::i18n::keys::ERR_OUT_OF_MEMORY
        );
        assert_eq!(
            ErrorCode::NetworkError.message_key(),
            crate::i18n::keys::ERR_NETWORK
        );
        assert_eq!(
            ErrorCode::InvalidInput.message_key(),
            crate::i18n::keys::ERR_INVALID_INPUT
        );
        assert_eq!(
            ErrorCode::Internal.message_key(),
            crate::i18n::keys::ERR_INTERNAL
        );
    }

    #[test]
    fn retryable_flags_match_policy() {
        // 见 docs/02 第 8 节：可重试的是"暂时性"错误
        for code in [
            ErrorCode::DatabaseBusy,
            ErrorCode::JobConflict,
            ErrorCode::NetworkError,
            ErrorCode::OutOfMemory,
        ] {
            assert!(code.retryable(), "{code:?} 应为可重试");
        }
        for code in [
            ErrorCode::NotFound,
            ErrorCode::PermissionDenied,
            ErrorCode::ArchiveCorrupt,
            ErrorCode::ArchiveEncrypted,
            ErrorCode::UnsupportedFormat,
            ErrorCode::DatabaseCorrupt,
            ErrorCode::JobCancelled,
            ErrorCode::InvalidInput,
            ErrorCode::Internal,
        ] {
            assert!(!code.retryable(), "{code:?} 不应为可重试");
        }
    }

    #[test]
    fn app_error_maps_to_code() {
        assert_eq!(AppError::NotFound("x".into()).code(), ErrorCode::NotFound);
        assert_eq!(
            AppError::ArchiveEncrypted.code(),
            ErrorCode::ArchiveEncrypted
        );
        assert_eq!(
            AppError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "denied"
            ))
            .code(),
            ErrorCode::PermissionDenied
        );
        assert_eq!(
            AppError::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "gone")).code(),
            ErrorCode::NotFound
        );
        assert_eq!(
            AppError::Internal("boom".into()).code(),
            ErrorCode::Internal
        );
    }
}
