//! 按路径打开漫画：目录、扩展名与文件头嗅探（见 `docs/04` 第 1 节）。

use std::io::Read;
use std::path::Path;

use crate::epub::EpubPageSource;
use crate::error::ArchiveError;
use crate::filter::{ArchiveFormat, format_from_path, sniff_format};
use crate::folder::FolderPageSource;
use crate::rar::RarPageSource;
use crate::sevenz::SevenZipPageSource;
use crate::source::PageSource;
use crate::zip::ZipPageSource;

const SNIFF_BYTES: usize = 16;

/// 打开任意受支持的漫画路径。
pub fn open_path(path: impl AsRef<Path>) -> Result<Box<dyn PageSource>, ArchiveError> {
    open_path_with_fallback_and_password(path, false, None)
}

/// 打开路径；`password` 用于加密 ZIP / RAR / 7Z（`docs/04` §3 的密码流程）。
pub fn open_path_with_password(
    path: impl AsRef<Path>,
    password: Option<&str>,
) -> Result<Box<dyn PageSource>, ArchiveError> {
    open_path_with_fallback_and_password(path, false, password)
}

/// 打开任意受支持的漫画路径，并支持 PDF（`docs/16` P0）。
///
/// - 目录 / ZIP / RAR / 7Z / TAR / EPUB：与 [`open_path`] 相同（`password` 交给加密的 ZIP / RAR / 7Z）；
/// - PDF：返回 [`crate::PdfPageSource`]（`renders_directly() == true`，页没有字节）；
///   `pdfium_library` 为 `None`（没找到动态库）时明确报 `Unsupported`，不静默降级；
///   加密 PDF 传 `password`（`None` 时返回 `ArchiveError::Encrypted`，由调用方去要密码——
///   加密压缩包同理，见 `docs/04` §3 与 §9）。
pub fn open_source_with_pdfium(
    path: impl AsRef<Path>,
    pdfium_library: Option<&Path>,
    password: Option<&str>,
) -> Result<Box<dyn PageSource>, ArchiveError> {
    let path = path.as_ref();
    if crate::filter::is_pdf_path(path) {
        let Some(library) = pdfium_library else {
            return Err(ArchiveError::Unsupported(
                "PDF 需要 pdfium 动态库（没有找到 libpdfium，见 docs/16 P3）".to_string(),
            ));
        };
        return Ok(Box::new(crate::pdf::PdfPageSource::open(
            library, path, password,
        )?));
    }
    open_path_with_password(path, password)
}

/// 打开路径；`external_fallback = true` 时，内置后端失败会退到系统 `7z`/`unrar`（M8-3）。
///
/// 只有 7z / RAR 会在内置失败后尝试外部工具；目录与 ZIP 不会（没有对应的外部依赖需求）。
pub fn open_path_with_fallback(
    path: impl AsRef<Path>,
    external_fallback: bool,
) -> Result<Box<dyn PageSource>, ArchiveError> {
    open_path_with_fallback_and_password(path, external_fallback, None)
}

/// [`open_path_with_fallback`] 的带密码版本（阅读器在密码框拿到密码后走这条）。
pub fn open_path_with_fallback_and_password(
    path: impl AsRef<Path>,
    external_fallback: bool,
    password: Option<&str>,
) -> Result<Box<dyn PageSource>, ArchiveError> {
    let path = path.as_ref();
    if path.is_dir() {
        return Ok(Box::new(FolderPageSource::open(path)?));
    }
    if !path.exists() {
        return Err(ArchiveError::NotFound(path.display().to_string()));
    }

    let format = format_from_path(path).or_else(|| sniff_file(path).ok().flatten());
    if external_fallback {
        if let Some(format) = format {
            if matches!(format, ArchiveFormat::SevenZip | ArchiveFormat::Rar) {
                // 先试内置后端；失败（或该格式内置不支持）再找外部工具
                match open_builtin(path, format, password) {
                    Ok(source) => return Ok(source),
                    Err(builtin_error) => {
                        // 加密包不找外部工具：密码在密码框里输，外部 7z/unrar 只会当交互终端
                        // 或直接失败；把 Encrypted 原样返回，阅读器才能弹密码框重试。
                        if matches!(builtin_error, ArchiveError::Encrypted) {
                            return Err(builtin_error);
                        }
                        let Some(tool) = crate::external::detect(format) else {
                            return Err(builtin_error);
                        };
                        tracing::info!(
                            path = %path.display(),
                            tool = %tool.program.display(),
                            "内置后端失败，改用外部工具解压"
                        );
                        return crate::external::open_external(path, &tool)
                            .map(|source| Box::new(source) as Box<dyn PageSource>)
                            .map_err(|external_error| {
                                tracing::warn!(
                                    %builtin_error,
                                    %external_error,
                                    "内置与外部后端都失败，报外部错误"
                                );
                                external_error
                            });
                    }
                }
            }
        }
    }
    match format {
        Some(
            format @ (ArchiveFormat::Zip
            | ArchiveFormat::SevenZip
            | ArchiveFormat::Rar
            | ArchiveFormat::Epub
            | ArchiveFormat::Tar),
        ) => open_builtin(path, format, password),
        Some(other) => Err(ArchiveError::Unsupported(format!(
            "{} 暂不支持（M1 范围：zip/rar/7z/目录）",
            format_name(other)
        ))),
        None => Err(ArchiveError::Unsupported(format!(
            "无法识别的文件类型: {}",
            path.display()
        ))),
    }
}

