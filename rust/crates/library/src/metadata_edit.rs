//! 元数据编辑（见 `docs/05` LIB-20）：单条 + 批量，只写用户触碰过的字段。
//!
//! 数据来源：前端表单提交的 [`MetadataPatch`]（`None` = 未触碰，保持原值）。
//! 唯一写入方：本模块（`comic_info` 的元数据列 + `edited` / `last_time_metadata_set`）。
//! 消费方：`library_comic_update_metadata` / `_batch` IPC、信息面板与网格（保存后重新查询）。

use rusqlite::types::Value;

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 年份合法范围（LIB-20 边界：越界不保存）。
pub const MIN_YEAR: i64 = 1800;
pub const MAX_YEAR: i64 = 2100;
/// 册数上限（防止把页数之类的值误填进来）。
pub const MAX_COUNT: i64 = 100_000;

/// 一次编辑：只包含用户实际改动的字段（`None` = 不动）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataPatch {
    pub title: Option<String>,
    pub series: Option<String>,
    pub number: Option<String>,
    /// `None` = 不改；`Some(None)` = 清空；`Some(Some(n))` = 设为 n。
    pub count: Option<Option<i64>>,
    pub volume: Option<String>,
    pub alternate_series: Option<String>,
    pub alternate_number: Option<String>,
    pub alternate_count: Option<Option<i64>>,
    pub writer: Option<String>,
    pub penciller: Option<String>,
    pub inker: Option<String>,
    pub colorist: Option<String>,
    pub letterer: Option<String>,
    pub cover_artist: Option<String>,
    pub editor: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<Option<i64>>,
    pub genre: Option<String>,
    pub notes: Option<String>,
    pub summary: Option<String>,
    /// 类型（0..=4，见 `docs/03`）。
    pub type_id: Option<i64>,
}

impl MetadataPatch {
    /// 是否没有任何改动。
    pub fn is_empty(&self) -> bool {
        *self == MetadataPatch::default()
    }

    /// 校验（LIB-20：Year 1800–2100，Count 非负且不过大，类型 0..=4）。
    pub fn validate(&self) -> Result<(), LibraryError> {
        if let Some(Some(year)) = self.year {
            if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
                return Err(LibraryError::Invalid(format!(
                    "年份必须在 {MIN_YEAR}–{MAX_YEAR} 之间（收到 {year}）"
                )));
            }
        }
        for (label, value) in [("册数", self.count), ("副刊册数", self.alternate_count)] {
            if let Some(Some(count)) = value {
                if !(0..=MAX_COUNT).contains(&count) {
                    return Err(LibraryError::Invalid(format!(
                        "{label}必须在 0–{MAX_COUNT} 之间（收到 {count}）"
                    )));
                }
            }
        }
        if let Some(type_id) = self.type_id {
            if !(0..=4).contains(&type_id) {
                return Err(LibraryError::Invalid(format!("未知类型: {type_id}")));
            }
        }
        Ok(())
    }

    /// SQL 赋值对（列名来自本函数的字面量，不接受外部输入）。
    fn assignments(&self) -> Vec<(&'static str, Value)> {
        let mut pairs: Vec<(&'static str, Value)> = Vec::new();
        let mut text = |column: &'static str, value: &Option<String>| {
            if let Some(text) = value {
                pairs.push((column, Value::Text(text.clone())));
            }
        };
        text("title", &self.title);
        text("series", &self.series);
        text("number", &self.number);
        text("volume", &self.volume);
        text("alternate_series", &self.alternate_series);
        text("alternate_number", &self.alternate_number);
        text("writer", &self.writer);
        text("penciller", &self.penciller);
        text("inker", &self.inker);
        text("colorist", &self.colorist);
        text("letterer", &self.letterer);
        text("cover_artist", &self.cover_artist);
        text("editor", &self.editor);
        text("publisher", &self.publisher);
        text("genre", &self.genre);
        text("notes", &self.notes);
        text("summary", &self.summary);
        if let Some(count) = self.count {
            pairs.push(("count", count.map_or(Value::Null, Value::Integer)));
        }
        if let Some(count) = self.alternate_count {
            pairs.push(("alternate_count", count.map_or(Value::Null, Value::Integer)));
        }
        if let Some(year) = self.year {
            pairs.push(("year", year.map_or(Value::Null, Value::Integer)));
        }
        if let Some(type_id) = self.type_id {
            pairs.push(("type", Value::Integer(type_id)));
        }
        pairs
    }
}

