//! 标签与阅读列表（见 `docs/05` L8 / LIB-15、LIB-16）。
//!
//! 唯一写入方：本模块（label / comic_label / reading_list / comic_reading_list 四张表）。
//! 消费方：`query`（按标签/列表筛选）与书库应用侧栏。
//!
//! 关联键用 `comic.id`（物理文件），与 `docs/03` 的 `comic_info_id` 差异在 M5 做内容级去重时收敛。

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 标签（带颜色，见 docs/07 的 LabelChip）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub comic_count: u32,
}

/// 阅读列表（用户维护的有序集合）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingList {
    pub id: i64,
    pub name: String,
    pub comic_count: u32,
}

/// 允许的标签颜色（避免用户在 UI 之外塞入任意值时样式被破坏）。
pub const LABEL_COLORS: [&str; 8] = [
    "#E4572E", "#F3A712", "#A8C256", "#2E9E5B", "#2F6FEB", "#8E5BD9", "#D94F8A", "#6B6B70",
];

impl LibraryStore {
    /// 建表（与 `store::migrate` 同批调用）。
    pub fn migrate_taxonomy(&self) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS label (
                 id       INTEGER PRIMARY KEY,
                 name     TEXT NOT NULL UNIQUE,
                 color    TEXT NOT NULL,
                 ordering INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS comic_label (
                 comic_id INTEGER NOT NULL REFERENCES comic(id) ON DELETE CASCADE,
                 label_id INTEGER NOT NULL REFERENCES label(id) ON DELETE CASCADE,
                 PRIMARY KEY (comic_id, label_id)
             );
             CREATE TABLE IF NOT EXISTS reading_list (
                 id       INTEGER PRIMARY KEY,
                 name     TEXT NOT NULL UNIQUE,
                 ordering INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS comic_reading_list (
                 comic_id       INTEGER NOT NULL REFERENCES comic(id) ON DELETE CASCADE,
                 reading_list_id INTEGER NOT NULL REFERENCES reading_list(id) ON DELETE CASCADE,
                 ordering        INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (comic_id, reading_list_id)
             );",
        )?;
        Ok(())
    }

