//! EPUB（图片型 / 固定版式）读取（见 `docs/04` 第 11 节）。
//!
//! 只支持两类：固定版式（每页 XHTML 内嵌整页图片）与图片型 EPUB（spine 每项就是一张图）。
//! 可重排文本的普通电子书返回 `Unsupported`，并给出明确原因。
//!
//! 数据来源：EPUB（ZIP 容器）内的 `META-INF/container.xml` → OPF → spine。
//! 消费方：`open_path` 分发与上层图像管线（页序与其它格式一致）。

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::error::ArchiveError;
use crate::filter::ArchiveFormat;
use crate::source::{PageMeta, PageSource};

#[derive(Debug, Clone)]
struct EntryInfo {
    name: String,
    index: usize,
}

#[derive(Debug)]
pub struct EpubPageSource {
    path: PathBuf,
    entries: Vec<EntryInfo>,
    archive: Mutex<zip::ZipArchive<File>>,
}

impl EpubPageSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path).map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => ArchiveError::NotFound(path.display().to_string()),
            _ => ArchiveError::Io(err),
        })?;
        let mut archive = zip::ZipArchive::new(file).map_err(map_zip_error)?;

        let container = read_entry(&mut archive, "META-INF/container.xml")
            .ok_or_else(|| ArchiveError::Unsupported("EPUB 缺少 container.xml".to_string()))?;
        let opf_path = attribute_value(&container, "full-path").ok_or_else(|| {
            ArchiveError::Unsupported("container.xml 未指定 OPF 路径".to_string())
        })?;
        let opf = read_entry(&mut archive, &opf_path).ok_or_else(|| ArchiveError::Corrupt {
            page: None,
            detail: "OPF 文件缺失".to_string(),
        })?;

        let opf_dir = Path::new(&opf_path)
            .parent()
            .map(|dir| dir.to_string_lossy().to_string())
            .unwrap_or_default();

        // 可重排文本的电子书明确拒绝
        if opf.to_lowercase().contains("reflowable") {
            return Err(ArchiveError::Unsupported(
                "这是可重排文本的 EPUB（非漫画型），暂不支持".to_string(),
            ));
        }

        let manifest = parse_manifest(&opf);
        let spine = parse_spine(&opf);
        if spine.is_empty() {
            return Err(ArchiveError::Unsupported("EPUB spine 为空".to_string()));
        }

        // spine → 每页图片路径
        let mut names: Vec<String> = Vec::new();
        for idref in &spine {
            let Some(href) = manifest.get(idref) else {
                continue;
            };
            let item_path = join_path(&opf_dir, href);
            if crate::filter::is_image_entry(&item_path) {
                names.push(item_path);
                continue;
            }
            // XHTML：取其中第一张图片
            if let Some(xhtml) = read_entry(&mut archive, &item_path) {
                if let Some(image_src) = first_image_reference(&xhtml) {
                    names.push(join_path(&opf_dir, &image_src));
                }
            }
        }

        if names.is_empty() {
            return Err(ArchiveError::Unsupported(
                "EPUB 内没有可读页面（没有图片型内容）".to_string(),
            ));
        }

        // 建立 路径 → zip 索引 映射
        let mut index_by_name: HashMap<String, usize> = HashMap::new();
        for index in 0..archive.len() {
            if let Ok(entry) = archive.by_index_raw(index) {
                index_by_name.insert(normalize(entry.name()), index);
            }
        }
        let mut entries = Vec::new();
        for name in names {
            if let Some(index) = index_by_name.get(&normalize(&name)) {
                entries.push(EntryInfo {
                    name,
                    index: *index,
                });
            }
        }
        if entries.is_empty() {
            return Err(ArchiveError::Unsupported("EPUB 页面条目缺失".to_string()));
        }

        Ok(Self {
            path,
            entries,
            archive: Mutex::new(archive),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl PageSource for EpubPageSource {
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
        let mut file = archive.by_index(entry.index).map_err(map_zip_error)?;
        let mut buffer = Vec::new();
        file.read_to_end(&mut buffer)
            .map_err(|err| ArchiveError::Corrupt {
                page: Some(index + 1),
                detail: err.to_string(),
            })?;
        Ok(buffer)
    }

    fn page_meta(&self, index: usize) -> Option<PageMeta> {
        self.entries.get(index).map(|entry| PageMeta {
            name: entry.name.clone(),
            compressed_size: None,
            uncompressed_size: None,
            dimension_hint: None,
        })
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Epub
    }
}

fn map_zip_error(error: zip::result::ZipError) -> ArchiveError {
    match error {
        zip::result::ZipError::InvalidPassword => ArchiveError::Encrypted,
        zip::result::ZipError::UnsupportedArchive(message) => {
            ArchiveError::Unsupported(message.to_string())
        }
        other => ArchiveError::Corrupt {
            page: None,
            detail: other.to_string(),
        },
    }
}

fn read_entry<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

/// 取 XML 属性（大小写不敏感，值可为单/双引号）。
fn attribute_value(xml: &str, attribute: &str) -> Option<String> {
    let lower = xml.to_lowercase();
    let needle = format!("{}=\"", attribute.to_lowercase());
    if let Some(start) = lower.find(&needle) {
        let value_start = start + needle.len();
        let rest = &xml[value_start..];
        return rest.find('"').map(|end| rest[..end].to_string());
    }
    let needle = format!("{}='", attribute.to_lowercase());
    let start = lower.find(&needle)?;
    let value_start = start + needle.len();
    let rest = &xml[value_start..];
    rest.find('\'').map(|end| rest[..end].to_string())
}

/// OPF manifest：id → href。
fn parse_manifest(opf: &str) -> HashMap<String, String> {
    let mut manifest = HashMap::new();
    for item in opf.split("<item ").skip(1) {
        let tag = item.split('>').next().unwrap_or_default();
        if let (Some(id), Some(href)) = (attribute_value(tag, "id"), attribute_value(tag, "href")) {
            manifest.insert(id, href);
        }
    }
    manifest
}

/// OPF spine：itemref 的 idref 顺序。
fn parse_spine(opf: &str) -> Vec<String> {
    opf.split("<itemref ")
        .skip(1)
        .filter_map(|item| attribute_value(item, "idref"))
        .collect()
}

/// XHTML 中第一张图片（<img src> 或 <image xlink:href>）。
pub fn first_image_reference(xhtml: &str) -> Option<String> {
    attribute_value(xhtml, "src").or_else(|| attribute_value(xhtml, "xlink:href"))
}

/// 拼接 OPF 目录与相对路径，并归一化 `./` 与 `../`。
fn join_path(base: &str, relative: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let combined = if relative.starts_with('/') {
        relative.trim_start_matches('/').to_string()
    } else if base.is_empty() {
        relative.to_string()
    } else {
        format!("{base}/{relative}")
    };
    for part in combined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other.to_string()),
        }
    }
    parts.join("/")
}