/// 编辑器的读取结果：全部可编辑字段 + 乐观锁时间戳。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataDetail {
    pub title: String,
    pub series: String,
    pub number: String,
    pub count: Option<i64>,
    pub volume: String,
    pub alternate_series: String,
    pub alternate_number: String,
    pub alternate_count: Option<i64>,
    pub writer: String,
    pub penciller: String,
    pub inker: String,
    pub colorist: String,
    pub letterer: String,
    pub cover_artist: String,
    pub editor: String,
    pub publisher: String,
    pub year: Option<i64>,
    pub genre: String,
    pub notes: String,
    pub summary: String,
    pub type_id: i64,
    /// 是否被用户手工编辑过（扫描不再覆盖）。
    pub edited: bool,
    /// 乐观锁时间戳（UTC 秒；从未编辑过为 None）。
    pub last_time_metadata_set: Option<i64>,
}

impl LibraryStore {
    /// 读取编辑所需的全部字段（供 `library_comic_metadata`）。
    pub fn metadata_detail(&self, comic_id: i64) -> Result<MetadataDetail, LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT info.title, info.series, info.number, info.count, info.volume,
                        info.alternate_series, info.alternate_number, info.alternate_count,
                        info.writer, info.penciller, info.inker, info.colorist, info.letterer,
                        info.cover_artist, info.editor, info.publisher, info.year, info.genre,
                        info.notes, info.summary, info.type, info.edited, info.last_time_metadata_set
                 FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
                 WHERE c.id = ?1",
                [comic_id],
                |row| {
                    Ok(MetadataDetail {
                        title: row.get(0)?,
                        series: row.get(1)?,
                        number: row.get(2)?,
                        count: row.get(3)?,
                        volume: row.get(4)?,
                        alternate_series: row.get(5)?,
                        alternate_number: row.get(6)?,
                        alternate_count: row.get(7)?,
                        writer: row.get(8)?,
                        penciller: row.get(9)?,
                        inker: row.get(10)?,
                        colorist: row.get(11)?,
                        letterer: row.get(12)?,
                        cover_artist: row.get(13)?,
                        editor: row.get(14)?,
                        publisher: row.get(15)?,
                        year: row.get(16)?,
                        genre: row.get(17)?,
                        notes: row.get(18)?,
                        summary: row.get(19)?,
                        type_id: row.get(20)?,
                        edited: row.get::<_, i64>(21)? != 0,
                        last_time_metadata_set: row.get(22)?,
                    })
                },
            )
            .map_err(|err| match err {
                rusqlite::Error::QueryReturnedNoRows => {
                    LibraryError::NotFound(format!("漫画 {comic_id}"))
                }
                other => other.into(),
            })
    }

    /// 单条编辑。`expected_edited_at` 是乐观锁：与库内 `last_time_metadata_set` 不一致时拒绝。
    pub fn update_metadata(
        &self,
        comic_id: i64,
        patch: &MetadataPatch,
        expected_edited_at: Option<i64>,
        now: i64,
    ) -> Result<(), LibraryError> {
        patch.validate()?;
        if patch.is_empty() {
            return Ok(());
        }
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        apply(&transaction, &[comic_id], patch, expected_edited_at, now)?;
        transaction.commit()?;
        tracing::info!(comic_id, "元数据已更新");
        Ok(())
    }

    /// 批量编辑：同一份 patch 应用到多部漫画，返回更新条数。
    ///
    /// 批量不做乐观锁（用户是主动多选后统一覆盖），但仍要求所有 id 存在。
    pub fn update_metadata_batch(
        &self,
        comic_ids: &[i64],
        patch: &MetadataPatch,
        now: i64,
    ) -> Result<u32, LibraryError> {
        patch.validate()?;
        if comic_ids.is_empty() {
            return Err(LibraryError::Invalid("没有选中任何漫画".to_string()));
        }
        if patch.is_empty() {
            return Err(LibraryError::Invalid("没有修改任何字段".to_string()));
        }
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        apply(&transaction, comic_ids, patch, None, now)?;
        transaction.commit()?;
        tracing::info!(count = comic_ids.len(), "批量元数据已更新");
        Ok(comic_ids.len() as u32)
    }
}

