//! 阅读进度便携导出 / 导入（`docs/17` #18）：按内容哈希的轻量 JSON，用于跨机器搬家。
//!
//! 数据来源：本库的 `comic_info`（进度 / 已读 / 评分）与 `label` / `reading_list`（按名字归属）；
//! 书签在阅读器状态库里，由应用层补进导出文件、导入时写回（本模块不碰那个库）。
//! 消费方：书库应用「文件 → 导出 / 导入阅读进度…」。
//!
//! 合并口径（导入，与阅读器对账同一哲学——不把任何一边的进度往回拖）：
//! 页码取更靠后、已读取或；评分只在库内为空时补上；标签 / 列表按名字 find-or-create 后归属。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 导出文件的格式标记（导入时校验，不对直接拒绝）。
pub const PROGRESS_FORMAT: &str = "kwcomic-progress";
/// 导出文件的结构版本（不兼容时直接报错，不猜）。
pub const PROGRESS_VERSION: u32 = 1;

/// 便携进度文件（JSON 根结构）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableProgress {
    pub format: String,
    pub version: u32,
    /// 导出时刻（UTC 秒），仅供人看。
    pub exported_at: i64,
    pub entries: Vec<PortableEntry>,
}

impl PortableProgress {
    /// 解析并校验（格式标记 / 版本号）；错误信息可直接展示给用户。
    pub fn from_json(json: &str) -> Result<Self, LibraryError> {
        let progress: Self = serde_json::from_str(json)
            .map_err(|error| LibraryError::Invalid(format!("不是有效的阅读进度文件：{error}")))?;
        if progress.format != PROGRESS_FORMAT {
            return Err(LibraryError::Invalid(
                "这不是 KWComic 的阅读进度文件".to_string(),
            ));
        }
        if progress.version != PROGRESS_VERSION {
            return Err(LibraryError::Invalid(format!(
                "进度文件版本 {} 不受支持（当前支持 v{PROGRESS_VERSION}）",
                progress.version
            )));
        }
        Ok(progress)
    }
}

/// 一部漫画的便携状态（按内容哈希索引，跨机器 / 路径都能匹配）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableEntry {
    pub hash: String,
    /// 导出时的显示名（导入只用于提示，不写库）。
    pub title: String,
    pub current_page: u32,
    pub read: bool,
    pub rating: f64,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub reading_lists: Vec<String>,
    /// 3 槽书签（1 起页码，`-1` = 空）；本模块不落它，由应用层写阅读器状态库。
    #[serde(default = "empty_bookmarks")]
    pub bookmarks: [i32; 3],
}

fn empty_bookmarks() -> [i32; 3] {
    [-1, -1, -1]
}

/// 导入结果（界面提示用）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// 按哈希在本库找到的条数。
    pub matched: u32,
    /// 找不到对应漫画的条数（漫画不在这个库里，跳过）。
    pub unknown: u32,
    /// 进度真的变了（页码更靠后 / 新标记已读）的条数。
    pub progress: u32,
    /// 补上评分的条数（本机已有评分不动）。
    pub ratings: u32,
    /// 新加上的标签归属数。
    pub labels: u32,
    /// 新加上的阅读列表归属数。
    pub lists: u32,
}

