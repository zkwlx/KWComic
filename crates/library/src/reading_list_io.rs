//! 阅读列表 CBL / CSV 导入导出（`docs/17` #22）。
//!
//! CBL = ComicRack 的 XML 阅读列表（Kavita / Chunky 等阅读器互导都用它）：
//! `<ReadingList><Name>…</Name><Books><Book Series="…" Number="…" Volume="…"/></Books></ReadingList>`。
//! CSV = 本模块自己的列（导出的文件 Excel 能直接打开，带 UTF-8 BOM）。
//! 匹配口径：CBL 按 series + number（可选 volume）在库里找书；CSV 有 hash 列时优先按哈希。
//! 导入总是**新建**一个列表（重名自动加「 (2)」后缀），不改动已有列表。

use crate::error::LibraryError;
use crate::metadata::{decode_entities, element_text};
use crate::metadata_writeback::escape_xml;
use crate::store::LibraryStore;

/// CBL / CSV 里的一条（按元数据描述，与路径无关）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListEntry {
    pub series: String,
    pub number: String,
    pub volume: String,
    /// CSV 专有：内容哈希（有就优先按它匹配）。
    pub hash: String,
}

/// 导入结果（界面提示用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListImportSummary {
    pub list_id: i64,
    pub list_name: String,
    /// 在库里找到并加进新列表的条数。
    pub matched: u32,
    /// 库里没有对应漫画的条数（跳过；CBL 靠元数据匹配，跨库有偏差很正常）。
    pub unmatched: u32,
}

impl LibraryStore {
    /// 导出阅读列表为 CBL（ComicRack XML，按列表顺序；没有元数据的书跳过并在返回值里计数）。
    pub fn export_reading_list_cbl(
        &self,
        list_id: i64,
    ) -> Result<(String, u32, u32), LibraryError> {
        let name = self.reading_list_name(list_id)?;
        let rows = self.reading_list_export_rows(list_id)?;
        let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
        xml.push_str("<ReadingList xmlns=\"http://www.w3.org/1999/xhtml\">\n");
        xml.push_str(&format!("  <Name>{}</Name>\n", escape_xml(&name)));
        xml.push_str("  <Books>\n");
        let (mut written, mut skipped) = (0u32, 0u32);
        for row in &rows {
            // CBL 靠 series + number 匹配，两个都没有就写不出有意义的条目
            if row.series.trim().is_empty() && row.number.trim().is_empty() {
                skipped += 1;
                continue;
            }
            let mut attributes = String::new();
            if !row.series.trim().is_empty() {
                attributes.push_str(&format!(" Series=\"{}\"", escape_xml(&row.series)));
            }
            if !row.number.trim().is_empty() {
                attributes.push_str(&format!(" Number=\"{}\"", escape_xml(&row.number)));
            }
            if !row.volume.trim().is_empty() {
                attributes.push_str(&format!(" Volume=\"{}\"", escape_xml(&row.volume)));
            }
            xml.push_str(&format!("    <Book {attributes}/>\n"));
            written += 1;
        }
        xml.push_str("  </Books>\n</ReadingList>\n");
        Ok((xml, written, skipped))
    }

