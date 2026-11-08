//! 作者归集对话框的纯展示模型：把当前结果行变成作者分组与上下文文案。
//!
//! 数据来源：`ComicRow.file_name` / `ComicRow.writer`（当前查询结果）。
//! 消费方：`library/app/author_archive.rs` 与搜索结果头。

use std::collections::HashMap;

use comic_library_core::ComicRow;
use comic_library_core::filename_metadata::parse_creator_hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreatorSource {
    ComicInfo,
    Filename,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatorRow {
    pub comic_id: i64,
    pub file_name: String,
    pub writer: String,
}

impl CreatorRow {
    pub fn from_comic_row(row: &ComicRow) -> Self {
        Self {
            comic_id: row.id,
            file_name: row.file_name.clone(),
            writer: row.writer.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorGroup {
    pub key: String,
    pub author: String,
    pub organization: String,
    pub source: CreatorSource,
    pub ambiguous: bool,
    pub comic_ids: Vec<i64>,
}

pub fn build_author_groups(rows: &[ComicRow]) -> Vec<AuthorGroup> {
    let mut groups: Vec<AuthorGroup> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    for row in rows {
        let hint = parse_creator_hint(&row.file_name);
        let (author, organization, source, ambiguous) = if row.writer.trim().is_empty() {
            (
                hint.author,
                hint.organization,
                CreatorSource::Filename,
                hint.ambiguous || hint.raw.is_empty(),
            )
        } else {
            (
                row.writer.trim().to_string(),
                hint.organization,
                CreatorSource::ComicInfo,
                false,
            )
        };
        let key = format!("{author}\u{1f}{organization}\u{1f}{ambiguous}");
        if let Some(index) = positions.get(&key).copied() {
            groups[index].comic_ids.push(row.id);
        } else {
            positions.insert(key.clone(), groups.len());
            groups.push(AuthorGroup {
                key,
                author,
                organization,
                source,
                ambiguous,
                comic_ids: vec![row.id],
            });
        }
    }
    groups
}

pub fn author_context_text(groups: &[AuthorGroup]) -> String {
    let total: usize = groups.iter().map(|group| group.comic_ids.len()).sum();
    if groups.is_empty() {
        return String::new();
    }
    if groups.len() == 1 {
        let group = &groups[0];
        if group.author.is_empty() {
            return crate::tr!("作者待确认 · {} 部", total);
        }
        if group.organization.is_empty() {
            return crate::tr!("作者：{} · {} 部", group.author, total);
        }
        return crate::tr!(
            "作者：{} · 组织：{} · {} 部",
            group.author,
            group.organization,
            total
        );
    }
    let authors: std::collections::HashSet<&str> = groups
        .iter()
        .map(|group| group.author.as_str())
        .filter(|author| !author.is_empty())
        .collect();
    if authors.is_empty() {
        crate::tr!("作者待确认 · {} 部", total)
    } else {
        crate::tr!("识别到 {} 位作者 · {} 部", authors.len(), total)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use comic_library_core::ComicRow;

    fn row(id: i64, file_name: &str, writer: &str) -> ComicRow {
        ComicRow {
            id,
            file_name: file_name.to_string(),
            path: file_name.to_string(),
            page_count: 1,
            cover_file: None,
            title: String::new(),
            series: String::new(),
            number: String::new(),
            writer: writer.to_string(),
            publisher: String::new(),
            year: None,
            read: false,
            current_page: 1,
            rating: 0.0,
            cover_page: 1,
            cover_stamp: 0,
            favorite: false,
            size_bytes: 0,
            added_at: 0,
        }
    }

    #[test]
    fn writer_wins_and_filename_fills_circle() {
        let rows = vec![
            row(1, "[クリムゾン (赤木リオ)] a.cbz", ""),
            row(2, "[赤木リオ] b.cbz", ""),
            row(3, "[クリムゾン] c.cbz", ""),
            row(4, "x.cbz", "ComicInfo作者"),
        ];
        let groups = build_author_groups(&rows);
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[0].author, "赤木リオ");
        assert_eq!(groups[0].organization, "クリムゾン");
        assert!(!groups[0].ambiguous);
        assert!(groups[1].ambiguous);
        assert!(groups[2].ambiguous);
        assert_eq!(groups[3].source, CreatorSource::ComicInfo);
    }

    #[test]
    fn context_text_distinguishes_one_and_many_authors() {
        let single = build_author_groups(&[row(1, "[サークル (作者)] a.cbz", "")]);
        assert_eq!(
            author_context_text(&single),
            "作者：作者 · 组织：サークル · 1 部"
        );
        let many = build_author_groups(&[
            row(1, "[サークル (作者A)] a.cbz", ""),
            row(2, "[作者B] b.cbz", ""),
        ]);
        assert_eq!(author_context_text(&many), "识别到 2 位作者 · 2 部");
    }
}
