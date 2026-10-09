//! ZIP / CBZ 读取（见 `docs/04` 第 3.1 节）。

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::error::ArchiveError;
use crate::filter::{ArchiveFormat, decode_entry_name, is_image_entry, should_skip_entry};
use crate::natural_sort::natural_cmp;
use crate::source::{PageMeta, PageSource};

/// 单页解压后的字节上限（防 zip bomb 与异常文件）。
pub const MAX_PAGE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
struct EntryInfo {
    name: String,
    index: usize,
    uncompressed_size: u64,
    compressed_size: u64,
    /// 该条目是否加密（读页时要走 `by_index_decrypt`；`docs/04` §3.1）。
    encrypted: bool,
}

#[derive(Debug)]
pub struct ZipPageSource {
    path: PathBuf,
    entries: Vec<EntryInfo>,
    archive: Mutex<zip::ZipArchive<File>>,
    max_page_bytes: u64,
    /// 用户密码（只在内存里；`docs/04` §3.2：不落盘、不写日志）。仅在读加密条目时用到。
    password: Option<String>,
}

impl ZipPageSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        Self::open_with_limit_and_password(path, MAX_PAGE_BYTES, None)
    }

    /// 带大小上限的打开方式（测试用小上限验证 `TooLarge`）。
    pub fn open_with_limit(
        path: impl AsRef<Path>,
        max_page_bytes: u64,
    ) -> Result<Self, ArchiveError> {
        Self::open_with_limit_and_password(path, max_page_bytes, None)
    }

    /// 打开加密压缩包（`docs/04` §3.1）：密码缺失或不对时返回 `ArchiveError::Encrypted`。
    pub fn open_with_password(
        path: impl AsRef<Path>,
        password: Option<&str>,
    ) -> Result<Self, ArchiveError> {
        Self::open_with_limit_and_password(path, MAX_PAGE_BYTES, password)
    }

    /// 带大小上限 + 密码的打开方式。
    pub fn open_with_limit_and_password(
        path: impl AsRef<Path>,
        max_page_bytes: u64,
        password: Option<&str>,
    ) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path).map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => ArchiveError::NotFound(path.display().to_string()),
            _ => ArchiveError::Io(err),
        })?;
        let mut archive = zip::ZipArchive::new(file).map_err(|err| map_zip_error(err, None))?;

        let mut entries = Vec::new();
        for index in 0..archive.len() {
            // 列目录只读元数据：`by_index` 在加密条目上直接报「需要密码」，
            // `by_index_raw` 不构造解密器，正好用来列出加密包的条目（元数据一样）。
            let entry = archive
                .by_index_raw(index)
                .map_err(|err| map_zip_error(err, None))?;
            if entry.is_dir() {
                continue;
            }
            let name = decode_entry_name(entry.name(), entry.name_raw());
            if should_skip_entry(&name) || !is_image_entry(&name) {
                continue;
            }
            let size = entry.size();
            if size > max_page_bytes {
                return Err(ArchiveError::TooLarge {
                    size,
                    limit: max_page_bytes,
                });
            }
            entries.push(EntryInfo {
                name,
                index,
                uncompressed_size: size,
                compressed_size: entry.compressed_size(),
                encrypted: entry.encrypted(),
            });
        }

        if entries.is_empty() {
            return Err(ArchiveError::Unsupported(format!(
                "压缩包内没有可读图片: {}",
                path.display()
            )));
        }
        // 加密包：没密码直接报 Encrypted；有密码就立刻验一次（AES 的校验值 / ZipCrypto
        // 的 12 字节头都在构造解密读取器时校验），错密码在「打开」阶段就能回到密码框重试。
        if let Some(entry) = entries.iter().find(|entry| entry.encrypted) {
            let Some(password) = password else {
                return Err(ArchiveError::Encrypted);
            };
            let probe = archive
                .by_index_decrypt(entry.index, password.as_bytes())
                .map_err(|err| map_zip_error(err, None))?;
            drop(probe);
        }
        entries.sort_by(|a, b| natural_cmp(&a.name, &b.name));

        Ok(Self {
            path,
            entries,
            archive: Mutex::new(archive),
            max_page_bytes,
            password: password.map(str::to_string),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl PageSource for ZipPageSource {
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
        let mut archive = self.archive.lock().map_err(|_| ArchiveError::Corrupt {
            page: Some(index + 1),
            detail: "内部锁失效".into(),
        })?;
        let mut file = if entry.encrypted {
            let Some(password) = self.password.as_deref() else {
                return Err(ArchiveError::Encrypted);
            };
            archive.by_index_decrypt(entry.index, password.as_bytes())
        } else {
            archive.by_index(entry.index)
        }
        .map_err(|err| map_zip_error(err, Some(index + 1)))?;

        let mut buffer = Vec::with_capacity(entry.uncompressed_size.min(1 << 20) as usize);
        file.read_to_end(&mut buffer)
            .map_err(|err| ArchiveError::Corrupt {
                page: Some(index + 1),
                detail: err.to_string(),
            })?;
        if buffer.len() as u64 > self.max_page_bytes {
            return Err(ArchiveError::TooLarge {
                size: buffer.len() as u64,
                limit: self.max_page_bytes,
            });
        }
        Ok(buffer)
    }

    fn page_meta(&self, index: usize) -> Option<PageMeta> {
        self.entries.get(index).map(|entry| PageMeta {
            name: entry.name.clone(),
            compressed_size: Some(entry.compressed_size),
            uncompressed_size: Some(entry.uncompressed_size),
            dimension_hint: None,
        })
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Zip
    }
}

/// 把 zip crate 的错误映射到我们的错误模型。
pub fn map_zip_error(error: zip::result::ZipError, index: Option<usize>) -> ArchiveError {
    match error {
        zip::result::ZipError::FileNotFound => ArchiveError::NotFound("压缩包条目不存在".into()),
        zip::result::ZipError::InvalidPassword => ArchiveError::Encrypted,
        zip::result::ZipError::UnsupportedArchive(message) => {
            ArchiveError::Unsupported(message.to_string())
        }
        zip::result::ZipError::Io(err) => match err.kind() {
            std::io::ErrorKind::NotFound => ArchiveError::NotFound(err.to_string()),
            _ => ArchiveError::Io(err),
        },
        other => ArchiveError::Corrupt {
            page: index,
            detail: other.to_string(),
        },
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::io::Write;
    use std::path::Path;

    /// 生成一个测试用 CBZ：包含图片、噪点文件与目录条目。
    pub fn write_cbz(path: &Path, pages: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).expect("创建 zip");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        writer
            .add_directory("__MACOSX/", options)
            .expect("写入目录条目");
        for (name, data) in pages {
            writer.start_file(*name, options).expect("开始条目");
            writer.write_all(data).expect("写条目");
        }
        for junk in [".DS_Store", "notes.txt", "release.nfo"] {
            writer.start_file(junk, options).expect("开始噪声条目");
            writer.write_all(b"junk").expect("写噪声");
        }
        writer
            .start_file("ComicInfo.xml", options)
            .expect("开始元数据");
        writer.write_all(b"<ComicInfo/>").expect("写元数据");
        writer.finish().expect("收尾");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::test_support::write_cbz;

    fn sample(dir: &Path) -> PathBuf {
        let path = dir.join("sample.cbz");
        write_cbz(
            &path,
            &[("10.jpg", b"ten"), ("2.jpg", b"two"), ("1.jpg", b"one")],
        );
        path
    }

    /// 生成 AES 加密的 CBZ（测试在本地写夹具，不提交二进制）。
    fn write_aes_cbz(path: &Path, password: &str, pages: &[(&str, &[u8])]) {
        use std::io::Write;

        let file = std::fs::File::create(path).expect("创建 zip");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .with_aes_encryption(zip::AesMode::Aes256, password);
        for (name, data) in pages {
            writer.start_file(*name, options).expect("开始条目");
            writer.write_all(data).expect("写条目");
        }
        writer.finish().expect("收尾");
    }

    #[test]
    fn lists_image_entries_in_natural_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = ZipPageSource::open(sample(dir.path())).expect("应能打开");
        assert_eq!(source.page_names(), vec!["1.jpg", "2.jpg", "10.jpg"]);
        assert_eq!(source.format(), ArchiveFormat::Zip);
    }

    #[test]
    fn reads_page_bytes_exactly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = ZipPageSource::open(sample(dir.path())).expect("应能打开");
        assert_eq!(source.read_page(0).expect("读第 1 页"), b"one");
        assert_eq!(source.read_page(2).expect("读第 3 页"), b"ten");
    }

    #[test]
    fn page_meta_reports_sizes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = ZipPageSource::open(sample(dir.path())).expect("应能打开");
        let meta = source.page_meta(0).expect("元信息");
        assert_eq!(meta.name, "1.jpg");
        assert_eq!(meta.uncompressed_size, Some(3));
        assert!(meta.compressed_size.is_some());
    }

    #[test]
    fn out_of_range_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = ZipPageSource::open(sample(dir.path())).expect("应能打开");
        let err = source.read_page(7).expect_err("越界");
        assert!(
            matches!(err, ArchiveError::OutOfRange { index: 7, total: 3 }),
            "{err:?}"
        );
    }

    #[test]
    fn missing_file_is_not_found() {
        let err = ZipPageSource::open("/definitely/missing.cbz").expect_err("应报错");
        assert!(matches!(err, ArchiveError::NotFound(_)), "{err:?}");
    }

    #[test]
    fn non_zip_payload_is_corrupt() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fake.cbz");
        std::fs::write(&path, b"this is not a zip file at all").expect("写文件");
        let err = ZipPageSource::open(&path).expect_err("应报错");
        assert!(
            matches!(
                err,
                ArchiveError::Corrupt { .. } | ArchiveError::Unsupported(_)
            ),
            "{err:?}"
        );
    }

    #[test]
    fn truncated_zip_is_corrupt_not_panic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = sample(dir.path());
        let bytes = std::fs::read(&path).expect("读 zip");
        std::fs::write(&path, &bytes[..bytes.len() / 2]).expect("截断写回");
        let err = ZipPageSource::open(&path).expect_err("应报错");
        assert!(
            matches!(
                err,
                ArchiveError::Corrupt { .. } | ArchiveError::Unsupported(_)
            ),
            "{err:?}"
        );
    }

    #[test]
    fn oversized_page_is_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("big.cbz");
        write_cbz(&path, &[("1.jpg", b"0123456789")]);
        let err = ZipPageSource::open_with_limit(&path, 4).expect_err("超过上限");
        assert!(matches!(err, ArchiveError::TooLarge { .. }), "{err:?}");
    }

    #[test]
    fn archive_without_images_is_unsupported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("empty.cbz");
        write_cbz(&path, &[]);
        let err = ZipPageSource::open(&path).expect_err("无图片");
        assert!(matches!(err, ArchiveError::Unsupported(_)), "{err:?}");
    }

    /// 加密 ZIP（`docs/04` §3.1）：无密码 / 错密码 → `Encrypted`；对密码能列出并读页。
    #[test]
    fn aes_encrypted_zip_needs_the_right_password() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("locked.cbz");
        write_aes_cbz(&path, "秘密", &[("1.png", b"one"), ("2.png", b"two")]);

        let err = ZipPageSource::open(&path).expect_err("没有密码应报 Encrypted");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");
        let err = ZipPageSource::open_with_password(&path, Some("错的")).expect_err("错密码");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");

        let source =
            ZipPageSource::open_with_password(&path, Some("秘密")).expect("对密码应能打开");
        assert_eq!(source.page_names(), vec!["1.png", "2.png"]);
        assert_eq!(source.read_page(0).expect("读第 1 页"), b"one");
        assert_eq!(source.read_page(1).expect("读第 2 页"), b"two");
    }

    /// ZipCrypto 夹具（`fixtures/sample-comic-locked.cbz`，口令 `kwcomic`，由
    /// `fixtures/make-encrypted-cbz.py` 生成）：覆盖传统加密路径。
    #[test]
    fn zipcrypto_fixture_decrypts_with_password() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic-locked.cbz");
        let err = ZipPageSource::open(&path).expect_err("没有密码应报 Encrypted");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");
        let err = ZipPageSource::open_with_password(&path, Some("wrong")).expect_err("错密码");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");

        let source =
            ZipPageSource::open_with_password(&path, Some("kwcomic")).expect("对密码应能打开");
        assert_eq!(source.page_names(), vec!["001.png", "002.png"]);
        assert!(!source.read_page(0).expect("读第 1 页").is_empty());
        assert!(!source.read_page(1).expect("读第 2 页").is_empty());
    }

    /// 未加密的包不受多余密码影响（界面只在 `Encrypted` 时才要密码，这里是兜底）。
    #[test]
    fn password_on_plain_zip_is_ignored() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = ZipPageSource::open_with_password(sample(dir.path()), Some("多余的"))
            .expect("未加密包应正常打开");
        assert_eq!(source.page_count(), 3);
    }

    #[test]
    fn supports_plain_zip_with_top_level_folder() {
        use std::io::Write;

        // 常见发布形态：整个漫画放在一个顶层目录里
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("release.zip");
        let file = File::create(&path).expect("创建 zip");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for name in [
            "My Comic/001.jpg",
            "My Comic/002.jpg",
            "My Comic/010.jpg",
            "My Comic/cover.jpg",
        ] {
            writer.start_file(name, options).expect("开始条目");
            writer.write_all(name.as_bytes()).expect("写入");
        }
        writer.finish().expect("收尾");

        let source = ZipPageSource::open(&path).expect("应能打开 .zip");
        assert_eq!(
            source.page_names(),
            vec![
                "My Comic/001.jpg",
                "My Comic/002.jpg",
                "My Comic/010.jpg",
                "My Comic/cover.jpg"
            ],
            "顶层目录内仍应自然排序"
        );
        assert_eq!(source.read_page(2).expect("读第 3 页"), b"My Comic/010.jpg");
    }
}