fn normalize(name: &str) -> String {
    name.trim_start_matches("./").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let mut buffer = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba(color))
            .write_to(
                &mut std::io::Cursor::new(&mut buffer),
                image::ImageFormat::Png,
            )
            .expect("编码 PNG");
        buffer
    }

    /// 生成一个图片型 EPUB（两页）。
    fn write_epub(dir: &Path, name: &str, layout: &str, pages: usize) -> PathBuf {
        let path = dir.join(name);
        let file = std::fs::File::create(&path).expect("创建 epub");
        let mut writer = zip::ZipWriter::new(file);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let deflated = zip::write::SimpleFileOptions::default();

        writer.start_file("mimetype", stored).expect("mimetype");
        writer
            .write_all(b"application/epub+zip")
            .expect("写 mimetype");
        writer
            .start_file("META-INF/container.xml", deflated)
            .expect("container");
        writer
            .write_all(
                br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
            )
            .expect("写 container");

        let mut manifest = String::new();
        let mut spine = String::new();
        for page in 1..=pages {
            manifest.push_str(&format!(
                r#"<item id="img{page}" href="images/{page:03}.png" media-type="image/png"/><item id="page{page}" href="page{page}.xhtml" media-type="application/xhtml+xml"/>"#
            ));
            spine.push_str(&format!(r#"<itemref idref="page{page}"/>"#));
        }
        let opf = format!(
            r#"<?xml version="1.0"?><package><metadata><meta property="rendition:layout">{layout}</meta></metadata><manifest>{manifest}</manifest><spine>{spine}</spine></package>"#
        );
        writer
            .start_file("OEBPS/content.opf", deflated)
            .expect("opf");
        writer.write_all(opf.as_bytes()).expect("写 opf");

        for page in 1..=pages {
            writer
                .start_file(format!("OEBPS/page{page}.xhtml"), deflated)
                .expect("xhtml");
            writer
                .write_all(
                    format!(r#"<html><body><img src="images/{page:03}.png"/></body></html>"#)
                        .as_bytes(),
                )
                .expect("写 xhtml");
            writer
                .start_file(format!("OEBPS/images/{page:03}.png"), deflated)
                .expect("图片");
            writer
                .write_all(&png(20, 30, [page as u8 * 40, 90, 120, 255]))
                .expect("写图片");
        }
        writer.finish().expect("收尾");
        path
    }

    #[test]
    fn reads_fixed_layout_epub_pages_in_spine_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let epub = write_epub(dir.path(), "comic.epub", "pre-paginated", 3);

        let source = EpubPageSource::open(&epub).expect("应能打开");
        assert_eq!(source.page_count(), 3);
        assert_eq!(source.format(), ArchiveFormat::Epub);
        assert_eq!(source.page_name(0), Some("OEBPS/images/001.png"));
        assert!(!source.read_page(1).expect("读第 2 页").is_empty());
    }

    #[test]
    fn rejects_reflowable_epub_with_clear_reason() {
        let dir = tempfile::tempdir().expect("tempdir");
        let epub = write_epub(dir.path(), "novel.epub", "reflowable", 2);
        let err = EpubPageSource::open(&epub).expect_err("应拒绝");
        match err {
            ArchiveError::Unsupported(message) => {
                assert!(message.contains("可重排"), "提示应说明原因: {message}");
            }
            other => panic!("期望 Unsupported，实际 {other:?}"),
        }
    }

    #[test]
    fn rejects_epub_without_container() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("broken.epub");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("something.txt", zip::write::SimpleFileOptions::default())
            .expect("条目");
        writer.write_all(b"nope").expect("写入");
        writer.finish().expect("收尾");

        let err = EpubPageSource::open(&path).expect_err("应报错");
        assert!(matches!(err, ArchiveError::Unsupported(_)), "{err:?}");
    }

    #[test]
    fn path_joining_normalizes_relative_segments() {
        assert_eq!(join_path("OEBPS", "images/001.png"), "OEBPS/images/001.png");
        assert_eq!(join_path("OEBPS", "../images/001.png"), "images/001.png");
        assert_eq!(join_path("", "./001.png"), "001.png");
    }
}
