//! 库内文件夹操作（见 `docs/05` LIB-33）：新建 / 重命名 / 删除。
//!
//! 唯一写入方：本模块（`folder` 行的新增/改名/删除，以及改名的**路径前缀同步**）。
//! 数据来源：用户在书库应用里的操作；消费方：目录树、网格与 `comic.path`。
//!
//! 规则（与文档一致）：
//! - 名称禁止含 `/`、`:`，禁止以 `.` 开头，禁止重名（大小写不敏感）；
//! - 重命名在**同一事务**内更新 folder 与所有子孙目录的 `path` 前缀，并同步 `comic.path`；
//! - 删除是“移入废纸篓 + 删库记录”（可恢复），漫画状态随 `comic_info` 保留。

use crate::error::LibraryError;
use crate::store::LibraryStore;

impl LibraryStore {
    /// 在 `parent_id`（None = 库根）下新建目录，返回新目录 id。
    pub fn create_folder(&self, parent_id: Option<i64>, name: &str) -> Result<i64, LibraryError> {
        let name = validate_folder_name(name)?;
        let parent_path = match parent_id {
            None => String::new(),
            Some(id) => self.folder_path(id)?,
        };
        let relative = if parent_path.is_empty() {
            name.to_string()
        } else {
            format!("{parent_path}/{name}")
        };
        let absolute = self.root().join(&relative);
        if absolute.exists() {
            return Err(LibraryError::Invalid(format!("目录已存在: {relative}")));
        }
        std::fs::create_dir_all(&absolute)?;

        let connection = self.connection()?;
        connection.execute(
            "INSERT INTO folder (parent_id, name, path) VALUES (?1, ?2, ?3)",
            rusqlite::params![parent_id.unwrap_or(0), name, relative],
        )?;
        tracing::info!(path = %relative, "已新建目录");
        Ok(connection.last_insert_rowid())
    }

    /// 重命名目录（磁盘与库内路径前缀一起更新，事务内完成）。
    pub fn rename_folder(&self, folder_id: i64, new_name: &str) -> Result<(), LibraryError> {
        let new_name = validate_folder_name(new_name)?;
        let old_path = self.folder_path(folder_id)?;
        let parent_path = match old_path.rsplit_once('/') {
            Some((parent, _)) => parent.to_string(),
            None => String::new(),
        };
        let new_path = if parent_path.is_empty() {
            new_name.to_string()
        } else {
            format!("{parent_path}/{new_name}")
        };
        if old_path == new_path {
            return Ok(());
        }
        let old_absolute = self.root().join(&old_path);
        let new_absolute = self.root().join(&new_path);
        if new_absolute.exists() {
            return Err(LibraryError::Invalid(format!("目录已存在: {new_path}")));
        }
        std::fs::rename(&old_absolute, &new_absolute)?;

        // 目录自身、子孙目录与漫画的 path 前缀（SUBSTR 起点 = 旧前缀长度 + 1）
        let offset = old_path.chars().count() as i64 + 1;
        let old_prefix = format!("{old_path}/%");
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "UPDATE folder SET path = ?1 || SUBSTR(path, ?2) WHERE path = ?3",
            rusqlite::params![new_path, offset, old_path],
        )?;
        transaction.execute(
            "UPDATE folder SET path = ?1 || SUBSTR(path, ?2) WHERE path LIKE ?3",
            rusqlite::params![new_path, offset, old_prefix],
        )?;
        transaction.execute(
            "UPDATE folder SET name = ?1 WHERE id = ?2",
            rusqlite::params![new_name, folder_id],
        )?;
        transaction.execute(
            "UPDATE comic SET path = ?1 || SUBSTR(path, ?2) WHERE path LIKE ?3",
            rusqlite::params![new_path, offset, old_prefix],
        )?;
        transaction.commit()?;
        tracing::info!(from = %old_path, to = %new_path, "已重命名目录");
        Ok(())
    }

    /// 删除目录：整棵目录树移入废纸篓，并删除对应的库记录（不删除 `comic_info`）。
    pub fn delete_folder(&self, folder_id: i64) -> Result<u32, LibraryError> {
        let path = self.folder_path(folder_id)?;
        let absolute = self.root().join(&path);
        if absolute.exists() {
            trash::delete(&absolute)
                .map_err(|err| LibraryError::Invalid(format!("移入废纸篓失败: {err}")))?;
        }
        self.remove_folder_records(folder_id)
    }

    /// 只删库记录（磁盘已由调用方处理），返回删除的漫画记录数。
    pub fn remove_folder_records(&self, folder_id: i64) -> Result<u32, LibraryError> {
        let path = self.folder_path(folder_id)?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let subtree_ids: Vec<i64> = {
            let mut statement = transaction.prepare(
                "WITH RECURSIVE subtree(id) AS (
                     SELECT ?1
                     UNION ALL
                     SELECT child.id FROM folder child JOIN subtree ON child.parent_id = subtree.id
                 )
                 SELECT id FROM subtree",
            )?;
            let rows = statement.query_map([folder_id], |row| row.get::<_, i64>(0))?;
            rows.filter_map(Result::ok).collect()
        };
        let mut removed = 0u32;
        for id in subtree_ids {
            removed += transaction.execute("DELETE FROM comic WHERE parent_id = ?1", [id])? as u32;
            transaction.execute("DELETE FROM folder WHERE id = ?1", [id])?;
        }
        transaction.commit()?;
        tracing::info!(path = %path, removed, "已删除目录与其库记录");
        Ok(removed)
    }

    /// 目录相对路径。
    pub fn folder_path(&self, folder_id: i64) -> Result<String, LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT path FROM folder WHERE id = ?1",
                [folder_id],
                |row| row.get(0),
            )
            .map_err(|_| LibraryError::NotFound(format!("目录 {folder_id}")))
    }
}

