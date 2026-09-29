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
        // 用户状态随 comic_info 保留；无人引用时清理，避免孤儿记录占着 hash 唯一索引
        connection.execute(
            "DELETE FROM comic_info WHERE id NOT IN (SELECT comic_info_id FROM comic)",
            [],
        )?;
        Ok(())
    }

    /// 批量删除（`delete_file=true` 全部移入废纸篓，否则仅移除记录）。
    pub fn delete_many(&self, comic_ids: &[i64], delete_file: bool) -> Result<u32, LibraryError> {
        let mut affected = 0u32;
        for comic_id in comic_ids {
            let result = if delete_file {
                self.delete_comic(*comic_id)
            } else {
                self.remove_comic(*comic_id)
            };
            match result {
                Ok(()) => affected += 1,
                Err(err) => tracing::warn!(comic_id, error = %err, "批量删除跳过一条"),
            }
        }
        Ok(affected)
    }

    /// 清理缺失记录（删除 `missing = 1` 的库记录；磁盘上没有文件，因此不涉及文件操作）。
    pub fn purge_missing(&self) -> Result<u32, LibraryError> {
        let connection = self.connection()?;
        let affected = connection.execute("DELETE FROM comic WHERE missing = 1", [])?;
        Ok(affected as u32)
    }

    /// 缺失记录数量（界面提示用）。
    pub fn count_missing(&self) -> Result<u32, LibraryError> {
        let connection = self.connection()?;
        let count: i64 =
            connection.query_row("SELECT COUNT(*) FROM comic WHERE missing = 1", [], |row| {
                row.get(0)
            })?;
        Ok(count as u32)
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

        assert!(dir.path().join(&comic.path).exists(), "文件应仍在磁盘");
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
    fn batch_delete_and_purge_missing() {
        let (dir, store) = seeded();
        let comics = store.list_comics(0).expect("列表");
        assert_eq!(comics.len(), 2);

        // 批量「仅移除记录」：文件保留、记录减少
        let removed = store
            .delete_many(&[comics[0].id, comics[1].id], false)
            .expect("批量移除");
        assert_eq!(removed, 2);
        assert_eq!(store.counts().expect("计数").comics, 0);
        assert!(dir.path().join(&comics[0].path).exists(), "文件应保留");

        // 重新扫描后有记录；删除磁盘文件再扫 → missing，可用 purge 清理
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("重扫");
        let files = store.list_comics(0).expect("列表");
        std::fs::remove_file(dir.path().join(&files[0].path)).expect("删文件");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("重扫2");

        assert_eq!(store.count_missing().expect("缺失计数"), 1);
        assert_eq!(store.purge_missing().expect("清理"), 1);
        assert_eq!(store.count_missing().expect("缺失计数"), 0);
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
