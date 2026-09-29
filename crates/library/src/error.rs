//! 书库层错误。

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("库不存在或未初始化: {0}")]
    NotFound(String),
    #[error("参数非法: {0}")]
    Invalid(String),
    #[error("搜索语法错误: {detail}")]
    Search { detail: String },
    #[error("归档错误: {0}")]
    Archive(#[from] comic_archive::ArchiveError),
    #[error("图像错误: {0}")]
    Imaging(#[from] comic_imaging::ImagingError),
    #[error("数据库错误: {0}")]
    Database(String),
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
}

impl From<rusqlite::Error> for LibraryError {
    fn from(value: rusqlite::Error) -> Self {
        LibraryError::Database(value.to_string())
    }
}

impl From<LibraryError> for comic_core::error::AppError {
    fn from(value: LibraryError) -> Self {
        use comic_core::error::AppError;
        match value {
            LibraryError::NotFound(path) => AppError::NotFound(path),
            LibraryError::Invalid(reason) => AppError::InvalidInput(reason),
            LibraryError::Search { detail } => AppError::InvalidInput(detail),
            LibraryError::Archive(err) => err.into(),
            LibraryError::Imaging(err) => err.into(),
            LibraryError::Database(detail) => AppError::DatabaseCorrupt(detail),
            LibraryError::Io(err) => AppError::Io(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comic_core::error::ErrorCode;

    #[test]
    fn maps_to_expected_codes() {
        let cases = [
            (LibraryError::NotFound("x".into()), ErrorCode::NotFound),
            (LibraryError::Invalid("x".into()), ErrorCode::InvalidInput),
            (
                LibraryError::Database("x".into()),
                ErrorCode::DatabaseCorrupt,
            ),
        ];
        for (error, expected) in cases {
            let app: comic_core::error::AppError = error.into();
            assert_eq!(app.code(), expected);
        }
    }
}
