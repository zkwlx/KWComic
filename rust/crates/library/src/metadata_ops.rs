//! 漫画元数据的清理（见 `docs/05` LIB-18 的“删除元数据”语义）。
//!
//! 唯一写入方：本模块（`comic_info` 的元数据列）。
//! 消费方：书库应用的右键菜单；`query` 与信息面板读取清空后的结果。
//!
//! 与扫描的关系：我们尚未落地 `edited` 标记（M5 元数据编辑器一起），
//! 因此清空后再次“更新库”若文件内仍有 ComicInfo.xml，元数据会被重新读入。

use crate::error::LibraryError;
use crate::store::LibraryStore;

impl LibraryStore {
    /// 设置漫画类型（0 comic / 1 manga / 2 western / 3 webcomic / 4 yonkoma）。
    pub fn set_metadata_type(&self, comic_id: i64, type_id: i64) -> Result<(), LibraryError> {
        if !(0..=4).contains(&type_id) {
            return Err(LibraryError::Invalid(format!("未知类型: {type_id}")));
        }
        let connection = self.connection()?;
        let affected = connection.execute(
            "UPDATE comic_info SET type = ?1
             WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?2)",
            rusqlite::params![type_id, comic_id],
        )?;
        if affected == 0 {
            return Err(LibraryError::NotFound(format!("漫画 {comic_id}")));
        }
        Ok(())
    }

    /// 清空元数据字段（标题/系列/期号/卷/作者/出版社/年份/类型/摘要）。
    ///
    /// **保留**阅读进度、评分、阅读状态、标签/列表关系与封面设置（票面语义见 LIB-18）。
    pub fn delete_metadata(&self, comic_id: i64) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        let affected = connection.execute(
            "UPDATE comic_info SET
                 title = '', series = '', number = '', volume = '',
                 writer = '', publisher = '', year = NULL, genre = '', summary = '',
                 count = NULL, alternate_series = '', alternate_number = '',
                 alternate_count = NULL, notes = '', penciller = '', inker = '',
                 colorist = '', letterer = '', cover_artist = '', editor = '', type = 0
             WHERE id = (SELECT comic_info_id FROM comic WHERE id = ?1)",
            [comic_id],
        )?;
        if affected == 0 {
            return Err(LibraryError::NotFound(format!("漫画 {comic_id}")));
        }
        tracing::info!(comic_id, "已清空漫画元数据");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeded() -> (tempfile::TempDir, LibraryStore, i64) {
        use std::io::Write;
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = dir.path().join("a.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        writer
            .write_all(
                b"<ComicInfo><Series>Starfall</Series><Number>7</Number><Writer>Smith</Writer><Year>2024</Year></ComicInfo>",
            )
            .expect("元数据");
        // 5 页，便于断言阅读进度不被钳制
        for page in 1..=5 {
            writer
                .start_file(format!("{page:03}.png"), options)
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([10, 20, 30, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("图片");
        }
        writer.finish().expect("收尾");

        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic_id = store.list_comics(1).expect("列表")[0].id;
        (dir, store, comic_id)
    }

    #[test]
    fn clears_metadata_but_keeps_user_state() {
        let (_dir, store, comic_id) = seeded();
        store.set_rating(comic_id, 4.5).expect("评分");
        store.set_progress(comic_id, 3, false).expect("进度");
        let label = store.create_label("待重读", None).expect("标签");
        store
            .set_comic_label(comic_id, label.id, true)
            .expect("打标签");

        store.delete_metadata(comic_id).expect("清空");

        let comic = store.list_comics(1).expect("列表")[0].clone();
        assert_eq!(comic.series, "");
        assert_eq!(comic.number, "");
        assert_eq!(comic.writer, "");
        assert_eq!(comic.year, None);
        assert_eq!(comic.rating, 4.5, "评分应保留");
        assert_eq!(comic.current_page, 3, "进度应保留");
        assert_eq!(
            store.labels_of_comic(comic_id).expect("标签"),
            vec![label.id],
            "标签关系应保留"
        );
    }

    #[test]
    fn sets_and_validates_type() {
        let (_dir, store, comic_id) = seeded();
        store.set_metadata_type(comic_id, 1).expect("设为漫画");
        assert_eq!(store.list_comics(1).expect("列表")[0].type_id, 1);
        assert!(
            store.set_metadata_type(comic_id, 9).is_err(),
            "未知类型应被拒绝"
        );
        store.delete_metadata(comic_id).expect("清空元数据");
        assert_eq!(
            store.list_comics(1).expect("列表")[0].type_id,
            0,
            "清空后回到默认类型"
        );
    }

    #[test]
    fn rejects_unknown_comic() {
        let (_dir, store, _comic_id) = seeded();
        assert!(matches!(
            store.delete_metadata(9_999),
            Err(LibraryError::NotFound(_))
        ));
    }

    #[test]
    fn scan_repopulates_metadata_while_edited_flag_is_missing() {
        let (_dir, store, comic_id) = seeded();
        store.delete_metadata(comic_id).expect("清空");
        // 文件里仍有 ComicInfo.xml，且本轮没有 edited 标记（M5 引入）→ 更新库会重新读入
        let file = std::fs::OpenOptions::new()
            .append(true)
            .open(store.comic_absolute_path(comic_id).expect("路径"))
            .expect("打开");
        drop(file);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("重扫");
        let path = store.comic_absolute_path(comic_id).expect("路径");
        let metadata = crate::metadata::read_metadata(&path).expect("读元数据");
        assert_eq!(metadata.series, "Starfall", "文件元数据仍在");
    }
}