/// 在事务里写一批漫画：只写 patch 里的列，并标记 `edited` / `last_time_metadata_set`。
fn apply(
    connection: &rusqlite::Connection,
    comic_ids: &[i64],
    patch: &MetadataPatch,
    expected_edited_at: Option<i64>,
    now: i64,
) -> Result<(), LibraryError> {
    let assignments = patch.assignments();
    for comic_id in comic_ids {
        let (comic_info_id, edited_at) = comic_info_of(connection, *comic_id)?;
        if let Some(expected) = expected_edited_at {
            if edited_at.unwrap_or(0) != expected {
                return Err(LibraryError::Invalid(
                    "该漫画已被其他窗口/进程修改，请重新打开编辑器".to_string(),
                ));
            }
        }
        let mut sql = String::from("UPDATE comic_info SET ");
        for (index, (column, _)) in assignments.iter().enumerate() {
            if index > 0 {
                sql.push_str(", ");
            }
            sql.push_str(column);
            sql.push_str(&format!(" = ?{}", index + 1));
        }
        // 参数顺序：patch 值（1..n）→ comic_info.id（n+1）→ 时间戳（n+2）
        let where_index = assignments.len() + 1;
        let time_index = assignments.len() + 2;
        sql.push_str(&format!(
            ", edited = 1, last_time_metadata_set = ?{time_index} WHERE id = ?{where_index}"
        ));
        let mut values: Vec<Value> = assignments.iter().map(|(_, value)| value.clone()).collect();
        values.push(Value::Integer(comic_info_id));
        values.push(Value::Integer(now));
        connection.execute(&sql, rusqlite::params_from_iter(values))?;
    }
    Ok(())
}

