//! `comic_fts` 全文索引（见 `docs/03` 第 2.5 节、`docs/05` LIB-10 的“裸文本排序优化”）。
//!
//! 唯一写入方：本模块（`comic_fts` 虚拟表与三个同步触发器；内容表是 `comic_info`）。
//! 消费方：`query::LibraryStore::search` 的**相关度排序**（不做过滤，见下方说明）。
//!
//! 为什么只用于排序：FTS5 的 `unicode61` 是**分词**匹配，而我们的裸文本过滤一直是子串
//! `LIKE`（`docs/05` LIB-10 语义规则 6）。若用 FTS 命中集取交集，`fall` 这类“词中间片段”
//! 会漏结果（`starfall` 是单个 token）。因此过滤仍走 `LIKE` 保证召回，FTS 只把命中
//! token/前缀的行排到前面（`bm25`，越小越相关）。中文串不做 FTS（unicode61 不分词），
//! 与 `docs/03` 的中文说明一致。

use rusqlite::types::Value;

use crate::error::LibraryError;
use crate::store::LibraryStore;

impl LibraryStore {
    /// 建全文索引（首次创建时重建一次；后续由触发器保持同步）。
    pub fn migrate_fts(&self) -> Result<(), LibraryError> {
        let connection = self.connection()?;
        let existed: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'comic_fts')",
            [],
            |row| row.get(0),
        )?;
        connection.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS comic_fts USING fts5(
                 title, series, writer, publisher, genre, summary,
                 content = 'comic_info', content_rowid = 'id',
                 tokenize = 'unicode61 remove_diacritics 2'
             );
             CREATE TRIGGER IF NOT EXISTS comic_fts_insert AFTER INSERT ON comic_info BEGIN
                 INSERT INTO comic_fts(rowid, title, series, writer, publisher, genre, summary)
                 VALUES (new.id, new.title, new.series, new.writer, new.publisher, new.genre, new.summary);
             END;
             CREATE TRIGGER IF NOT EXISTS comic_fts_delete AFTER DELETE ON comic_info BEGIN
                 INSERT INTO comic_fts(comic_fts, rowid, title, series, writer, publisher, genre, summary)
                 VALUES ('delete', old.id, old.title, old.series, old.writer, old.publisher, old.genre, old.summary);
             END;
             CREATE TRIGGER IF NOT EXISTS comic_fts_update AFTER UPDATE ON comic_info BEGIN
                 INSERT INTO comic_fts(comic_fts, rowid, title, series, writer, publisher, genre, summary)
                 VALUES ('delete', old.id, old.title, old.series, old.writer, old.publisher, old.genre, old.summary);
                 INSERT INTO comic_fts(rowid, title, series, writer, publisher, genre, summary)
                 VALUES (new.id, new.title, new.series, new.writer, new.publisher, new.genre, new.summary);
             END;",
        )?;
        if !existed {
            // 老库补建索引：外部内容表需要显式 rebuild 才能填满
            connection.execute("INSERT INTO comic_fts(comic_fts) VALUES('rebuild')", [])?;
            tracing::info!("已为现有元数据重建 comic_fts 全文索引");
        }
        Ok(())
    }

    /// 相关度排序片段：`(ORDER BY 前缀, MATCH 参数)`；查询不适合 FTS 时返回 `None`。
    ///
    /// 适用范围：单个裸文本词、含 ASCII 字母/数字、长度 ≥ 2 且不含 `*`/引号等 FTS 语法字符。
    pub(crate) fn fts_rank_clause(keyword: &str, placeholder: usize) -> Option<(String, Value)> {
        let term = keyword.trim();
        if term.chars().count() < 2 || term.chars().any(is_cjk) {
            return None;
        }
        if !term
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '\''))
        {
            return None;
        }
        // 短语前缀：`"term"*` 命中以该词开头的 token（不做子串匹配，避免改变召回）
        let match_query = format!("\"{term}\"*");
        let order = format!(
            "(SELECT bm25(comic_fts) FROM comic_fts WHERE comic_fts MATCH ?{placeholder} AND rowid = ci.id) IS NULL ASC,
             (SELECT bm25(comic_fts) FROM comic_fts WHERE comic_fts MATCH ?{placeholder} AND rowid = ci.id) ASC"
        );
        Some((order, Value::Text(match_query)))
    }
}

