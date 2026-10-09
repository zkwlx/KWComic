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
    /// 用户密码（只在内存里；`docs/04` §3.3：不落盘、不写日志）。读加密包时用到。
    password: Option<String>,
}

impl SevenZipPageSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        Self::open_with_password(path, None)
    }

    /// 打开加密 7z（`docs/04` §3.3）：密码缺失或不对时返回 `ArchiveError::Encrypted`。
    pub fn open_with_password(
        path: impl AsRef<Path>,
        password: Option<&str>,
    ) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        let password_value = password.map(sevenz_rust2::Password::from);
        let archive = sevenz_rust2::Archive::open_with_password(
            &path,
            password_value
                .as_ref()
                .unwrap_or(&sevenz_rust2::Password::empty()),
        )
        .map_err(map_sevenz_error)?;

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
        // 编码链里有 AES256 = 数据加密（头部加密时上面 `open_with_password` 就失败了）。
        // 列目录不会验数据密码，所以这里读第一页验证一次：错密码在「打开」阶段就报
        // Encrypted，界面能回到密码框重试；未加密的包不受影响（不探测）。
        let encrypted = archive.blocks.iter().any(|block| {
            block.coders.iter().any(|coder| {
                coder.encoder_method_id() == sevenz_rust2::EncoderMethod::ID_AES256_SHA256
            })
        });
        if encrypted {
            let Some(password_value) = &password_value else {
                return Err(ArchiveError::Encrypted);
            };
            // 错密码在 7z 里可能表现成 AES 解出乱码后的解码 IO 错误（不是显式的
            // bad password），所以这条「已确认数据加密」的探测路径上，任何失败都按
            // Encrypted 处理，让界面回到密码框重试。
            read_entry_bytes(&path, password_value, &entries[0].name)
                .map_err(|_| ArchiveError::Encrypted)?;
        }
        Ok(Self {
            path,
            entries,
            password: password.map(str::to_string),
        })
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
        let password = self
            .password
            .as_deref()
            .map(Password::from)
            .unwrap_or_else(Password::empty);
        read_entry_bytes(&self.path, &password, &entry.name)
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

/// 按条目名读出一页（打开阶段的密码探测与读页共用）。
fn read_entry_bytes(path: &Path, password: &Password, name: &str) -> Result<Vec<u8>, ArchiveError> {
    let mut reader = ArchiveReader::open(path, password.clone()).map_err(map_sevenz_error)?;
    reader.read_file(name).map_err(map_sevenz_error)
}

/// 把 sevenz 错误映射到我们的错误模型。
pub fn map_sevenz_error(error: sevenz_rust2::Error) -> ArchiveError {
    match error {
        sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_) => {
            ArchiveError::Encrypted
        }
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

    /// 写一个 AES256 加密的 7z（`encrypt_header` 控制头部是否也加密）。
    fn encrypted_sample(dir: &Path, password: &str, encrypt_header: bool) -> PathBuf {
        use sevenz_rust2::encoder_options::AesEncoderOptions;
        use sevenz_rust2::{ArchiveWriter, EncoderMethod, Password};

        let path = dir.join("locked.cb7");
        let file = std::fs::File::create(&path).expect("创建 7z");
        let mut writer = ArchiveWriter::new(file).expect("writer");
        writer.set_encrypt_header(encrypt_header);
        writer.set_content_methods(vec![
            AesEncoderOptions::new(Password::from(password)).into(),
            EncoderMethod::LZMA2.into(),
        ]);
        for (name, data) in [("2.jpg", &b"two"[..]), ("1.jpg", &b"one"[..])] {
            let entry = ArchiveEntry::new_file(name);
            writer
                .push_archive_entry(entry, Some(std::io::Cursor::new(data.to_vec())))
                .expect("写入条目");
        }
        writer.finish().expect("收尾");
        path
    }

    /// 加密 7z（`docs/04` §3.3）：无密码 / 错密码 → `Encrypted`；对密码能列出并读页。
    #[test]
    fn aes_encrypted_7z_needs_the_right_password() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = encrypted_sample(dir.path(), "秘密", true);

        let err = SevenZipPageSource::open(&path).expect_err("没有密码应报 Encrypted");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");
        let err = SevenZipPageSource::open_with_password(&path, Some("错的")).expect_err("错密码");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");

        let source =
            SevenZipPageSource::open_with_password(&path, Some("秘密")).expect("对密码应能打开");
        assert_eq!(source.page_names(), vec!["1.jpg", "2.jpg"]);
        assert_eq!(source.read_page(0).expect("读第 1 页"), b"one");
        assert_eq!(source.read_page(1).expect("读第 2 页"), b"two");
    }

    /// 只加密数据（头部不加密）的 7z 也要在打开阶段就报 `Encrypted`（列目录不验数据密码）。
    #[test]
    fn data_only_encrypted_7z_is_detected_at_open() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = encrypted_sample(dir.path(), "秘密", false);

        let err = SevenZipPageSource::open(&path).expect_err("数据加密也应报 Encrypted");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");
        let err = SevenZipPageSource::open_with_password(&path, Some("错的")).expect_err("错密码");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");

        let source =
            SevenZipPageSource::open_with_password(&path, Some("秘密")).expect("对密码应能打开");
        assert_eq!(source.read_page(0).expect("读第 1 页"), b"one");
    }
}