/// 取漫画对应的 `comic_info.id` 与 `last_time_metadata_set`（不存在时报 NotFound）。
fn comic_info_of(
    connection: &rusqlite::Connection,
    comic_id: i64,
) -> Result<(i64, Option<i64>), LibraryError> {
    let row = connection
        .query_row(
            "SELECT info.id, info.last_time_metadata_set
             FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
             WHERE c.id = ?1",
            [comic_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
        )
        .map_err(|err| match err {
            rusqlite::Error::QueryReturnedNoRows => {
                LibraryError::NotFound(format!("漫画 {comic_id}"))
            }
            other => other.into(),
        })?;
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// 建一个含两本漫画的库（每本一个 ComicInfo.xml）。
    fn seeded() -> (tempfile::TempDir, LibraryStore, Vec<i64>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        for index in 0..2 {
            let path = dir.path().join(format!("book{index}.cbz"));
            let file = std::fs::File::create(&path).expect("创建");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("ComicInfo.xml", options).expect("条目");
            writer
                .write_all(
                    b"<ComicInfo><Series>Starfall</Series><Number>7</Number><Writer>Smith</Writer></ComicInfo>",
                )
                .expect("元数据");
            writer.start_file("001.png", options).expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([10, 20, 30, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("图片");
            writer.finish().expect("收尾");
        }
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let ids: Vec<i64> = store
            .list_comics(10)
            .expect("列表")
            .into_iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(ids.len(), 2, "应入库两本漫画");
        (dir, store, ids)
    }

    fn series_of(store: &LibraryStore, comic_id: i64) -> String {
        let connection = store.connection().expect("连接");
        connection
            .query_row(
                "SELECT info.series FROM comic c JOIN comic_info info ON info.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| row.get(0),
            )
            .expect("查询")
    }

    #[test]
    fn updates_touched_fields_and_marks_edited() {
        let (_dir, store, ids) = seeded();
        let comic_id = ids[0];
        let patch = MetadataPatch {
            series: Some("星落".to_string()),
            year: Some(Some(2024)),
            ..MetadataPatch::default()
        };
        store
            .update_metadata(comic_id, &patch, None, 1_700_000_000)
            .expect("更新");

        assert_eq!(series_of(&store, comic_id), "星落");
        let connection = store.connection().expect("连接");
        let (title, writer, edited, set_at): (String, String, i64, Option<i64>) = connection
            .query_row(
                "SELECT info.title, info.writer, info.edited, info.last_time_metadata_set
                 FROM comic c JOIN comic_info info ON info.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("查询");
        assert!(title.is_empty(), "未触碰的字段保持原值");
        assert_eq!(writer, "Smith", "写入只覆盖 patch 里的列（扫描值保留）");
        assert_eq!(edited, 1);
        assert_eq!(set_at, Some(1_700_000_000));
        drop(connection);

        let detail = store.metadata_detail(comic_id).expect("读取详情");
        assert_eq!(detail.series, "星落");
        assert_eq!(detail.number, "7", "未触碰的字段保留扫描值");
        assert!(detail.edited);
        assert_eq!(detail.last_time_metadata_set, Some(1_700_000_000));
    }

    #[test]
    fn optimistic_lock_rejects_stale_writes() {
        let (_dir, store, ids) = seeded();
        let comic_id = ids[0];
        let patch = MetadataPatch {
            title: Some("第一次".to_string()),
            ..MetadataPatch::default()
        };
        store
            .update_metadata(comic_id, &patch, Some(0), 1_700_000_000)
            .expect("首次写入（库内时间戳为空按 0 比较）");

        let stale = MetadataPatch {
            title: Some("第二次".to_string()),
            ..MetadataPatch::default()
        };
        let err = store
            .update_metadata(comic_id, &stale, Some(0), 1_700_000_100)
            .expect_err("过期时间戳应被拒绝");
        assert!(err.to_string().contains("已被其他窗口"), "实际：{err}");
        let connection = store.connection().expect("连接");
        let title: String = connection
            .query_row(
                "SELECT info.title FROM comic c JOIN comic_info info ON info.id = c.comic_info_id WHERE c.id = ?1",
                [comic_id],
                |row| row.get(0),
            )
            .expect("查询");
        assert_eq!(title, "第一次");
    }

    #[test]
    fn batch_updates_all_selected_comics() {
        let (_dir, store, ids) = seeded();
        let patch = MetadataPatch {
            publisher: Some("Comic Suite".to_string()),
            type_id: Some(1),
            ..MetadataPatch::default()
        };
        let updated = store
            .update_metadata_batch(&ids, &patch, 1_700_000_200)
            .expect("批量更新");
        assert_eq!(updated, 2);
        for comic_id in &ids {
            let connection = store.connection().expect("连接");
            let (publisher, type_id, edited): (String, i64, i64) = connection
                .query_row(
                    "SELECT info.publisher, info.type, info.edited
                     FROM comic c JOIN comic_info info ON info.id = c.comic_info_id WHERE c.id = ?1",
                    [comic_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .expect("查询");
            assert_eq!(publisher, "Comic Suite");
            assert_eq!(type_id, 1);
            assert_eq!(edited, 1);
        }
        assert!(
            store
                .update_metadata_batch(&[], &patch, 1_700_000_300)
                .is_err()
        );
    }

    #[test]
    fn validates_ranges_before_writing() {
        let (_dir, store, ids) = seeded();
        let cases = [
            MetadataPatch {
                year: Some(Some(1700)),
                ..MetadataPatch::default()
            },
            MetadataPatch {
                year: Some(Some(2400)),
                ..MetadataPatch::default()
            },
            MetadataPatch {
                count: Some(Some(-1)),
                ..MetadataPatch::default()
            },
            MetadataPatch {
                type_id: Some(9),
                ..MetadataPatch::default()
            },
        ];
        for patch in cases {
            // 越界值必须被拒绝（年份/册数给范围提示，类型给未知类型提示）
            let _err = store
                .update_metadata(ids[0], &patch, None, 1_700_000_400)
                .expect_err("越界值应被拒绝");
        }
        // 空 patch 是 no-op，不报错也不写库
        store
            .update_metadata(ids[0], &MetadataPatch::default(), None, 1_700_000_500)
            .expect("空 patch 不应报错");
        assert_eq!(series_of(&store, ids[0]), "Starfall", "空 patch 不写库");

        // 显式清空：Some(None) 把列写成 NULL
        let clear = MetadataPatch {
            count: Some(None),
            ..MetadataPatch::default()
        };
        store
            .update_metadata(ids[0], &clear, None, 1_700_000_600)
            .expect("清空册数");
        let detail = store.metadata_detail(ids[0]).expect("读取");
        assert_eq!(detail.count, None);
    }

    #[test]
    fn rescan_keeps_user_edited_metadata() {
        let (_dir, store, ids) = seeded();
        let comic_id = ids[0];
        let patch = MetadataPatch {
            series: Some("我改过的系列".to_string()),
            ..MetadataPatch::default()
        };
        store
            .update_metadata(comic_id, &patch, None, 1_700_000_700)
            .expect("用户编辑");

        // 强制重扫（忽略 mtime）：文件里的 ComicInfo 是 Starfall，但不应覆盖用户值
        crate::scan::rescan_comic(&store, comic_id).expect("重扫");
        assert_eq!(
            series_of(&store, comic_id),
            "我改过的系列",
            "edited = 1 的记录扫描不得覆盖元数据（LIB-20）"
        );
    }
}
