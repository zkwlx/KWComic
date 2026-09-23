//! RAR / CBR 读取（见 `docs/04` 第 3.2 节）。
//!
//! 注意：验证用的 RAR fixture 尚未纳入仓库（无法用纯 Rust 生成 RAR），
//! 因此这里的测试只覆盖错误路径与多卷识别；happy path 依赖后续手工 fixture（见 `docs/09` 第 2 节）。

use std::path::{Path, PathBuf};

use unrar::Archive;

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
pub struct RarPageSource {
    path: PathBuf,
    entries: Vec<EntryInfo>,
}

impl RarPageSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        if !path.exists() {
            return Err(ArchiveError::NotFound(path.display().to_string()));
        }

        let listing = Archive::new(&path)
            .open_for_listing()
            .map_err(map_unrar_error)?;
        let mut entries = Vec::new();
        for item in listing {
            let header = item.map_err(map_unrar_error)?;
            if header.is_directory() {
                continue;
            }
            if header.is_encrypted() {
                return Err(ArchiveError::Encrypted);
            }
            let name = header.filename.to_string_lossy().replace('\\', "/");
            if should_skip_entry(&name) || !is_image_entry(&name) {
                continue;
            }
            entries.push(EntryInfo {
                name,
                size: header.unpacked_size,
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

    /// 多卷 RAR 的首卷路径（例如 `x.part03.rar` → `x.part01.rar`）。
    pub fn first_part(path: impl AsRef<Path>) -> PathBuf {
        let path = path.as_ref();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return path.to_path_buf();
        };
        let lower = name.to_ascii_lowercase();

        // 形式一：name.partNN.rar
        if let Some(prefix) = lower.strip_suffix(".rar") {
            if let Some(index) = prefix.rfind(".part") {
                let digits = &prefix[index + 5..];
                if digits.chars().all(|c| c.is_ascii_digit()) && !digits.is_empty() {
                    let width = digits.len();
                    let first = format!("{}.part{:0width$}.rar", &name[..index], 1, width = width);
                    return path.with_file_name(first);
                }
            }
        }

        // 形式二：name.rNN → name.rar
        if let Some(index) = lower.rfind(".r") {
            let digits = &lower[index + 2..];
            if digits.chars().all(|c| c.is_ascii_digit()) && !digits.is_empty() {
                return path.with_file_name(format!("{}.rar", &name[..index]));
            }
        }
        path.to_path_buf()
    }
}

impl PageSource for RarPageSource {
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

        let mut archive = Archive::new(&self.path)
            .open_for_processing()
            .map_err(map_unrar_error)?;
        while let Some(header) = archive.read_header().map_err(map_unrar_error)? {
            let matches =
                header.entry().filename.to_string_lossy().replace('\\', "/") == entry.name;
            archive = if matches {
                let (data, _rest) = header.read().map_err(|_| ArchiveError::Corrupt {
                    page: Some(index + 1),
                    detail: "读取失败（可能损坏）".into(),
                })?;
                return Ok(data);
            } else {
                header.skip().map_err(map_unrar_error)?
            };
        }
        Err(ArchiveError::Corrupt {
            page: Some(index + 1),
            detail: format!("条目不存在: {}", entry.name),
        })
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
        ArchiveFormat::Rar
    }
}

/// 把 unrar 错误映射到我们的错误模型。
pub fn map_unrar_error(error: unrar::error::UnrarError) -> ArchiveError {
    use unrar::error::{Code, When};
    match error.code {
        Code::EOpen => ArchiveError::NotFound(format!("无法打开 RAR（{:?}）", error.when)),
        Code::BadArchive | Code::UnknownFormat | Code::BadData | Code::ERead => {
            ArchiveError::Corrupt {
                page: None,
                detail: format!("{:?}: {:?}", error.code, error.when),
            }
        }
        Code::MissingPassword | Code::BadPassword => ArchiveError::Encrypted,
        other => {
            let _ = When::Open;
            ArchiveError::Corrupt {
                page: None,
                detail: format!("{other:?}: {:?}", error.when),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_not_found() {
        let err = RarPageSource::open("/definitely/missing.cbr").expect_err("应报错");
        assert!(matches!(err, ArchiveError::NotFound(_)), "{err:?}");
    }

    #[test]
    fn fake_rar_payload_is_corrupt_not_panic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fake.cbr");
        std::fs::write(&path, b"definitely not a rar archive").expect("写文件");
        let err = RarPageSource::open(&path).expect_err("应报错");
        assert!(
            matches!(
                err,
                ArchiveError::Corrupt { .. }
                    | ArchiveError::Unsupported(_)
                    | ArchiveError::Encrypted
            ),
            "{err:?}"
        );
    }

    #[test]
    fn resolves_first_part_of_multipart_archive() {
        assert_eq!(
            RarPageSource::first_part("/comics/run.part03.rar"),
            PathBuf::from("/comics/run.part01.rar")
        );
        assert_eq!(
            RarPageSource::first_part("/comics/run.r07"),
            PathBuf::from("/comics/run.rar")
        );
        assert_eq!(
            RarPageSource::first_part("/comics/single.rar"),
            PathBuf::from("/comics/single.rar")
        );
    }
}
