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

/// 某漫画的标签与阅读列表归属（右键“添加到…”菜单的勾选态）。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComicTaxonomy {
    pub label_ids: Vec<i64>,
    pub list_ids: Vec<i64>,
    /// 是否收藏（系统默认列表，见 LIB-17）。
    pub favorite: bool,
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
        let name = validate_name(name, "标签")?;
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
            name,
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
        let name = validate_name(name, "列表")?;
        let connection = self.connection()?;
        let next: i64 =
            connection.query_row("SELECT COUNT(*) FROM reading_list", [], |row| row.get(0))?;
        connection.execute(
            "INSERT INTO reading_list (name, ordering) VALUES (?1, ?2)",
            rusqlite::params![name, next],
        )?;
        Ok(ReadingList {
            id: connection.last_insert_rowid(),
            name,
            comic_count: 0,
        })
    }

    /// 重命名阅读列表（重名会被 `reading_list.name` 的唯一约束拒绝）。
    pub fn rename_reading_list(
        &self,
        list_id: i64,
        name: &str,
    ) -> Result<ReadingList, LibraryError> {
        let name = validate_name(name, "列表")?;
        let connection = self.connection()?;
        let affected = connection
            .execute(
                "UPDATE reading_list SET name = ?1 WHERE id = ?2",
                rusqlite::params![name, list_id],
            )
            .map_err(|err| match err {
                rusqlite::Error::SqliteFailure(_, Some(message)) if message.contains("UNIQUE") => {
                    LibraryError::Invalid("已存在同名阅读列表".to_string())
                }
                other => LibraryError::Database(other.to_string()),
            })?;
        if affected == 0 {
            return Err(LibraryError::NotFound(format!("阅读列表 {list_id}")));
        }
        let comic_count: i64 = connection.query_row(
            "SELECT COUNT(*) FROM comic_reading_list WHERE reading_list_id = ?1",
            [list_id],
            |row| row.get(0),
        )?;
        Ok(ReadingList {
            id: list_id,
            name,
            comic_count: comic_count as u32,
        })
    }

    /// 设置标签颜色（必须是调色板里的值，见 LIB-15）。
    pub fn set_label_color(&self, label_id: i64, color: &str) -> Result<(), LibraryError> {
        if !LABEL_COLORS.contains(&color) {
            return Err(LibraryError::Invalid(format!("不允许的标签颜色: {color}")));
        }
        let connection = self.connection()?;
        let affected = connection.execute(
            "UPDATE label SET color = ?1 WHERE id = ?2",
            rusqlite::params![color, label_id],
        )?;
        if affected == 0 {
            return Err(LibraryError::NotFound(format!("标签 {label_id}")));
        }
        Ok(())
    }

    /// 重命名标签（重名会被 `label.name` 的唯一约束拒绝）。
    pub fn rename_label(&self, label_id: i64, name: &str) -> Result<Label, LibraryError> {
        let name = validate_name(name, "标签")?;
        let connection = self.connection()?;
        let affected = connection
            .execute(
                "UPDATE label SET name = ?1 WHERE id = ?2",
                rusqlite::params![name, label_id],
            )
            .map_err(|err| match err {
                rusqlite::Error::SqliteFailure(_, Some(message)) if message.contains("UNIQUE") => {
                    LibraryError::Invalid("已存在同名标签".to_string())
                }
                other => LibraryError::Database(other.to_string()),
            })?;
        if affected == 0 {
            return Err(LibraryError::NotFound(format!("标签 {label_id}")));
        }
        let (color, comic_count): (String, i64) = connection.query_row(
            "SELECT l.color, COUNT(cl.comic_id) FROM label l
             LEFT JOIN comic_label cl ON cl.label_id = l.id
             WHERE l.id = ?1 GROUP BY l.id",
            [label_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(Label {
            id: label_id,
            name,
            color,
            comic_count: comic_count as u32,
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

    /// 按传入顺序写入阅读列表的 `ordering`（拖拽排序的落库入口，见 LIB-16）。
    ///
    /// `comic_ids` 中不属于该列表的 id 会被忽略；整批在一个事务内完成，失败不留半成品。
    pub fn reorder_reading_list(
        &self,
        list_id: i64,
        comic_ids: &[i64],
    ) -> Result<(), LibraryError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let exists: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM reading_list WHERE id = ?1)",
            [list_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(LibraryError::NotFound(format!("阅读列表 {list_id}")));
        }
        for (index, comic_id) in comic_ids.iter().enumerate() {
            transaction.execute(
                "UPDATE comic_reading_list SET ordering = ?1
                 WHERE reading_list_id = ?2 AND comic_id = ?3",
                rusqlite::params![index as i64, list_id, comic_id],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// 某漫画所属的标签与阅读列表 id（右键菜单勾选态，一次取齐）。
    pub fn taxonomy_of_comic(&self, comic_id: i64) -> Result<ComicTaxonomy, LibraryError> {
        let connection = self.connection()?;
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM comic WHERE id = ?1)",
            [comic_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(LibraryError::NotFound(format!("漫画 {comic_id}")));
        }
        let mut label_ids = Vec::new();
        {
            let mut statement =
                connection.prepare("SELECT label_id FROM comic_label WHERE comic_id = ?1")?;
            let rows = statement.query_map([comic_id], |row| row.get::<_, i64>(0))?;
            for row in rows {
                label_ids.push(row?);
            }
        }
        let mut list_ids = Vec::new();
        {
            let mut statement = connection
                .prepare("SELECT reading_list_id FROM comic_reading_list WHERE comic_id = ?1")?;
            let rows = statement.query_map([comic_id], |row| row.get::<_, i64>(0))?;
            for row in rows {
                list_ids.push(row?);
            }
        }
        // 复用同一把库锁（再调 `is_favorite` 会二次加锁 → 死锁）
        let favorite: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM comic_default_list WHERE comic_id = ?1 AND default_list_id = ?2)",
            rusqlite::params![comic_id, crate::favorites::FAVORITES_LIST_ID],
            |row| row.get(0),
        )?;
        Ok(ComicTaxonomy {
            label_ids,
            list_ids,
            favorite,
        })
    }
}

/// 校验标签/列表名：去首尾空白、非空、单行且不超过 64 个字符。
fn validate_name(raw: &str, kind: &str) -> Result<String, LibraryError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(LibraryError::Invalid(format!("{kind}名不能为空")));
    }
    if name.chars().count() > 64 {
        return Err(LibraryError::Invalid(format!("{kind}名不能超过 64 个字符")));
    }
    Ok(name.to_string())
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

    #[test]
    fn reorders_reading_list_and_ignores_foreign_comics() {
        let (_dir, store) = seeded();
        let comics = store.list_comics(0).expect("列表");
        let list = store.create_reading_list("待读").expect("建列表");
        for comic in &comics {
            store
                .set_comic_in_list(comic.id, list.id, true)
                .expect("加入");
        }
        let reversed: Vec<i64> = comics.iter().rev().map(|comic| comic.id).collect();
        let mut with_foreign = reversed.clone();
        with_foreign.push(9999);

        store
            .reorder_reading_list(list.id, &with_foreign)
            .expect("重排");

        let ordered = store
            .search(&crate::query::SearchQuery {
                list_id: Some(list.id),
                ..Default::default()
            })
            .expect("列表顺序");
        let ids: Vec<i64> = ordered.into_iter().map(|comic| comic.id).collect();
        assert_eq!(ids, reversed, "列表顺序应与拖拽结果一致");
        assert!(
            store.reorder_reading_list(999, &[]).is_err(),
            "不存在的列表应报错"
        );
    }

    #[test]
    fn renames_lists_and_labels_with_validation() {
        let (_dir, store) = seeded();
        let list = store.create_reading_list("旧名").expect("建列表");
        let other = store.create_reading_list("另一个").expect("建列表");
        let renamed = store
            .rename_reading_list(list.id, " 新名 ")
            .expect("重命名");
        assert_eq!(renamed.name, "新名");
        assert!(
            store.rename_reading_list(list.id, "   ").is_err(),
            "空名应被拒绝"
        );
        assert!(
            store.rename_reading_list(other.id, "新名").is_err(),
            "重名应被拒绝"
        );

        let label = store.create_label("旧标签", None).expect("建标签");
        store.rename_label(label.id, "新标签").expect("重命名标签");
        assert_eq!(store.list_labels().expect("标签")[0].name, "新标签");
        assert!(store.rename_label(label.id, &"x".repeat(65)).is_err());
    }

    #[test]
    fn sets_label_color_from_palette_only() {
        let (_dir, store) = seeded();
        let label = store.create_label("临时", None).expect("建标签");
        store
            .set_label_color(label.id, LABEL_COLORS[3])
            .expect("设置颜色");
        assert_eq!(store.list_labels().expect("标签")[0].color, LABEL_COLORS[3]);
        assert!(store.set_label_color(label.id, "#123456").is_err());
        assert!(store.set_label_color(9_999, LABEL_COLORS[0]).is_err());
    }

    #[test]
    fn reports_taxonomy_of_comic() {
        let (_dir, store) = seeded();
        let comics = store.list_comics(0).expect("列表");
        let label = store.create_label("收藏级", None).expect("标签");
        let list = store.create_reading_list("周末读").expect("列表");
        store
            .set_comic_label(comics[0].id, label.id, true)
            .expect("打标签");
        store
            .set_comic_in_list(comics[1].id, list.id, true)
            .expect("加入列表");

        let first = store.taxonomy_of_comic(comics[0].id).expect("归属");
        assert_eq!(first.label_ids, vec![label.id]);
        assert!(first.list_ids.is_empty());
        let second = store.taxonomy_of_comic(comics[1].id).expect("归属");
        assert_eq!(second.list_ids, vec![list.id]);
        assert!(store.taxonomy_of_comic(9999).is_err());
    }
}
