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
    /// 该条目是否加密（读页时要带密码；`docs/04` §3.2）。
    encrypted: bool,
}

#[derive(Debug)]
pub struct RarPageSource {
    path: PathBuf,
    entries: Vec<EntryInfo>,
    /// 用户密码（只在内存里；`docs/04` §3.2：不落盘、不写日志）。仅在读加密条目时用到。
    password: Option<String>,
}

impl RarPageSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        Self::open_with_password(path, None)
    }

    /// 打开加密 RAR（`docs/04` §3.2）：密码缺失或不对时返回 `ArchiveError::Encrypted`。
    pub fn open_with_password(
        path: impl AsRef<Path>,
        password: Option<&str>,
    ) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        if !path.exists() {
            return Err(ArchiveError::NotFound(path.display().to_string()));
        }

        let listing = open_listing(&path, password).map_err(map_unrar_error)?;
        let mut entries = Vec::new();
        for item in listing {
            let header = item.map_err(map_unrar_error)?;
            if header.is_directory() {
                continue;
            }
            let name = header.filename.to_string_lossy().replace('\\', "/");
            if should_skip_entry(&name) || !is_image_entry(&name) {
                continue;
            }
            entries.push(EntryInfo {
                name,
                size: header.unpacked_size,
                encrypted: header.is_encrypted(),
            });
        }

        if entries.is_empty() {
            return Err(ArchiveError::Unsupported(format!(
                "压缩包内没有可读图片: {}",
                path.display()
            )));
        }
        if let Some(entry) = entries.iter().find(|entry| entry.encrypted) {
            let Some(password) = password else {
                return Err(ArchiveError::Encrypted);
            };
            // 立刻验密码：数据加密的 RAR 只列目录不验密码，读一个加密条目才会暴露 BadPassword；
            // 这样错密码在「打开」阶段就报 Encrypted，界面能回到密码框重试。
            drop(read_entry_bytes(&path, Some(password), &entry.name, 1)?);
        }
        entries.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        Ok(Self {
            path,
            entries,
            password: password.map(str::to_string),
        })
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
        let password = if entry.encrypted {
            let Some(password) = self.password.as_deref() else {
                return Err(ArchiveError::Encrypted);
            };
            Some(password)
        } else {
            None
        };
        read_entry_bytes(&self.path, password, &entry.name, index + 1)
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

/// 列目录（加密头 `-hp` 的包需要密码；只加密数据 `-p` 的包不需要）。
fn open_listing<'a>(
    path: &'a Path,
    password: Option<&'a str>,
) -> Result<unrar::OpenArchive<unrar::List, unrar::CursorBeforeHeader>, unrar::error::UnrarError> {
    match password {
        Some(password) => Archive::with_password(path, password).open_for_listing(),
        None => Archive::new(path).open_for_listing(),
    }
}

/// 按条目名找到并读出整页（`page_index` 是 1 起页码，只用于错误信息）。
///
/// `password` 在条目加密时必传（`docs/04` §3.2）；错密码映射成 `Encrypted`，
/// 打开阶段的探测与读页共用这一条路径。
fn read_entry_bytes(
    path: &Path,
    password: Option<&str>,
    name: &str,
    page_index: usize,
) -> Result<Vec<u8>, ArchiveError> {
    let mut archive = match password {
        Some(password) => Archive::with_password(path, password).open_for_processing(),
        None => Archive::new(path).open_for_processing(),
    }
    .map_err(map_unrar_error)?;
    while let Some(header) = archive.read_header().map_err(map_unrar_error)? {
        let matches = header.entry().filename.to_string_lossy().replace('\\', "/") == name;
        if matches {
            let (data, _rest) = header
                .read()
                .map_err(|error| match map_unrar_error(error) {
                    ArchiveError::Corrupt { detail, .. } => ArchiveError::Corrupt {
                        page: Some(page_index),
                        detail,
                    },
                    other => other,
                })?;
            return Ok(data);
        }
        archive = header.skip().map_err(map_unrar_error)?;
    }
    Err(ArchiveError::Corrupt {
        page: Some(page_index),
        detail: format!("条目不存在: {name}"),
    })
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
