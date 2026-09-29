//! 目录即漫画（见 `docs/04` 第 3.5 节）。

use std::path::{Path, PathBuf};

use crate::error::ArchiveError;
use crate::filter::ArchiveFormat;
use crate::source::{PageMeta, PageSource};

#[derive(Debug, Clone)]
pub struct FolderPageSource {
    root: PathBuf,
    pages: Vec<PathBuf>,
}

impl FolderPageSource {
    /// 打开目录；只扫描直接子项并应用过滤规则，按自然序排序。
    pub fn open(root: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        let root = root.as_ref().to_path_buf();
        if !root.is_dir() {
            return Err(ArchiveError::NotFound(root.display().to_string()));
        }

        let mut pages = Vec::new();
        let entries = std::fs::read_dir(&root)?;
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if !entry.file_type()?.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if crate::filter::should_skip_entry(name) || !crate::filter::is_image_entry(name) {
                continue;
            }
            pages.push(path);
        }

        if pages.is_empty() {
            return Err(ArchiveError::Unsupported(format!(
                "目录不包含可读图片: {}",
                root.display()
            )));
        }

        crate::natural_sort::natural_sort_by(&mut pages, |path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_string()
        });

        Ok(Self { root, pages })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl PageSource for FolderPageSource {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_name(&self, index: usize) -> Option<&str> {
        self.pages
            .get(index)
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>, ArchiveError> {
        let path = self.pages.get(index).ok_or(ArchiveError::OutOfRange {
            index,
            total: self.pages.len(),
        })?;
        Ok(std::fs::read(path)?)
    }

    fn page_meta(&self, index: usize) -> Option<PageMeta> {
        let path = self.pages.get(index)?;
        let metadata = std::fs::metadata(path).ok();
        let dimension_hint = image::image_dimensions(path).ok();
        Some(PageMeta {
            name: self.page_name(index)?.to_string(),
            compressed_size: None,
            uncompressed_size: metadata.map(|meta| meta.len()),
            dimension_hint,
        })
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Folder
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_dir(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in files {
            let path = dir.path().join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("建目录");
            }
            fs::write(&path, b"data").expect("写文件");
        }
        dir
    }

    #[test]
    fn lists_images_in_natural_order_and_skips_junk() {
        let dir = make_dir(&[
            "10.jpg",
            "2.jpg",
            "1.jpg",
            ".hidden.jpg",
            "notes.txt",
            ".DS_Store",
            "__MACOSX/9.jpg",
            "cover.png",
        ]);
        let source = FolderPageSource::open(dir.path()).expect("应能打开");
        assert_eq!(
            source.page_names(),
            vec!["1.jpg", "2.jpg", "10.jpg", "cover.png"]
        );
    }

    #[test]
    fn ignores_nested_directories() {
        let dir = make_dir(&["1.jpg", "sub/2.jpg", "sub/3.jpg"]);
        let source = FolderPageSource::open(dir.path()).expect("应能打开");
        assert_eq!(source.page_count(), 1);
        assert_eq!(source.page_names(), vec!["1.jpg"]);
    }

    #[test]
    fn empty_directory_reports_unsupported() {
        let dir = make_dir(&["notes.txt"]);
        let err = FolderPageSource::open(dir.path()).expect_err("无图片应报错");
        assert!(matches!(err, ArchiveError::Unsupported(_)), "{err:?}");
    }

    #[test]
    fn missing_directory_reports_not_found() {
        let err = FolderPageSource::open("/definitely/not/here").expect_err("应报错");
        assert!(matches!(err, ArchiveError::NotFound(_)), "{err:?}");
    }

    #[test]
    fn reads_page_bytes_and_meta() {
        let dir = make_dir(&["1.jpg"]);
        let source = FolderPageSource::open(dir.path()).expect("应能打开");
        assert_eq!(source.read_page(0).expect("读取失败"), b"data");
        let meta = source.page_meta(0).expect("应有元信息");
        assert_eq!(meta.name, "1.jpg");
        assert_eq!(meta.uncompressed_size, Some(4));
        assert_eq!(source.format(), ArchiveFormat::Folder);
    }

    #[test]
    fn out_of_range_page_reports_error() {
        let dir = make_dir(&["1.jpg"]);
        let source = FolderPageSource::open(dir.path()).expect("应能打开");
        let err = source.read_page(5).expect_err("越界");
        assert!(
            matches!(err, ArchiveError::OutOfRange { index: 5, total: 1 }),
            "{err:?}"
        );
    }
}