/// CJK 判断（与 `docs/03` 第 2.5 节的“含中文走 LIKE”一致）。
pub(crate) fn is_cjk(ch: char) -> bool {
    matches!(ch as u32,
        0x3000..=0x303F | 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FA1F)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::SearchQuery;

    /// 写一本带指定 ComicInfo 字段的 CBZ 并入库。
    fn write_and_scan(store: &LibraryStore, dir: &std::path::Path, file_name: &str, xml: &str) {
        use std::io::Write;
        let path = dir.join(file_name);
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        writer.write_all(xml.as_bytes()).expect("元数据");
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([12, 24, 36, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
        crate::scan::scan_library(store, crate::scan::ScanOptions::default()).expect("扫描");
    }

    fn fts_matches(store: &LibraryStore, term: &str) -> i64 {
        store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT COUNT(*) FROM comic_fts WHERE comic_fts MATCH ?1",
                [format!("\"{term}\"*")],
                |row| row.get(0),
            )
            .expect("查询索引")
    }

    #[test]
    fn ranks_ascii_terms_only() {
        assert!(LibraryStore::fts_rank_clause("starfall", 9).is_some());
        assert!(LibraryStore::fts_rank_clause("Star-Fall.01", 9).is_some());
        assert!(
            LibraryStore::fts_rank_clause("星落", 9).is_none(),
            "中文不做 FTS"
        );
        assert!(
            LibraryStore::fts_rank_clause("a", 9).is_none(),
            "单字符过短"
        );
        assert!(
            LibraryStore::fts_rank_clause("star fall", 9).is_none(),
            "多词交给语法层"
        );
        assert!(
            LibraryStore::fts_rank_clause("star*", 9).is_none(),
            "FTS 语法字符应拒绝"
        );
    }

    #[test]
    fn match_query_uses_phrase_prefix() {
        let (order, value) = LibraryStore::fts_rank_clause("starfall", 7).expect("应可用");
        assert!(order.contains("?7"), "{order}");
        assert_eq!(value, Value::Text("\"starfall\"*".to_string()));
    }

    #[test]
    fn fts_index_tracks_metadata_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_and_scan(
            &store,
            dir.path(),
            "a.cbz",
            "<ComicInfo><Series>Starfall</Series><Writer>Smith</Writer></ComicInfo>",
        );
        assert_eq!(fts_matches(&store, "starfall"), 1, "入库后应可命中");

        let comic_id = store.list_comics(1).expect("列表")[0].id;
        store.delete_metadata(comic_id).expect("清空元数据");
        assert_eq!(
            fts_matches(&store, "starfall"),
            0,
            "清空元数据后索引应同步（触发器）"
        );

        // 新入库的漫画同样进索引
        write_and_scan(
            &store,
            dir.path(),
            "b.cbz",
            "<ComicInfo><Series>Starfall</Series></ComicInfo>",
        );
        assert_eq!(fts_matches(&store, "starfall"), 1, "新记录应可命中");
    }

    #[test]
    fn fts_covers_extended_metadata_columns() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_and_scan(
            &store,
            dir.path(),
            "a.cbz",
            "<ComicInfo><Series>星落</Series><Penciller>Leefall</Penciller></ComicInfo>",
        );
        assert_eq!(fts_matches(&store, "leefall"), 1, "画师列应进入 FTS 索引");
        assert_eq!(fts_matches(&store, "unknown"), 0);
    }

    #[test]
    fn bare_text_ranks_token_prefix_matches_first_without_losing_recall() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        // zzz.cbz：series 是完整 token → FTS 命中（相关度优先）
        write_and_scan(
            &store,
            dir.path(),
            "zzz.cbz",
            "<ComicInfo><Series>Starfall</Series></ComicInfo>",
        );
        // aaa.cbz：writer 是 superstarfall（只有子串命中，FTS 不命中）——按文件名排序会更靠前
        write_and_scan(
            &store,
            dir.path(),
            "aaa.cbz",
            "<ComicInfo><Series>Other</Series><Writer>superstarfall</Writer></ComicInfo>",
        );

        let results = store
            .search(&SearchQuery {
                keyword: "starfall".to_string(),
                ..Default::default()
            })
            .expect("裸文本查询");
        assert_eq!(results.len(), 2, "子串命中不能因为 FTS 而丢失");
        assert_eq!(
            results[0].file_name, "zzz.cbz",
            "token 命中应排在子串命中之前"
        );
        assert_eq!(results[1].file_name, "aaa.cbz");
    }
}
