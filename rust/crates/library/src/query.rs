//! 库查询（见 `docs/05` LIB-08/LIB-14 的数据来源）。

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 网格里的一部漫画。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComicRow {
    pub id: i64,
    pub file_name: String,
    pub path: String,
    pub page_count: u32,
    pub cover_file: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCounts {
    pub comics: u32,
    pub folders: u32,
}

impl LibraryStore {
    /// 列出漫画（按文件名自然序；`limit` 为 0 表示不限制）。
    pub fn list_comics(&self, limit: u32) -> Result<Vec<ComicRow>, LibraryError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT c.id, c.file_name, c.path, COALESCE(ci.num_pages, 0), ci.cover_file
             FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
             ORDER BY c.file_name
             LIMIT ?1",
        )?;
        let effective_limit = if limit == 0 {
            i64::MAX
        } else {
            i64::from(limit)
        };
        let rows = statement.query_map([effective_limit], |row| {
            Ok(ComicRow {
                id: row.get(0)?,
                file_name: row.get(1)?,
                path: row.get(2)?,
                page_count: row.get::<_, i64>(3)? as u32,
                cover_file: row.get(4)?,
            })
        })?;
        let mut comics = Vec::new();
        for row in rows {
            comics.push(row?);
        }
        Ok(comics)
    }

    pub fn counts(&self) -> Result<LibraryCounts, LibraryError> {
        let connection = self.connection()?;
        let comics: i64 =
            connection.query_row("SELECT COUNT(*) FROM comic", [], |row| row.get(0))?;
        let folders: i64 =
            connection.query_row("SELECT COUNT(*) FROM folder", [], |row| row.get(0))?;
        Ok(LibraryCounts {
            comics: comics as u32,
            folders: folders as u32,
        })
    }
}
