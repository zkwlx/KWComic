//! 7Z / CB7 读取（见 `docs/04` 第 3.3 节）。

use std::path::{Path, PathBuf};

use sevenz_rust2::{ArchiveReader, Password};

use crate::error::ArchiveError;
use crate::filter::{ArchiveFormat, is_image_entry, should_skip_entry};
use crate::natural_sort::natural_cmp;
use crate::source::{PageMeta, PageSource};

#[derive(Debug, Clone)]
struct EntryInfo {
    name: String,
    size: u64,
}

#[derive(Debug)]
pub struct SevenZipPageSource {
    path: PathBuf,
    entries: Vec<EntryInfo>,
}

impl SevenZipPageSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        let archive = sevenz_rust2::Archive::open(&path).map_err(map_sevenz_error)?;

        let mut entries = Vec::new();
        for entry in &archive.files {
            if entry.is_directory() {
                continue;
            }
            let name = entry.name().to_string();
            if should_skip_entry(&name) || !is_image_entry(&name) {
                continue;
            }
            entries.push(EntryInfo {
                name,
                size: entry.size(),
            });
        }

        if entries.is_empty() {
            return Err(ArchiveError::Unsupported(format!(
                "压缩包内没有可读图片: {}",
                path.display()
            )));
        }
        entries.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        Ok(Self { path, entries })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl PageSource for SevenZipPageSource {
    fn page_count(&self) -> usize {
        self.entries.len()
    }

    fn page_name(&self, index: usize) -> Option<&str> {
        self.entries.get(index).map(|entry| entry.name.as_str())
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>, ArchiveError> {
        let entry = self.entries.get(index).ok_or(ArchiveError::OutOfRange {
            index,
            total: self.entries.len(),
        })?;
        let mut reader =
            ArchiveReader::open(&self.path, Password::empty()).map_err(map_sevenz_error)?;
        reader.read_file(&entry.name).map_err(map_sevenz_error)
    }

    fn page_meta(&self, index: usize) -> Option<PageMeta> {
        self.entries.get(index).map(|entry| PageMeta {
            name: entry.name.clone(),
            compressed_size: None,
            uncompressed_size: Some(entry.size),
            dimension_hint: None,
        })
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::SevenZip
    }
}

/// 把 sevenz 错误映射到我们的错误模型。
pub fn map_sevenz_error(error: sevenz_rust2::Error) -> ArchiveError {
    match error {
        sevenz_rust2::Error::FileOpen(err, path) => match err.kind() {
            std::io::ErrorKind::NotFound => ArchiveError::NotFound(path),
            _ => ArchiveError::Io(err),
        },
        sevenz_rust2::Error::Io(err, context) => {
            if err.kind() == std::io::ErrorKind::NotFound {
                ArchiveError::NotFound(context.to_string())
            } else {
                ArchiveError::Io(err)
            }
        }
        sevenz_rust2::Error::BadSignature(_) => ArchiveError::Unsupported("不是 7z 文件".into()),
        sevenz_rust2::Error::UnsupportedVersion { major, minor } => {
            ArchiveError::Unsupported(format!("不支持的 7z 版本 {major}.{minor}"))
        }
        sevenz_rust2::Error::ChecksumVerificationFailed => ArchiveError::Corrupt {
            page: None,
            detail: "CRC 校验失败".into(),
        },
        sevenz_rust2::Error::NextHeaderCrcMismatch => ArchiveError::Corrupt {
            page: None,
            detail: "头部 CRC 校验失败".into(),
        },
        other => {
            let detail = other.to_string();
            if detail.to_lowercase().contains("password") {
                ArchiveError::Encrypted
            } else {
                ArchiveError::Corrupt { page: None, detail }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};

    fn sample(dir: &Path) -> PathBuf {
        let path = dir.join("sample.cb7");
        let file = std::fs::File::create(&path).expect("创建 7z");
        let mut writer = ArchiveWriter::new(file).expect("writer");
        for (name, data) in [
            ("2.jpg", &b"two"[..]),
            ("1.jpg", &b"one"[..]),
            ("notes.txt", &b"junk"[..]),
        ] {
            let entry = ArchiveEntry::new_file(name);
            writer
                .push_archive_entry(entry, Some(std::io::Cursor::new(data.to_vec())))
                .expect("写入条目");
        }
        writer.finish().expect("收尾");
        path
    }

    #[test]
    fn lists_images_in_natural_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = SevenZipPageSource::open(sample(dir.path())).expect("应能打开");
        assert_eq!(source.page_names(), vec!["1.jpg", "2.jpg"]);
        assert_eq!(source.format(), ArchiveFormat::SevenZip);
    }

    #[test]
    fn reads_page_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = SevenZipPageSource::open(sample(dir.path())).expect("应能打开");
        assert_eq!(source.read_page(0).expect("读页"), b"one");
        assert_eq!(source.read_page(1).expect("读页"), b"two");
    }

    #[test]
    fn out_of_range_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = SevenZipPageSource::open(sample(dir.path())).expect("应能打开");
        let err = source.read_page(5).expect_err("越界");
        assert!(
            matches!(err, ArchiveError::OutOfRange { index: 5, total: 2 }),
            "{err:?}"
        );
    }

    #[test]
    fn missing_file_is_not_found() {
        let err = SevenZipPageSource::open("/definitely/missing.cb7").expect_err("应报错");
        assert!(matches!(err, ArchiveError::NotFound(_)), "{err:?}");
    }

    #[test]
    fn non_sevenz_payload_is_corrupt() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fake.cb7");
        std::fs::write(&path, b"not a 7z archive").expect("写文件");
        let err = SevenZipPageSource::open(&path).expect_err("应报错");
        assert!(
            matches!(
                err,
                ArchiveError::Corrupt { .. } | ArchiveError::Unsupported(_)
            ),
            "{err:?}"
        );
    }
}