impl LibraryStore {
    /// 导出当前库的便携进度（不含书签——应用层从阅读器状态库补）。
    pub fn export_portable_progress(
        &self,
        exported_at: i64,
    ) -> Result<PortableProgress, LibraryError> {
        let connection = self.connection()?;
        let mut labels_by_info: HashMap<i64, Vec<String>> = HashMap::new();
        {
            let mut statement = connection.prepare(
                "SELECT c.comic_info_id, l.name
                 FROM comic_label cl
                 JOIN comic c ON c.id = cl.comic_id
                 JOIN label l ON l.id = cl.label_id
                 GROUP BY c.comic_info_id, l.name
                 ORDER BY l.name",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (info_id, name) = row?;
                labels_by_info.entry(info_id).or_default().push(name);
            }
        }
        let mut lists_by_info: HashMap<i64, Vec<String>> = HashMap::new();
        {
            let mut statement = connection.prepare(
                "SELECT c.comic_info_id, r.name
                 FROM comic_reading_list cr
                 JOIN comic c ON c.id = cr.comic_id
                 JOIN reading_list r ON r.id = cr.reading_list_id
                 GROUP BY c.comic_info_id, r.name
                 ORDER BY r.ordering, r.name",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (info_id, name) = row?;
                lists_by_info.entry(info_id).or_default().push(name);
            }
        }
        let mut entries = Vec::new();
        {
            let mut statement = connection.prepare(
                "SELECT ci.id, ci.hash, COALESCE(NULLIF(ci.title, ''), MIN(c.file_name)),
                        ci.current_page, ci.read, ci.rating
                 FROM comic_info ci JOIN comic c ON c.comic_info_id = ci.id
                 GROUP BY ci.id
                 ORDER BY ci.id",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, f64>(5)?,
                ))
            })?;
            for row in rows {
                let (info_id, hash, title, current_page, read, rating) = row?;
                entries.push(PortableEntry {
                    hash,
                    title,
                    current_page: current_page.max(1) as u32,
                    read: read != 0,
                    rating,
                    labels: labels_by_info.remove(&info_id).unwrap_or_default(),
                    reading_lists: lists_by_info.remove(&info_id).unwrap_or_default(),
                    bookmarks: empty_bookmarks(),
                });
            }
        }
        Ok(PortableProgress {
            format: PROGRESS_FORMAT.to_string(),
            version: PROGRESS_VERSION,
            exported_at,
            entries,
        })
    }

    /// 导入便携进度：按内容哈希合并（口径见模块头）。书签不在这里处理（应用层写阅读器状态库）。
    pub fn import_portable_progress(
        &self,
        entries: &[PortableEntry],
    ) -> Result<ImportSummary, LibraryError> {
        let mut summary = ImportSummary::default();
        if entries.is_empty() {
            return Ok(summary);
        }
        let mut labels: HashMap<String, i64> = self
            .list_labels()?
            .into_iter()
            .map(|label| (label.name, label.id))
            .collect();
        let mut lists: HashMap<String, i64> = self
            .list_reading_lists()?
            .into_iter()
            .map(|list| (list.name, list.id))
            .collect();
        for entry in entries {
            let hash = entry.hash.trim();
            if hash.is_empty() {
                summary.unknown += 1;
                continue;
            }
            let comics = self.comics_of_hash(hash)?;
            if comics.is_empty() {
                summary.unknown += 1;
                continue;
            }
            summary.matched += 1;
            let (first_comic, page_before, read_before, rating_before) = comics[0];
            self.merge_remote_progress(first_comic, entry.current_page, entry.read)?;
            if entry.current_page > page_before || (entry.read && !read_before) {
                summary.progress += 1;
            }
            if entry.rating > 0.0 && rating_before == 0.0 {
                self.set_rating(first_comic, entry.rating.clamp(0.0, 5.0))?;
                summary.ratings += 1;
            }
            for name in &entry.labels {
                let Some(label_id) = self.find_or_create_label(&mut labels, name)? else {
                    continue;
                };
                for (comic_id, ..) in &comics {
                    if !self.comic_has_label(*comic_id, label_id)? {
                        self.set_comic_label(*comic_id, label_id, true)?;
                        summary.labels += 1;
                    }
                }
            }
            for name in &entry.reading_lists {
                let Some(list_id) = self.find_or_create_list(&mut lists, name)? else {
                    continue;
                };
                for (comic_id, ..) in &comics {
                    if !self.comic_in_list(*comic_id, list_id)? {
                        self.set_comic_in_list(*comic_id, list_id, true)?;
                        summary.lists += 1;
                    }
                }
            }
        }
        Ok(summary)
    }

    /// 按内容哈希取本库里共享这条 `comic_info` 的漫画行（id + 当前进度 / 已读 / 评分）。
    fn comics_of_hash(&self, hash: &str) -> Result<Vec<(i64, u32, bool, f64)>, LibraryError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT c.id, ci.current_page, ci.read, ci.rating
             FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
             WHERE ci.hash = ?1
             ORDER BY c.id",
        )?;
        let rows = statement.query_map([hash], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)? as u32,
                row.get::<_, i64>(2)? != 0,
                row.get::<_, f64>(3)?,
            ))
        })?;
        let mut comics = Vec::new();
        for row in rows {
            comics.push(row?);
        }
        Ok(comics)
    }

    /// 按名字找标签；没有就建一个（颜色走调色板）。名字非法时记日志并跳过这一条。
    fn find_or_create_label(
        &self,
        labels: &mut HashMap<String, i64>,
        name: &str,
    ) -> Result<Option<i64>, LibraryError> {
        let name = name.trim();
        if name.is_empty() {
            return Ok(None);
        }
        if let Some(id) = labels.get(name) {
            return Ok(Some(*id));
        }
        match self.create_label(name, None) {
            Ok(created) => {
                labels.insert(name.to_string(), created.id);
                Ok(Some(created.id))
            }
            Err(LibraryError::Invalid(reason)) => {
                tracing::warn!(name, %reason, "导入进度：标签名不合法，已跳过");
                Ok(None)
            }
            Err(other) => Err(other),
        }
    }

    /// 按名字找阅读列表；没有就建一个。名字非法时记日志并跳过这一条。
    fn find_or_create_list(
        &self,
        lists: &mut HashMap<String, i64>,
        name: &str,
    ) -> Result<Option<i64>, LibraryError> {
        let name = name.trim();
        if name.is_empty() {
            return Ok(None);
        }
        if let Some(id) = lists.get(name) {
            return Ok(Some(*id));
        }
        match self.create_reading_list(name) {
            Ok(created) => {
                lists.insert(name.to_string(), created.id);
                Ok(Some(created.id))
            }
            Err(LibraryError::Invalid(reason)) => {
                tracing::warn!(name, %reason, "导入进度：列表名不合法，已跳过");
                Ok(None)
            }
            Err(other) => Err(other),
        }
    }

    fn comic_has_label(&self, comic_id: i64, label_id: i64) -> Result<bool, LibraryError> {
        let connection = self.connection()?;
        let count: i64 = connection.query_row(
            "SELECT COUNT(*) FROM comic_label WHERE comic_id = ?1 AND label_id = ?2",
            rusqlite::params![comic_id, label_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    fn comic_in_list(&self, comic_id: i64, list_id: i64) -> Result<bool, LibraryError> {
        let connection = self.connection()?;
        let count: i64 = connection.query_row(
            "SELECT COUNT(*) FROM comic_reading_list WHERE comic_id = ?1 AND reading_list_id = ?2",
            rusqlite::params![comic_id, list_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// 按内容哈希取本库里第一部漫画的「绝对路径 / 显示名 / 页数」
    /// （导入书签写阅读器状态库用；库里没有这条哈希 = `None`）。
    pub fn comic_identity_by_hash(
        &self,
        hash: &str,
    ) -> Result<Option<(std::path::PathBuf, String, u32)>, LibraryError> {
        let connection = self.connection()?;
        let row = connection
            .query_row(
                "SELECT c.path, COALESCE(NULLIF(ci.title, ''), c.file_name), COALESCE(ci.num_pages, 0)
                 FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
                 WHERE ci.hash = ?1
                 ORDER BY c.id
                 LIMIT 1",
                [hash],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .ok();
        // 库内路径是相对库根的（与 `comic_location` 一致）
        Ok(row.map(|(relative, title, pages)| {
            (self.root().join(relative), title, pages.max(0) as u32)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    /// 建库 + 一本 CBZ（`pages` 页），返回（临时目录, store, comic id, hash）。
    fn seeded(dir: &Path, name: &str) -> (tempfile::TempDir, LibraryStore, i64, String) {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir, name).expect("建库");
        write_cbz(&dir.join("book.cbz"), 6);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic = store.list_comics(1).expect("列表")[0].id;
        let hash: String = {
            let connection = store.connection().expect("连接");
            connection
                .query_row(
                    "SELECT ci.hash FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE c.id = ?1",
                    [comic],
                    |row| row.get(0),
                )
                .expect("哈希")
        };
        (temp, store, comic, hash)
    }

    fn write_cbz(path: &Path, pages: u32) {
        let file = std::fs::File::create(path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        for page in 1..=pages {
            writer
                .start_file(
                    format!("{page:03}.png"),
                    zip::write::SimpleFileOptions::default(),
                )
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([40, 60, 80, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("写图片");
        }
        writer.finish().expect("收尾");
    }

    /// 导出 → 换一个库（同一份文件 = 同一哈希）导入：进度 / 评分 / 标签 / 列表都搬过去，
    /// JSON 也能原样往返。
    #[test]
    fn round_trips_progress_rating_labels_and_lists() {
        let dir_a = tempfile::tempdir().expect("tempdir A");
        let (_temp_a, store_a, comic_a, hash) = seeded(dir_a.path(), "源库");
        store_a.set_progress(comic_a, 4, false).expect("进度");
        store_a.set_rating(comic_a, 4.5).expect("评分");
        let label = store_a.create_label("科幻", None).expect("标签");
        store_a
            .set_comic_label(comic_a, label.id, true)
            .expect("打标签");
        let list = store_a.create_reading_list("周末").expect("列表");
        store_a
            .set_comic_in_list(comic_a, list.id, true)
            .expect("加列表");

        let progress = store_a
            .export_portable_progress(1_700_000_000)
            .expect("导出");
        assert_eq!(progress.entries.len(), 1);
        let entry = &progress.entries[0];
        assert_eq!(entry.hash, hash);
        assert_eq!(entry.current_page, 4);
        assert_eq!(entry.rating, 4.5);
        assert_eq!(entry.labels, vec!["科幻"]);
        assert_eq!(entry.reading_lists, vec!["周末"]);
        // JSON 往返
        let json = serde_json::to_string(&progress).expect("序列化");
        assert_eq!(PortableProgress::from_json(&json).expect("解析"), progress);

        // 新库：复制同一份内容（哈希相同），导入后状态应一致
        let dir_b = tempfile::tempdir().expect("tempdir B");
        std::fs::copy(dir_a.path().join("book.cbz"), dir_b.path().join("book.cbz")).expect("复制");
        let (_temp_b, store_b, comic_b, hash_b) = seeded(dir_b.path(), "目标库");
        assert_eq!(hash_b, hash, "同内容应撞同一个哈希");
        let summary = store_b
            .import_portable_progress(&progress.entries)
            .expect("导入");
        assert_eq!(
            summary,
            ImportSummary {
                matched: 1,
                unknown: 0,
                progress: 1,
                ratings: 1,
                labels: 1,
                lists: 1,
            }
        );
        let state = store_b.reading_state(comic_b).expect("状态");
        assert_eq!(state.current_page, 4);
        assert_eq!(state.rating, 4.5);
        let taxonomy = store_b.taxonomy_of_comic(comic_b).expect("归属");
        let labels = store_b.list_labels().expect("标签");
        assert_eq!(labels.len(), 1, "同名标签应复用而不是新建");
        assert!(taxonomy.label_ids.contains(&labels[0].id));
        let lists = store_b.list_reading_lists().expect("列表");
        assert_eq!(lists.len(), 1, "同名列表应复用");
        assert!(taxonomy.list_ids.contains(&lists[0].id));

        // 再导入一次：幂等（不再重复计数）
        let again = store_b
            .import_portable_progress(&progress.entries)
            .expect("再导入");
        assert_eq!(
            again,
            ImportSummary {
                matched: 1,
                ..ImportSummary::default()
            }
        );
    }

    /// 合并口径：进度往回拖的条目不覆盖（页码取大、已读取或），本机已有评分不被动。
    #[test]
    fn import_merges_without_dragging_progress_backwards() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_temp, store, comic, hash) = seeded(dir.path(), "目标库");
        store.set_progress(comic, 5, false).expect("进度");
        store.set_rating(comic, 3.0).expect("评分");

        let summary = store
            .import_portable_progress(&[PortableEntry {
                hash,
                title: "book.cbz".to_string(),
                current_page: 3,
                read: true,
                rating: 5.0,
                labels: Vec::new(),
                reading_lists: Vec::new(),
                bookmarks: empty_bookmarks(),
            }])
            .expect("导入");
        assert_eq!(summary.progress, 1, "已读被打开算一次变化");
        assert_eq!(summary.ratings, 0, "本机已有评分不动");
        let state = store.reading_state(comic).expect("状态");
        assert_eq!(state.current_page, 5, "页码不往回拖");
        assert!(state.read);
        assert_eq!(state.rating, 3.0);

        // 找不到的哈希：只计入 unknown
        let summary = store
            .import_portable_progress(&[PortableEntry {
                hash: "不存在的哈希".to_string(),
                title: "x".to_string(),
                current_page: 2,
                read: false,
                rating: 0.0,
                labels: Vec::new(),
                reading_lists: Vec::new(),
                bookmarks: empty_bookmarks(),
            }])
            .expect("导入");
        assert_eq!((summary.matched, summary.unknown), (0, 1));
    }

    /// 文件格式校验：不是我们的格式 / 版本不认识都要明确报错。
    #[test]
    fn rejects_bad_files_with_readable_errors() {
        assert!(PortableProgress::from_json("not json").is_err());
        let wrong_format = r#"{"format":"something-else","version":1,"exportedAt":0,"entries":[]}"#;
        assert!(matches!(
            PortableProgress::from_json(wrong_format),
            Err(LibraryError::Invalid(_))
        ));
        let wrong_version =
            r#"{"format":"kwcomic-progress","version":99,"exportedAt":0,"entries":[]}"#;
        assert!(matches!(
            PortableProgress::from_json(wrong_version),
            Err(LibraryError::Invalid(message)) if message.contains("99")
        ));
    }

    /// 书签位置查询：按哈希给绝对路径 / 标题 / 页数（导入书签写阅读状态库用）。
    #[test]
    fn comic_identity_by_hash_returns_absolute_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_temp, store, _comic, hash) = seeded(dir.path(), "目标库");
        let (path, title, pages) = store
            .comic_identity_by_hash(&hash)
            .expect("查询")
            .expect("存在");
        assert!(path.is_absolute(), "应是绝对路径：{}", path.display());
        assert!(path.exists());
        assert_eq!(title, "book.cbz");
        assert_eq!(pages, 6);
        assert!(
            store
                .comic_identity_by_hash("不存在")
                .expect("查询")
                .is_none()
        );
    }
}