    /// 导出阅读列表为 CSV（列：position,series,number,volume,title,fileName,hash；带 BOM）。
    /// 返回（文本, 行数）。
    pub fn export_reading_list_csv(&self, list_id: i64) -> Result<(String, u32), LibraryError> {
        let rows = self.reading_list_export_rows(list_id)?;
        let mut csv = String::from("\u{feff}position,series,number,volume,title,fileName,hash\n");
        for (index, row) in rows.iter().enumerate() {
            let fields = [
                (index + 1).to_string(),
                row.series.clone(),
                row.number.clone(),
                row.volume.clone(),
                row.title.clone(),
                row.file_name.clone(),
                row.hash.clone(),
            ];
            csv.push_str(
                &fields
                    .iter()
                    .map(|field| csv_field(field))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            csv.push('\n');
        }
        Ok((csv, rows.len() as u32))
    }

    /// 导入 CBL：按 `series` + `number`（可选 `volume`）匹配，新建一个列表。
    ///
    /// `fallback_name` 在 CBL 没写 `<Name>` 时用（一般是文件名）。
    pub fn import_reading_list_cbl(
        &self,
        xml: &str,
        fallback_name: &str,
    ) -> Result<ListImportSummary, LibraryError> {
        let name = element_text(xml, "Name").unwrap_or_default();
        let entries = parse_cbl_books(xml);
        if entries.is_empty() {
            return Err(LibraryError::Invalid(
                "CBL 里没有 <Book> 条目（不是 ComicRack 阅读列表？）".to_string(),
            ));
        }
        self.import_list_entries(&name, fallback_name, &entries)
    }

    /// 导入 CSV（本模块导出的列；表头大小写不敏感，`hash` / `series`+`number` 至少要有一组）。
    pub fn import_reading_list_csv(
        &self,
        csv: &str,
        fallback_name: &str,
    ) -> Result<ListImportSummary, LibraryError> {
        let rows = parse_csv(csv);
        let Some(header) = rows.first() else {
            return Err(LibraryError::Invalid("CSV 是空的".to_string()));
        };
        let index_of = |name: &str| {
            header
                .iter()
                .position(|column| column.trim().eq_ignore_ascii_case(name))
        };
        let columns = (
            index_of("hash"),
            index_of("series"),
            index_of("number"),
            index_of("volume"),
        );
        if columns.0.is_none() && (columns.1.is_none() || columns.2.is_none()) {
            return Err(LibraryError::Invalid(
                "CSV 需要 hash 列，或 series + number 列".to_string(),
            ));
        }
        let mut entries = Vec::new();
        for row in rows.iter().skip(1) {
            if row.iter().all(|field| field.trim().is_empty()) {
                continue;
            }
            let value = |index: Option<usize>| {
                index
                    .and_then(|index| row.get(index))
                    .map(|field| field.trim().to_string())
                    .unwrap_or_default()
            };
            entries.push(ListEntry {
                hash: value(columns.0),
                series: value(columns.1),
                number: value(columns.2),
                volume: value(columns.3),
            });
        }
        if entries.is_empty() {
            return Err(LibraryError::Invalid("CSV 里没有数据行".to_string()));
        }
        self.import_list_entries("", fallback_name, &entries)
    }

    /// 建一个新列表并按顺序归属匹配到的漫画。
    fn import_list_entries(
        &self,
        name: &str,
        fallback_name: &str,
        entries: &[ListEntry],
    ) -> Result<ListImportSummary, LibraryError> {
        let base = if name.trim().is_empty() {
            fallback_name
        } else {
            name
        };
        let list_name = self.unique_list_name(base)?;
        let list = self.create_reading_list(&list_name)?;
        let (mut matched, mut unmatched) = (0u32, 0u32);
        for entry in entries {
            match self.find_comic_for_entry(entry)? {
                Some(comic_id) => {
                    self.set_comic_in_list(comic_id, list.id, true)?;
                    matched += 1;
                }
                None => unmatched += 1,
            }
        }
        Ok(ListImportSummary {
            list_id: list.id,
            list_name,
            matched,
            unmatched,
        })
    }

    fn reading_list_name(&self, list_id: i64) -> Result<String, LibraryError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT name FROM reading_list WHERE id = ?1",
                [list_id],
                |row| row.get(0),
            )
            .map_err(|_| LibraryError::NotFound(format!("阅读列表 {list_id}")))
    }

    /// 供导出的行（按列表顺序；元数据取 comic_info，标题空则用文件名）。
    fn reading_list_export_rows(&self, list_id: i64) -> Result<Vec<ListExportRow>, LibraryError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT ci.series, ci.number, ci.volume,
                    COALESCE(NULLIF(ci.title, ''), c.file_name), c.file_name, ci.hash
             FROM comic_reading_list cr
             JOIN comic c ON c.id = cr.comic_id
             JOIN comic_info ci ON ci.id = c.comic_info_id
             WHERE cr.reading_list_id = ?1
             ORDER BY cr.ordering, c.id",
        )?;
        let rows = statement.query_map([list_id], |row| {
            Ok(ListExportRow {
                series: row.get(0)?,
                number: row.get(1)?,
                volume: row.get(2)?,
                title: row.get(3)?,
                file_name: row.get(4)?,
                hash: row.get(5)?,
            })
        })?;
        let mut exports = Vec::new();
        for row in rows {
            exports.push(row?);
        }
        Ok(exports)
    }

    /// 按条目找库里的漫画：hash 优先（CSV），否则 series + number（volume 两边都有才比对）。
    fn find_comic_for_entry(&self, entry: &ListEntry) -> Result<Option<i64>, LibraryError> {
        if !entry.hash.trim().is_empty() {
            let connection = self.connection()?;
            let id = connection
                .query_row(
                    "SELECT c.id FROM comic c
                     JOIN comic_info ci ON ci.id = c.comic_info_id
                     WHERE ci.hash = ?1
                     ORDER BY c.id LIMIT 1",
                    [entry.hash.trim()],
                    |row| row.get::<_, i64>(0),
                )
                .ok();
            if id.is_some() {
                return Ok(id);
            }
        }
        let series = entry.series.trim();
        if series.is_empty() || entry.number.trim().is_empty() {
            return Ok(None);
        }
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT c.id, ci.number, ci.volume
             FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
             WHERE lower(ci.series) = lower(?1)
             ORDER BY c.id",
        )?;
        let rows = statement.query_map([series], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (comic_id, number, volume) = row?;
            if !same_text(&number, &entry.number) {
                continue;
            }
            let requested_volume = entry.volume.trim();
            if !requested_volume.is_empty()
                && !volume.trim().is_empty()
                && !same_text(&volume, requested_volume)
            {
                continue;
            }
            return Ok(Some(comic_id));
        }
        Ok(None)
    }

    /// 给导入的列表挑一个不重名的名字（`base`、`base (2)`…；空名退化到「导入的阅读列表」）。
    fn unique_list_name(&self, base: &str) -> Result<String, LibraryError> {
        let trimmed = base.trim();
        let trimmed = if trimmed.is_empty() {
            "导入的阅读列表"
        } else {
            trimmed
        };
        let mut base: String = trimmed.chars().take(60).collect();
        if base.trim().is_empty() {
            base = "导入的阅读列表".to_string();
        }
        let existing: std::collections::HashSet<String> = self
            .list_reading_lists()?
            .into_iter()
            .map(|list| list.name)
            .collect();
        for index in 1..=99 {
            let candidate = if index == 1 {
                base.clone()
            } else {
                format!("{base} ({index})")
            };
            if !existing.contains(&candidate) {
                return Ok(candidate);
            }
        }
        Err(LibraryError::Invalid(
            "同名阅读列表太多，先清理一批再导入".to_string(),
        ))
    }
}

