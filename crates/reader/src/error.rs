//! 阅读器层错误。

use comic_archive::ArchiveError;
use comic_imaging::ImagingError;

#[derive(Debug, thiserror::Error)]
pub enum ReaderError {
    #[error("会话不存在: {0}")]
    SessionNotFound(String),
    #[error("页码越界: {page}（共 {page_count} 页）")]
    PageOutOfRange { page: u32, page_count: u32 },
    #[error("书签槽位非法: {0}（应为 0..=2）")]
    InvalidBookmarkSlot(usize),
    #[error("参数非法: {0}")]
    Invalid(String),
    #[error("归档错误: {0}")]
    Archive(#[from] ArchiveError),
    #[error("图像错误: {0}")]
    Imaging(#[from] ImagingError),
    #[error("状态库错误: {0}")]
    State(String),
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
}

impl From<rusqlite::Error> for ReaderError {
    fn from(value: rusqlite::Error) -> Self {
        ReaderError::State(value.to_string())
    }
}

impl From<ReaderError> for comic_core::error::AppError {
    fn from(value: ReaderError) -> Self {
        use comic_core::error::AppError;
        match value {
            ReaderError::SessionNotFound(id) => AppError::NotFound(format!("会话 {id}")),
            ReaderError::PageOutOfRange { page, page_count } => {
                AppError::InvalidInput(format!("页码 {page} 越界（共 {page_count} 页）"))
            }
            ReaderError::InvalidBookmarkSlot(slot) => {
                AppError::InvalidInput(format!("书签槽位 {slot} 非法"))
            }
            ReaderError::Invalid(reason) => AppError::InvalidInput(reason),
            ReaderError::Archive(err) => err.into(),
            ReaderError::Imaging(err) => err.into(),
            ReaderError::State(detail) => AppError::DatabaseCorrupt(detail),
            ReaderError::Io(err) => AppError::Io(err),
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
            (
                ReaderError::SessionNotFound("x".into()),
                ErrorCode::NotFound,
            ),
            (ReaderError::Invalid("x".into()), ErrorCode::InvalidInput),
            (
                ReaderError::PageOutOfRange {
                    page: 9,
                    page_count: 3,
                },
                ErrorCode::InvalidInput,
            ),
            (ReaderError::InvalidBookmarkSlot(7), ErrorCode::InvalidInput),
            (ReaderError::State("bad".into()), ErrorCode::DatabaseCorrupt),
        ];
        for (error, expected) in cases {
            let app: comic_core::error::AppError = error.into();
            assert_eq!(app.code(), expected);
        }
    }
}
