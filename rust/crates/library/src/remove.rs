//! 删除与从库移除（见 `docs/05` LIB-18）。
//!
//! 语义区分（必须保持）：
//! - `delete_comic(comic_id)`：文件移入**系统废纸篓**（可恢复），再删库记录；
//! - `remove_comic(comic_id)`：只删库记录，**不动磁盘文件**。
//!
//! 唯一写入方：本模块（comic 表 + 文件系统）。
//! 消费方：书库应用的右键菜单 / 批量操作。

use crate::error::LibraryError;
use crate::store::LibraryStore;

impl LibraryStore {
    /// 删除到废纸篓 + 移除库记录（废纸篓失败则不删记录，保持一致性）。
    pub fn delete_comic(&self, comic_id: i64) -> Result<(), LibraryError> {
        let path = self.comic_absolute_path(comic_id)?;
        if path.exists() {
            trash::delete(&path)
                .map_err(|err| LibraryError::Invalid(format!("移入废纸篓失败: {err}")))?;
        }
        self.remove_comic(comic_id)
    }

    /// 仅从库中移除（文件保留）。
    pub fn remove_comic(&self, comic_id: i64) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        let affected = connection.execute("DELETE FROM comic WHERE id = ?1", [comic_id])?;
        if affected == 0 {
            return Err(LibraryError::NotFound(format!("漫画 {comic_id}")));
        }
        Ok(())
    }

    /// 漫画在磁盘上的绝对路径（相对库根解析）。
    pub fn comic_absolute_path(&self, comic_id: i64) -> Result<std::path::PathBuf, LibraryError> {
        let connection = self.connection()?;
        let relative: String = connection
            .query_row("SELECT path FROM comic WHERE id = ?1", [comic_id], |row| {
                row.get(0)
            })
            .map_err(|_| LibraryError::NotFound(format!("漫画 {comic_id}")))?;
        Ok(self.root().join(relative))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn seeded() -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for name in ["a.cbz", "b.cbz"] {
            let file = std::fs::File::create(dir.path().join(name)).expect("创建");
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("001.png", zip::write::SimpleFileOptions::default())
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([5, 5, 5, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("写图片");
            writer.finish().expect("收尾");
        }
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        (dir, store)
    }

    #[test]
    fn remove_keeps_file_and_deletes_db_row() {
        let (dir, store) = seeded();
        let comic = store.list_comics(1).expect("列表")[0].clone();

        store.remove_comic(comic.id).expect("移除");

        assert!(
            !dir.path().join(&comic.path).exists() == false,
            "文件应仍在磁盘"
        );
        assert_eq!(store.counts().expect("计数").comics, 1);
        assert!(matches!(
            store.remove_comic(comic.id),
            Err(LibraryError::NotFound(_))
        ));
    }

    #[test]
    fn delete_moves_file_into_trash_and_removes_row() {
        let (dir, store) = seeded();
        let comic = store.list_comics(1).expect("列表")[0].clone();
        let absolute = dir.path().join(&comic.path);

        store.delete_comic(comic.id).expect("删除");

        assert!(!absolute.exists(), "原路径的文件应已被移走");
        assert_eq!(store.counts().expect("计数").comics, 1);
    }

    #[test]
    fn absolute_path_resolves_against_library_root() {
        let (dir, store) = seeded();
        let comic = store.list_comics(1).expect("列表")[0].clone();
        let resolved = store.comic_absolute_path(comic.id).expect("路径");
        assert!(resolved.starts_with(dir.path()));
        assert!(resolved.ends_with(&comic.file_name));
    }
}
