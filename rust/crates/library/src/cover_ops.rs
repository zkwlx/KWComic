//! 封面管理（见 `docs/05` LIB-22）。
//!
//! 唯一写入方：本模块（`comic_info.cover_page` / `cover_file` 与缩略图文件）。
//! 消费方：书库应用的信息面板与 `cover://` 协议。

use crate::cover::{cover_path, extract_cover_at, write_custom_cover};
use crate::error::LibraryError;
use crate::store::LibraryStore;

impl LibraryStore {
    /// 把第 `page`（1 起）设为封面页并重新生成缩略图。
    pub fn set_cover_page(&self, comic_id: i64, page: u32) -> Result<(), LibraryError> {
        let (relative, hash, _current) = self.comic_file_and_hash(comic_id)?;
        let absolute = self.root().join(&relative);
        extract_cover_at(&absolute, &self.cover_dir(), &hash, page)?;
        self.set_cover_page_record(comic_id, page)?;
        let file = cover_path(&self.cover_dir(), &hash)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string);
        self.set_cover_file(comic_id, file.as_deref())?;
        Ok(())
    }

    /// 用任意图片字节作为封面（自定义封面）。
    pub fn set_custom_cover(&self, comic_id: i64, image_bytes: &[u8]) -> Result<(), LibraryError> {
        let (_relative, hash, _page) = self.comic_file_and_hash(comic_id)?;
        write_custom_cover(&self.cover_dir(), &hash, image_bytes)?;
        let file = cover_path(&self.cover_dir(), &hash)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string);
        self.set_cover_file(comic_id, file.as_deref())?;
        Ok(())
    }

    /// 重置为默认封面（按 `cover_page` 重新生成，默认第 1 页）。
    pub fn reset_cover(&self, comic_id: i64) -> Result<(), LibraryError> {
        let (_relative, _hash, cover_page) = self.comic_file_and_hash(comic_id)?;
        self.set_cover_page(comic_id, cover_page.max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn seeded_with_colored_pages() -> (tempfile::TempDir, LibraryStore, i64) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = dir.path().join("book.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        for (index, color) in [(1u32, [255u8, 0, 0]), (2, [0, 255, 0])] {
            writer
                .start_file(
                    format!("{index:03}.png"),
                    zip::write::SimpleFileOptions::default(),
                )
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(40, 60, image::Rgba([color[0], color[1], color[2], 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("写图片");
        }
        writer.finish().expect("收尾");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic_id = store.list_comics(1).expect("列表")[0].id;
        (dir, store, comic_id)
    }

    #[test]
    fn setting_cover_page_regenerates_thumbnail_from_that_page() {
        let (_dir, store, comic_id) = seeded_with_colored_pages();
        let before = std::fs::read(cover_path(
            &store.cover_dir(),
            &store.comic_file_and_hash(comic_id).expect("hash").1,
        ))
        .expect("读旧封面");

        store.set_cover_page(comic_id, 2).expect("设为第 2 页");

        let (_, hash, page) = store.comic_file_and_hash(comic_id).expect("hash");
        assert_eq!(page, 2, "封面页应更新为 2");
        let after = std::fs::read(cover_path(&store.cover_dir(), &hash)).expect("读新封面");
        assert_ne!(before, after, "封面图应随页变化重新生成");
        assert_eq!(
            store.list_comics(1).expect("列表")[0].cover_page,
            2,
            "查询应返回新的封面页"
        );
    }

    #[test]
    fn custom_cover_overwrites_thumbnail() {
        let (_dir, store, comic_id) = seeded_with_colored_pages();
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(120, 180, image::Rgba([0, 0, 255, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");

        store.set_custom_cover(comic_id, &png).expect("自定义封面");

        let (_, hash, _) = store.comic_file_and_hash(comic_id).expect("hash");
        assert!(
            cover_path(&store.cover_dir(), &hash).exists(),
            "缩略图应存在"
        );
        assert!(
            store.list_comics(1).expect("列表")[0].cover_file.is_some(),
            "库记录应标记有封面"
        );
    }

    #[test]
    fn reset_cover_restores_page_based_thumbnail() {
        let (_dir, store, comic_id) = seeded_with_colored_pages();
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(30, 30, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        store.set_custom_cover(comic_id, &png).expect("自定义封面");

        store.reset_cover(comic_id).expect("重置封面");

        let (_, hash, page) = store.comic_file_and_hash(comic_id).expect("hash");
        assert_eq!(page, 1, "重置后回到第 1 页");
        assert!(cover_path(&store.cover_dir(), &hash).exists());
    }
}