/// 导出用的一行。
#[derive(Debug, Clone)]
struct ListExportRow {
    series: String,
    number: String,
    volume: String,
    title: String,
    file_name: String,
    hash: String,
}

/// 文本“同一个值”判定：忽略大小写与首尾空白，数字再按数值比（`1` = `01` = `1.0`）。
fn same_text(left: &str, right: &str) -> bool {
    let left = left.trim();
    let right = right.trim();
    if left.eq_ignore_ascii_case(right) {
        return true;
    }
    match (left.parse::<f64>(), right.parse::<f64>()) {
        (Ok(left), Ok(right)) => (left - right).abs() < f64::EPSILON,
        _ => false,
    }
}

/// 抠出 CBL 里的 `<Book>` 条目（容错：属性顺序随意、命名空间前缀忽略、`<Books>` 不算）。
fn parse_cbl_books(xml: &str) -> Vec<ListEntry> {
    let mut entries = Vec::new();
    let mut rest = xml;
    while let Some(position) = rest.find("<Book") {
        let after = &rest[position + "<Book".len()..];
        // `<Books>` 的前缀也是 `<Book`：后面紧跟 `>` / 空白 / `/` 才是 Book 标签
        let is_book = after
            .chars()
            .next()
            .is_some_and(|ch| ch == '>' || ch == '/' || ch.is_whitespace());
        let Some(tag_end) = after.find('>') else {
            break;
        };
        if is_book {
            let tag = &after[..tag_end];
            let entry = ListEntry {
                series: attribute(tag, "Series").unwrap_or_default(),
                number: attribute(tag, "Number").unwrap_or_default(),
                volume: attribute(tag, "Volume").unwrap_or_default(),
                hash: String::new(),
            };
            if !entry.series.is_empty() || !entry.number.is_empty() {
                entries.push(entry);
            }
        }
        rest = &after[tag_end..];
    }
    entries
}

/// 从标签文本里取属性（大小写敏感的精确名；CBL 的属性名是固定的）。
fn attribute(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    let value = decode_entities(tag[start..end].trim());
    if value.is_empty() { None } else { Some(value) }
}