/// 内置后端分发。
fn open_builtin(
    path: &Path,
    format: ArchiveFormat,
    password: Option<&str>,
) -> Result<Box<dyn PageSource>, ArchiveError> {
    match format {
        ArchiveFormat::Zip => Ok(Box::new(ZipPageSource::open_with_password(path, password)?)),
        ArchiveFormat::SevenZip => Ok(Box::new(SevenZipPageSource::open_with_password(
            path, password,
        )?)),
        ArchiveFormat::Rar => Ok(Box::new(RarPageSource::open_with_password(path, password)?)),
        ArchiveFormat::Epub => Ok(Box::new(EpubPageSource::open(path)?)),
        ArchiveFormat::Tar => Ok(Box::new(crate::tar::TarPageSource::open(path)?)),
        other => Err(ArchiveError::Unsupported(format!(
            "{} 暂不支持（M1 范围：zip/rar/7z/目录）",
            format_name(other)
        ))),
    }
}

/// 读取文件头并嗅探格式。
pub fn sniff_file(path: &Path) -> std::io::Result<Option<ArchiveFormat>> {
    let mut file = std::fs::File::open(path)?;
    let mut buffer = [0u8; SNIFF_BYTES];
    let read = file.read(&mut buffer)?;
    Ok(sniff_format(&buffer[..read]))
}

fn format_name(format: ArchiveFormat) -> &'static str {
    match format {
        ArchiveFormat::Zip => "zip",
        ArchiveFormat::Rar => "rar",
        ArchiveFormat::SevenZip => "7z",
        ArchiveFormat::Tar => "tar",
        ArchiveFormat::Pdf => "pdf（需要 pdfium 渲染，见 docs/04 第 10 节；当前版本暂不入库）",
        ArchiveFormat::Epub => "epub（P2）",
        ArchiveFormat::Folder => "目录",
        ArchiveFormat::Image => "单图（P2）",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::ArchiveFormat;
    use crate::zip::test_support::write_cbz;

    #[test]
    fn opens_directory_as_comic() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("1.jpg"), b"a").expect("写");
        std::fs::write(dir.path().join("2.jpg"), b"b").expect("写");
        let source = open_path(dir.path()).expect("应能打开");
        assert_eq!(source.page_count(), 2);
        assert_eq!(source.format(), ArchiveFormat::Folder);
    }

    #[test]
    fn opens_cbz() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.cbz");
        write_cbz(&path, &[("1.jpg", b"one")]);
        let source = open_path(&path).expect("应能打开");
        assert_eq!(source.page_count(), 1);
        assert_eq!(source.format(), ArchiveFormat::Zip);
    }

    #[test]
    fn unknown_extension_falls_back_to_sniffing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let disguised = dir.path().join("mystery.bin");
        write_cbz(&disguised, &[("1.jpg", b"one"), ("2.jpg", b"two")]);
        let source = open_path(&disguised).expect("应能识别");
        assert_eq!(source.page_count(), 2);
        assert_eq!(source.format(), ArchiveFormat::Zip);
    }

    /// 密码贯通（`docs/04` §3）：加密 ZIP 走 `open_path_with_password` 时
    /// 没密码 / 错密码 → `Encrypted`，对密码能打开。
    #[test]
    fn encrypted_zip_password_reaches_the_backend() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic-locked.cbz");
        let err = open_path(&path).expect_err("没有密码应报 Encrypted");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");
        let err = open_path_with_password(&path, Some("wrong")).expect_err("错密码");
        assert!(matches!(err, ArchiveError::Encrypted), "{err:?}");

        let source = open_path_with_password(&path, Some("kwcomic")).expect("对密码应能打开");
        assert_eq!(source.page_count(), 2);
        assert_eq!(source.format(), ArchiveFormat::Zip);
    }

    #[test]
    fn missing_path_is_not_found() {
        let err = open_path("/definitely/not/here.cbz").expect_err("应报错");
        assert!(matches!(err, ArchiveError::NotFound(_)), "{err:?}");
    }

    #[test]
    fn unknown_binary_reports_unsupported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("data.bin");
        std::fs::write(&path, b"\x00\x01\x02\x03random").expect("写文件");
        let err = open_path(&path).expect_err("应报错");
        assert!(matches!(err, ArchiveError::Unsupported(_)), "{err:?}");
    }

    #[test]
    fn pdf_is_reported_as_supported_elsewhere() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("book.pdf");
        std::fs::write(&path, b"%PDF-1.7\n").expect("写文件");
        let err = open_path(&path).expect_err("M1 不处理 PDF");
        match err {
            ArchiveError::Unsupported(message) => {
                assert!(
                    message.contains("pdf"),
                    "提示应说明 PDF 由前端渲染: {message}"
                );
            }
            other => panic!("期望 Unsupported，实际 {other:?}"),
        }
    }
}
