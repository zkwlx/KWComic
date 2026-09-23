//! 归档层错误（映射到 `comic_core::error::ErrorCode`，见 `docs/04` 第 9 节）。

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("文件不存在: {0}")]
    NotFound(String),
    #[error("不支持的格式: {0}")]
    Unsupported(String),
    #[error("压缩包已加密")]
    Encrypted,
    #[error("压缩包损坏（第 {page:?} 页）: {detail}")]
    Corrupt { page: Option<usize>, detail: String },
    #[error("页码越界: {index}（共 {total} 页）")]
    OutOfRange { index: usize, total: usize },
    #[error("单页过大: {size} 字节（上限 {limit}）")]
    TooLarge { size: u64, limit: u64 },
    #[error("读取超时（超过 {seconds} 秒）")]
    Timeout { seconds: u64 },
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
}

impl From<ArchiveError> for comic_core::error::AppError {
    fn from(value: ArchiveError) -> Self {
        use comic_core::error::AppError;
        match value {
            ArchiveError::NotFound(path) => AppError::NotFound(path),
            ArchiveError::Unsupported(what) => AppError::UnsupportedFormat(what),
            ArchiveError::Encrypted => AppError::ArchiveEncrypted,
            ArchiveError::Corrupt { page, detail } => {
                AppError::ArchiveCorrupt(format!("page={page:?}: {detail}"))
            }
            ArchiveError::OutOfRange { index, total } => {
                AppError::InvalidInput(format!("页码 {index} 越界（共 {total} 页）"))
            }
            ArchiveError::TooLarge { size, limit } => {
                AppError::ArchiveCorrupt(format!("单页 {size} 字节超过上限 {limit}"))
            }
            ArchiveError::Timeout { seconds } => {
                AppError::ArchiveCorrupt(format!("读取超时（>{seconds}s）"))
            }
            ArchiveError::Io(err) => AppError::Io(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comic_core::error::ErrorCode;

    #[test]
    fn maps_to_expected_error_codes() {
        let cases = [
            (ArchiveError::NotFound("x".into()), ErrorCode::NotFound),
            (
                ArchiveError::Unsupported("x".into()),
                ErrorCode::UnsupportedFormat,
            ),
            (ArchiveError::Encrypted, ErrorCode::ArchiveEncrypted),
            (
                ArchiveError::Corrupt {
                    page: Some(3),
                    detail: "crc".into(),
                },
                ErrorCode::ArchiveCorrupt,
            ),
            (
                ArchiveError::OutOfRange { index: 9, total: 3 },
                ErrorCode::InvalidInput,
            ),
            (
                ArchiveError::TooLarge { size: 10, limit: 1 },
                ErrorCode::ArchiveCorrupt,
            ),
            (
                ArchiveError::Timeout { seconds: 10 },
                ErrorCode::ArchiveCorrupt,
            ),
            (
                ArchiveError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "no",
                )),
                ErrorCode::PermissionDenied,
            ),
        ];
        for (error, expected) in cases {
            let app: comic_core::error::AppError = error.into();
            assert_eq!(app.code(), expected);
        }
    }
}