    /// 新建标签；重名报错（颜色从调色板轮换，调用方可指定）。
    pub fn create_label(&self, name: &str, color: Option<&str>) -> Result<Label, LibraryError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LibraryError::Invalid("标签名不能为空".to_string()));
        }
        if name.chars().count() > 64 {
            return Err(LibraryError::Invalid(
                "标签名不能超过 64 个字符".to_string(),
            ));
        }
        let connection = self.connection()?;
        let next: i64 = connection.query_row("SELECT COUNT(*) FROM label", [], |row| row.get(0))?;
        let color = color.unwrap_or(LABEL_COLORS[next as usize % LABEL_COLORS.len()]);
        if !LABEL_COLORS.contains(&color) {
            return Err(LibraryError::Invalid(format!("不允许的标签颜色: {color}")));
        }
        connection.execute(
            "INSERT INTO label (name, color, ordering) VALUES (?1, ?2, ?3)",
            rusqlite::params![name, color, next],
        )?;
        let id = connection.last_insert_rowid();
        Ok(Label {
            id,
            name: name.to_string(),
            color: color.to_string(),
            comic_count: 0,
        })
    }

    pub fn list_labels(&self) -> Result<Vec<Label>, LibraryError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT l.id, l.name, l.color, COUNT(cl.comic_id)
             FROM label l LEFT JOIN comic_label cl ON cl.label_id = l.id
             GROUP BY l.id ORDER BY l.ordering, l.name",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Label {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                comic_count: row.get::<_, i64>(3)? as u32,
            })
        })?;
        let mut labels = Vec::new();
        for row in rows {
            labels.push(row?);
        }
        Ok(labels)
    }

    /// 删除标签（只删标签与关联，不删漫画）。
    pub fn delete_label(&self, label_id: i64) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute("DELETE FROM label WHERE id = ?1", [label_id])?;
        Ok(())
    }

    /// 打标签/取消标签（幂等）。
    pub fn set_comic_label(
        &self,
        comic_id: i64,
        label_id: i64,
        assigned: bool,
    ) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        if assigned {
            connection.execute(
                "INSERT OR IGNORE INTO comic_label (comic_id, label_id) VALUES (?1, ?2)",
                rusqlite::params![comic_id, label_id],
            )?;
        } else {
            connection.execute(
                "DELETE FROM comic_label WHERE comic_id = ?1 AND label_id = ?2",
                rusqlite::params![comic_id, label_id],
            )?;
        }
        Ok(())
    }

    /// 某漫画已打的标签 id 列表（供界面显示勾选态）。
    pub fn labels_of_comic(&self, comic_id: i64) -> Result<Vec<i64>, LibraryError> {
        let connection = self.connection()?;
        let mut statement =
            connection.prepare("SELECT label_id FROM comic_label WHERE comic_id = ?1")?;
        let rows = statement.query_map([comic_id], |row| row.get::<_, i64>(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    }

    pub fn create_reading_list(&self, name: &str) -> Result<ReadingList, LibraryError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LibraryError::Invalid("列表名不能为空".to_string()));
        }
        let connection = self.connection()?;
        let next: i64 =
            connection.query_row("SELECT COUNT(*) FROM reading_list", [], |row| row.get(0))?;
        connection.execute(
            "INSERT INTO reading_list (name, ordering) VALUES (?1, ?2)",
            rusqlite::params![name, next],
        )?;
        Ok(ReadingList {
            id: connection.last_insert_rowid(),
            name: name.to_string(),
            comic_count: 0,
        })
    }

    pub fn list_reading_lists(&self) -> Result<Vec<ReadingList>, LibraryError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT r.id, r.name, COUNT(cr.comic_id)
             FROM reading_list r LEFT JOIN comic_reading_list cr ON cr.reading_list_id = r.id
             GROUP BY r.id ORDER BY r.ordering, r.name",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ReadingList {
                id: row.get(0)?,
                name: row.get(1)?,
                comic_count: row.get::<_, i64>(2)? as u32,
            })
        })?;
        let mut lists = Vec::new();
        for row in rows {
            lists.push(row?);
        }
        Ok(lists)
    }

    pub fn delete_reading_list(&self, list_id: i64) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        connection.execute("DELETE FROM reading_list WHERE id = ?1", [list_id])?;
        Ok(())
    }

    /// 加入/移出阅读列表（追加到末尾；重复加入幂等）。
    pub fn set_comic_in_list(
        &self,
        comic_id: i64,
        list_id: i64,
        included: bool,
    ) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        if included {
            let next: i64 = connection.query_row(
                "SELECT COALESCE(MAX(ordering), -1) + 1 FROM comic_reading_list WHERE reading_list_id = ?1",
                [list_id],
                |row| row.get(0),
            )?;
            connection.execute(
                "INSERT OR IGNORE INTO comic_reading_list (comic_id, reading_list_id, ordering)
                 VALUES (?1, ?2, ?3)",
                rusqlite::params![comic_id, list_id, next],
            )?;
        } else {
            connection.execute(
                "DELETE FROM comic_reading_list WHERE comic_id = ?1 AND reading_list_id = ?2",
                rusqlite::params![comic_id, list_id],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn seeded() -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "a.cbz");
        write_cbz(dir.path(), "b.cbz");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        (dir, store)
    }

    fn write_cbz(dir: &Path, name: &str) {
        use std::io::Write;
        let file = std::fs::File::create(dir.join(name)).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("001.png", zip::write::SimpleFileOptions::default())
            .expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([30, 30, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("写图片");
        writer.finish().expect("收尾");
    }

    #[test]
    fn creates_lists_and_assigns_labels_idempotently() {
        let (_dir, store) = seeded();
        let comics = store.list_comics(0).expect("列表");
        let label = store.create_label("待重读", None).expect("建标签");
        assert!(store.create_label("待重读", None).is_err(), "重名应报错");

        store
            .set_comic_label(comics[0].id, label.id, true)
            .expect("打标签");
        store
            .set_comic_label(comics[0].id, label.id, true)
            .expect("重复打标签应幂等");
        assert_eq!(store.list_labels().expect("标签列表")[0].comic_count, 1);
        assert_eq!(
            store.labels_of_comic(comics[0].id).expect("查询"),
            vec![label.id]
        );

        store
            .set_comic_label(comics[0].id, label.id, false)
            .expect("取消标签");
        assert!(
            !store
                .labels_of_comic(comics[0].id)
                .expect("查询")
                .contains(&label.id)
        );
    }

    #[test]
    fn reading_lists_track_membership() {
        let (_dir, store) = seeded();
        let comics = store.list_comics(0).expect("列表");
        let list = store.create_reading_list("2026 待读").expect("建列表");

        store
            .set_comic_in_list(comics[0].id, list.id, true)
            .expect("加入");
        store
            .set_comic_in_list(comics[1].id, list.id, true)
            .expect("加入");
        assert_eq!(store.list_reading_lists().expect("列表")[0].comic_count, 2);

        store
            .set_comic_in_list(comics[0].id, list.id, false)
            .expect("移出");
        assert_eq!(store.list_reading_lists().expect("列表")[0].comic_count, 1);
    }

    #[test]
    fn rejects_empty_or_oversized_names_and_bad_color() {
        let (_dir, store) = seeded();
        assert!(store.create_label("  ", None).is_err());
        assert!(store.create_label(&"x".repeat(65), None).is_err());
        assert!(store.create_label("颜色非法", Some("#123456")).is_err());
        assert!(store.create_reading_list("").is_err());
    }

    #[test]
    fn deleting_taxonomy_keeps_comics() {
        let (_dir, store) = seeded();
        let comics = store.list_comics(0).expect("列表");
        let label = store.create_label("临时", None).expect("建标签");
        store
            .set_comic_label(comics[0].id, label.id, true)
            .expect("打标签");

        store.delete_label(label.id).expect("删标签");
        assert!(store.list_labels().expect("标签列表").is_empty());
        assert_eq!(store.counts().expect("计数").comics, 2, "漫画不应被删除");
    }
}
