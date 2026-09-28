//! 页面/封面读取服务（M7-2）：把「一页图从哪来」从传输层剥离出来。
//!
//! 数据来源：库内元数据（封面缓存文件、漫画文件路径）+ `comic-archive` 的页读取。
//! 唯一写入方：无（只读；封面缓存由扫描阶段生成）。
//! 消费方：书库应用的 `cover://` 协议、M7 的 HTTP 服务器（后续 WebUI 阅读器也走这里）。

use std::path::PathBuf;
use std::sync::Arc;

use comic_imaging::{
    FitMode, OutputFormat, ResizeAlgorithm, decode, encode_image, fit_size, resize_to,
};
use comic_library_core::{LibraryError, LibraryStore};

/// 重新编码时的 JPEG 质量（页面交付用，和封面缩略图分开调）。
const PAGE_JPEG_QUALITY: u8 = 88;
/// 请求宽度上限（防止有人拿 `?width=100000` 把服务器打满）。
pub const MAX_PAGE_WIDTH: u32 = 4_096;

/// 一张可直接写进 HTTP 响应 / 协议的图片。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedImage {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

/// 页面与封面读取（持有库句柄，可在多个请求间共享）。
#[derive(Clone)]
pub struct PageService {
    store: Arc<LibraryStore>,
}

impl PageService {
    pub fn new(store: Arc<LibraryStore>) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &Arc<LibraryStore> {
        &self.store
    }

    /// 封面缩略图（扫描阶段写进缓存目录的 JPEG）。
    pub fn cover(&self, comic_id: i64) -> Result<RenderedImage, LibraryError> {
        let cover_file: Option<String> = {
            let connection = self.store.connection()?;
            connection
                .query_row(
                    "SELECT ci.cover_file FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
                     WHERE c.id = ?1",
                    [comic_id],
                    |row| row.get(0),
                )
                .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))?
        };
        let Some(cover_file) = cover_file else {
            return Err(LibraryError::NotFound(format!(
                "漫画 {comic_id} 还没有封面"
            )));
        };
        let bytes = std::fs::read(self.store.cover_dir().join(cover_file))?;
        Ok(RenderedImage {
            bytes,
            content_type: "image/jpeg",
        })
    }

    /// 页数（避免调用方为了读一页先自己数一遍）。
    pub fn page_count(&self, comic_id: i64) -> Result<u32, LibraryError> {
        let connection = self.store.connection()?;
        connection
            .query_row(
                "SELECT ci.num_pages FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
                 WHERE c.id = ?1",
                [comic_id],
                |row| row.get::<_, Option<i64>>(0),
            )
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))?
            .map(|pages| pages.max(0) as u32)
            .ok_or_else(|| LibraryError::Invalid(format!("漫画 {comic_id} 还没统计页数")))
    }

    /// 第 `index` 页（0 起）。`max_width = None` 表示原样返回（不解码、不重编码）。
    pub fn page(
        &self,
        comic_id: i64,
        index: u32,
        max_width: Option<u32>,
    ) -> Result<RenderedImage, LibraryError> {
        let path = self.comic_path(comic_id)?;
        let source = comic_archive::open_path(&path)?;
        let page_count = source.page_count() as u32;
        if index >= page_count {
            return Err(LibraryError::NotFound(format!(
                "第 {} 页不存在（共 {page_count} 页）",
                index + 1
            )));
        }
        let bytes = source.read_page(index as usize)?;
        let Some(max_width) = max_width else {
            return Ok(RenderedImage {
                content_type: detect_content_type(&bytes),
                bytes,
            });
        };
        let max_width = max_width.clamp(64, MAX_PAGE_WIDTH);
        let mut image = decode(&bytes)?.image;
        let target = fit_size(
            (image.width(), image.height()),
            (max_width, u32::MAX),
            FitMode::Contain,
            false,
        );
        if (image.width(), image.height()) != target {
            image = resize_to(&image, target, ResizeAlgorithm::Lanczos3)?;
        }
        let encoded = encode_image(&image, OutputFormat::Jpeg, PAGE_JPEG_QUALITY)?;
        Ok(RenderedImage {
            bytes: encoded,
            content_type: "image/jpeg",
        })
    }

    /// 漫画在磁盘上的绝对路径。
    pub fn comic_path(&self, comic_id: i64) -> Result<PathBuf, LibraryError> {
        let relative: String = {
            let connection = self.store.connection()?;
            connection
                .query_row("SELECT path FROM comic WHERE id = ?1", [comic_id], |row| {
                    row.get(0)
                })
                .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))?
        };
        Ok(self.store.root().join(relative))
    }
}

/// 按魔数判断图片类型（原样交付时用；认不出来交给 `image` 解码后重编码）。
pub fn detect_content_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn seeded() -> (tempfile::TempDir, Arc<LibraryStore>, i64) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = dir.path().join("book.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, color) in [
            ("001.png", [10u8, 20, 30, 255]),
            ("002.png", [200, 100, 50, 255]),
        ] {
            writer.start_file(name, options).expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(20, 30, image::Rgba(color))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("图片");
        }
        writer.finish().expect("收尾");
        comic_library_core::scan_library(&store, comic_library_core::ScanOptions::default())
            .expect("扫描");
        let comic_id = store.list_comics(1).expect("列表")[0].id;
        (dir, Arc::new(store), comic_id)
    }

    #[test]
    fn cover_and_page_are_served_and_out_of_range_is_rejected() {
        let (_dir, store, comic_id) = seeded();
        let service = PageService::new(store);
        let cover = service.cover(comic_id).expect("封面");
        assert_eq!(cover.content_type, "image/jpeg");
        assert!(!cover.bytes.is_empty());

        // 原样交付：PNG 字节与类型
        let page = service.page(comic_id, 0, None).expect("第 1 页");
        assert_eq!(page.content_type, "image/png");
        assert_eq!(&page.bytes[1..4], b"PNG");

        // 指定宽度 → 重编码为 JPEG 且宽度受限
        let resized = service.page(comic_id, 1, Some(10)).expect("缩放页");
        assert_eq!(resized.content_type, "image/jpeg");
        let decoded = decode(&resized.bytes).expect("解码").image;
        assert!(
            decoded.width() <= 64,
            "宽度被钳到下限 64：{}",
            decoded.width()
        );

        assert!(matches!(
            service.page(comic_id, 9, None),
            Err(LibraryError::NotFound(_))
        ));
        assert_eq!(service.page_count(comic_id).expect("页数"), 2);
        assert_eq!(
            service
                .comic_path(comic_id)
                .expect("路径")
                .file_name()
                .unwrap(),
            "book.cbz"
        );
    }

    #[test]
    fn detect_content_type_reads_magic_bytes() {
        assert_eq!(
            detect_content_type(&[0x89, b'P', b'N', b'G', 0]),
            "image/png"
        );
        assert_eq!(detect_content_type(&[0xFF, 0xD8, 0xFF]), "image/jpeg");
        assert_eq!(detect_content_type(b"GIF89a"), "image/gif");
        assert_eq!(detect_content_type(b"RIFF____WEBPVP8 "), "image/webp");
        assert_eq!(
            detect_content_type(b"not an image"),
            "application/octet-stream"
        );
    }
}