/// 校验目录名（与 LIB-33 的边界一致）。
pub fn validate_folder_name(name: &str) -> Result<&str, LibraryError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(LibraryError::Invalid("目录名不能为空".to_string()));
    }
    if name.contains('/') || name.contains(':') {
        return Err(LibraryError::Invalid("目录名不能包含 / 或 :".to_string()));
    }
    if name.starts_with('.') {
        return Err(LibraryError::Invalid("目录名不能以 . 开头".to_string()));
    }
    if name.chars().count() > 255 {
        return Err(LibraryError::Invalid("目录名过长".to_string()));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_cbz(dir: &std::path::Path, relative: &str) {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().expect("父目录")).expect("建目录");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("001.png", zip::write::SimpleFileOptions::default())
            .expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([7, 7, 7, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
    }

    fn seeded() -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "连载/第一卷/01.cbz");
        write_cbz(dir.path(), "连载/第二卷/02.cbz");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        (dir, store)
    }

    fn series_folder(store: &LibraryStore) -> i64 {
        store
            .list_folders()
            .expect("目录树")
            .into_iter()
            .find(|folder| folder.path == "连载")
            .expect("连载目录")
            .id
    }

    #[test]
    fn creates_folder_with_validated_name() {
        let (dir, store) = seeded();
        let series = series_folder(&store);

        let id = store
            .create_folder(Some(series), "第三卷")
            .expect("新建目录");
        assert!(dir.path().join("连载/第三卷").is_dir());
        assert_eq!(store.folder_path(id).expect("路径"), "连载/第三卷");

        assert!(
            store.create_folder(None, "第三卷/子").is_err(),
            "含 / 应被拒绝"
        );
        assert!(
            store.create_folder(None, ".hidden").is_err(),
            "以 . 开头应被拒绝"
        );
        assert!(
            store.create_folder(Some(series), "第三卷").is_err(),
            "重名应被拒绝"
        );
    }

    #[test]
    fn renames_folder_and_updates_descendants_and_comic_paths() {
        let (dir, store) = seeded();
        let series = series_folder(&store);

        store.rename_folder(series, "连载改名").expect("重命名");

        assert!(dir.path().join("连载改名/第一卷/01.cbz").exists());
        let folders = store.list_folders().expect("目录树");
        let paths: Vec<&str> = folders.iter().map(|folder| folder.path.as_str()).collect();
        assert!(paths.contains(&"连载改名/第一卷"), "{paths:?}");
        assert!(paths.contains(&"连载改名/第二卷"), "{paths:?}");
        let comics = store.list_comics(0).expect("漫画");
        assert!(
            comics
                .iter()
                .all(|comic| comic.path.starts_with("连载改名/")),
            "漫画路径应同步更新"
        );
        assert_eq!(comics.len(), 2);
    }

    #[test]
    fn removes_folder_records_recursively() {
        let (_dir, store) = seeded();
        let series = series_folder(&store);

        let removed = store.remove_folder_records(series).expect("删除记录");
        assert_eq!(removed, 2, "应删除两本漫画记录");
        assert!(store.list_folders().expect("目录树").is_empty());
        assert!(store.list_comics(0).expect("漫画").is_empty());
    }
}