/// 最小 RFC4180 读取器（引号包裹、`""` 转义、CRLF；只用于本模块的导出表与常见第三方 CSV）。
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            match ch {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                }
                other => field.push(other),
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() => in_quotes = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            other => field.push(other),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// CSV 字段转义（含逗号 / 引号 / 换行的字段整体加引号，内部引号翻倍）。
fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata_edit::MetadataPatch;
    use crate::query::SearchQuery;
    use crate::scan::{ScanOptions, scan_library};
    use std::io::Write;
    use std::path::Path;

    /// 建库 + `numbers.len()` 本 CBZ，各自的 series/number/volume 写进库；
    /// 返回（临时目录, store, 按文件名 `book-0.cbz`… 顺序的 comic id）。
    fn seeded(
        dir: &Path,
        name: &str,
        series: &str,
        books: &[(&str, &str)],
    ) -> (tempfile::TempDir, LibraryStore, Vec<i64>) {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir, name).expect("建库");
        for index in 0..books.len() {
            // 每本内容不同（否则同内容会撞同一个 hash / comic_info，元数据互相覆盖）
            write_cbz(&dir.join(format!("book-{index}.cbz")), index as u8);
        }
        scan_library(&store, ScanOptions::default()).expect("扫描");
        let rows = store.list_comics(100).expect("列表");
        let mut ids = Vec::new();
        for (index, (number, volume)) in books.iter().enumerate() {
            let file_name = format!("book-{index}.cbz");
            let comic_id = rows
                .iter()
                .find(|row| row.file_name == file_name)
                .expect("入库")
                .id;
            store
                .update_metadata(
                    comic_id,
                    &MetadataPatch {
                        series: Some(series.to_string()),
                        number: Some(number.to_string()),
                        volume: Some(volume.to_string()),
                        ..MetadataPatch::default()
                    },
                    None,
                    1_700_000_000,
                )
                .expect("写元数据");
            ids.push(comic_id);
        }
        (temp, store, ids)
    }

    fn write_cbz(path: &Path, seed: u8) {
        let file = std::fs::File::create(path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        for page in 1..=3 {
            writer
                .start_file(
                    format!("{page:03}.png"),
                    zip::write::SimpleFileOptions::default(),
                )
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([seed * 40 + page, 60, 80, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("写图片");
        }
        writer.finish().expect("收尾");
    }

    fn list_file_names(store: &LibraryStore, list_id: i64) -> Vec<String> {
        store
            .search(&SearchQuery {
                list_id: Some(list_id),
                limit: 0,
                ..SearchQuery::default()
            })
            .expect("查询")
            .into_iter()
            .map(|row| row.file_name)
            .collect()
    }

    /// CBL 往返：按 series + number 匹配（目标库文件名 / 内容都不同也能对上），顺序保持。
    #[test]
    fn cbl_round_trips_by_series_and_number_in_order() {
        let dir_a = tempfile::tempdir().expect("tempdir A");
        let (_temp_a, store_a, ids_a) = seeded(
            dir_a.path(),
            "源库",
            "星落",
            &[("1", "1"), ("2", "1"), ("3", "1")],
        );
        let list = store_a.create_reading_list("周末").expect("列表");
        // 故意按 2、1 的顺序加入
        store_a
            .set_comic_in_list(ids_a[1], list.id, true)
            .expect("加 2");
        store_a
            .set_comic_in_list(ids_a[0], list.id, true)
            .expect("加 1");

        let (xml, written, skipped) = store_a.export_reading_list_cbl(list.id).expect("导出");
        assert_eq!((written, skipped), (2, 0));
        assert!(xml.contains("<Name>周末</Name>"), "{xml}");
        assert!(
            xml.contains("Series=\"星落\" Number=\"2\""),
            "应带 Series/Number：{xml}"
        );
        assert_eq!(xml.matches("<Book ").count(), 2);

        let dir_b = tempfile::tempdir().expect("tempdir B");
        let (_temp_b, store_b, _ids_b) = seeded(
            dir_b.path(),
            "目标库",
            "星落",
            &[("1", "1"), ("2", "1"), ("3", "1")],
        );
        let summary = store_b
            .import_reading_list_cbl(&xml, "fallback")
            .expect("导入");
        assert_eq!((summary.matched, summary.unmatched), (2, 0));
        assert_eq!(summary.list_name, "周末");
        assert_eq!(
            list_file_names(&store_b, summary.list_id),
            vec!["book-1.cbz", "book-0.cbz"],
            "按 CBL 顺序归属"
        );

        // 再导入一次：重名自动加后缀，不改已有列表
        let again = store_b
            .import_reading_list_cbl(&xml, "fallback")
            .expect("再导入");
        assert_eq!(again.list_name, "周末 (2)");
        assert_eq!(list_file_names(&store_b, again.list_id).len(), 2);
    }

    /// CSV 往返：同一份内容（同哈希）搬库也能匹配；不认识的哈希算未匹配。
    #[test]
    fn csv_round_trips_by_hash() {
        let dir_a = tempfile::tempdir().expect("tempdir A");
        let (_temp_a, store_a, ids_a) = seeded(
            dir_a.path(),
            "源库",
            "星落",
            &[("1", "1"), ("2", "1"), ("3", "1")],
        );
        let list = store_a.create_reading_list("备选").expect("列表");
        store_a
            .set_comic_in_list(ids_a[0], list.id, true)
            .expect("加 1");
        store_a
            .set_comic_in_list(ids_a[2], list.id, true)
            .expect("加 3");
        let (csv, rows) = store_a.export_reading_list_csv(list.id).expect("导出");
        assert_eq!(rows, 2);
        assert!(csv.starts_with('\u{feff}'), "导出带 BOM（Excel 中文友好）");

        // 目标库：内容相同（哈希相同）但元数据完全不同 → 只能靠 hash 匹配
        let dir_b = tempfile::tempdir().expect("tempdir B");
        let (_temp_b, store_b, _ids_b) = seeded(
            dir_b.path(),
            "目标库",
            "另一个系列",
            &[("9", "9"), ("8", "9"), ("7", "9")],
        );
        let summary = store_b
            .import_reading_list_csv(&csv, "备选导入")
            .expect("导入");
        assert_eq!((summary.matched, summary.unmatched), (2, 0));
        assert_eq!(
            list_file_names(&store_b, summary.list_id),
            vec!["book-0.cbz", "book-2.cbz"]
        );

        // 追加一行不存在的哈希：算未匹配
        let csv_with_bad = format!("{csv}9,,,,,not-a-real-hash\n");
        let summary = store_b
            .import_reading_list_csv(&csv_with_bad, "带坏行")
            .expect("导入");
        assert_eq!((summary.matched, summary.unmatched), (2, 1));
    }

    /// CBL 匹配容错：数字 01 = 1；volume 两边都有时不符的算未匹配。
    #[test]
    fn cbl_matching_tolerates_leading_zeros_and_filters_volume() {
        let dir_a = tempfile::tempdir().expect("tempdir A");
        let (_temp_a, store_a, ids_a) =
            seeded(dir_a.path(), "源库", "星落", &[("01", "1"), ("02", "2")]);
        let list = store_a.create_reading_list("卷").expect("列表");
        for id in &ids_a {
            store_a.set_comic_in_list(*id, list.id, true).expect("加");
        }
        let (xml, written, _) = store_a.export_reading_list_cbl(list.id).expect("导出");
        assert_eq!(written, 2);

        // 目标库：number 去掉了前导零；第 2 本的 volume 与 CBL 不符
        let dir_b = tempfile::tempdir().expect("tempdir B");
        let (_temp_b, store_b, _ids_b) =
            seeded(dir_b.path(), "目标库", "星落", &[("1", "1"), ("2", "9")]);
        let summary = store_b.import_reading_list_cbl(&xml, "卷").expect("导入");
        assert_eq!(
            (summary.matched, summary.unmatched),
            (1, 1),
            "01=1 能匹配；volume 2 vs 9 不匹配"
        );
        assert_eq!(
            list_file_names(&store_b, summary.list_id),
            vec!["book-0.cbz"]
        );
    }

    /// 格式不对时给可读错误。
    #[test]
    fn rejects_malformed_files_with_readable_errors() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_temp, store, _ids) = seeded(dir.path(), "库", "星落", &[("1", "1")]);
        let empty_cbl = "<ReadingList><Name>x</Name><Books></Books></ReadingList>";
        assert!(matches!(
            store.import_reading_list_cbl(empty_cbl, "f"),
            Err(LibraryError::Invalid(_))
        ));
        assert!(matches!(
            store.import_reading_list_csv("a,b\n1,2\n", "f"),
            Err(LibraryError::Invalid(_))
        ));
        assert!(matches!(
            store.export_reading_list_cbl(999),
            Err(LibraryError::NotFound(_))
        ));
    }
}
