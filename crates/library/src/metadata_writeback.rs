//! 元数据写回 `ComicInfo.xml`（见 `docs/05` LIB-21 / `docs/03` 第 4.3 节）。
//!
//! 数据来源：库内 `comic_info`（`MetadataDetail`）。
//! 唯一写入方：本模块（ZIP 系原地重建、其它格式侧车 XML）。
//! 消费方：编辑器保存后的自动写回、右键「导出元数据到文件…」，以及其它阅读器读取的 ComicInfo.xml。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::LibraryError;
use crate::metadata_edit::MetadataDetail;
use crate::store::LibraryStore;

/// 写回模式（设置 `metadata.writebackMode`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritebackMode {
    /// ZIP 原地写回；其它格式同目录写 `同名.xml`。
    Sidecar,
    /// 从不写回（只存库内）。
    Skip,
}

impl WritebackMode {
    pub fn from_key(key: &str) -> Result<Self, LibraryError> {
        match key {
            "sidecar" => Ok(WritebackMode::Sidecar),
            "skip" => Ok(WritebackMode::Skip),
            other => Err(LibraryError::Invalid(format!(
                "未知写回模式: {other}（可选 sidecar / skip）"
            ))),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            WritebackMode::Sidecar => "sidecar",
            WritebackMode::Skip => "skip",
        }
    }
}

/// 写回结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WritebackOutcome {
    /// 未写回（模式为 skip）时为 None。
    pub target: Option<PathBuf>,
    /// 文件内容变化导致哈希更新。
    pub hash_changed: bool,
    /// 新哈希与库里另一条记录相同 → 已合并到该记录（返回存活记录 id，见 LIB-29）。
    pub merged_into: Option<i64>,
}

/// 需要的剩余空间系数（docs/03 第 4.3 节：≥ 文件大小 × 1.2）。
const SPACE_FACTOR: f64 = 1.2;

impl LibraryStore {
    /// 写回一部漫画的元数据（ZIP 原地 / 其它格式侧车）。
    pub fn writeback_metadata(
        &self,
        comic_id: i64,
        mode: WritebackMode,
        now: i64,
    ) -> Result<WritebackOutcome, LibraryError> {
        let mut detail = self.metadata_detail(comic_id)?;
        // 逐页索引（docs/03 §4.2）：有缓存就写进 <Pages>，没有就不输出这一段
        detail.pages = self.page_index(comic_id).unwrap_or_default();
        let (path, comic_info_id, old_hash) = self.comic_location(comic_id)?;
        if mode == WritebackMode::Skip {
            return Ok(WritebackOutcome {
                target: None,
                hash_changed: false,
                merged_into: None,
            });
        }

        let xml = comicinfo_xml(&detail);
        let (target, in_place) = if is_zip_archive(&path) {
            write_zip_in_place(&path, &xml)?;
            (path.clone(), true)
        } else {
            let sidecar = sidecar_path(&path);
            comic_core::fs::write_atomic(&sidecar, xml.as_bytes())?;
            (sidecar, false)
        };

        // ZIP 原地写回改变了文件内容 → 重算哈希（保持 id 与用户状态，见 LIB-21）
        let mut hash_changed = false;
        let mut merged_into = None;
        if in_place {
            let new_hash = comic_archive::content_hash(&path)?;
            if new_hash != old_hash {
                // 哈希登记与同内容记录合并都在 duplicates 模块（LIB-29 收口 LIB-21）
                merged_into = self.merge_comic_info_into_hash(comic_info_id, &new_hash, now)?;
                hash_changed = true;
            }
            let (size, mtime) = file_stamp(&path);
            self.connection()?.execute(
                "UPDATE comic SET size_bytes = ?1, mtime = ?2 WHERE id = ?3",
                rusqlite::params![size, mtime, comic_id],
            )?;
        }

        self.record_journal(
            now,
            "metadata_writeback",
            Some(comic_id),
            &format!("{} → {}", target.display(), mode.key()),
        )?;
        tracing::info!(comic_id, target = %target.display(), "元数据已写回文件");
        Ok(WritebackOutcome {
            target: Some(target),
            hash_changed,
            merged_into,
        })
    }

    /// 导出元数据到目录（LIB-21 的手动入口，不修改原文件）。
    pub fn export_metadata_dir(&self, comic_ids: &[i64], dir: &Path) -> Result<u32, LibraryError> {
        if comic_ids.is_empty() {
            return Err(LibraryError::Invalid("没有选中任何漫画".to_string()));
        }
        std::fs::create_dir_all(dir)?;
        let mut written = 0;
        for comic_id in comic_ids {
            let mut detail = self.metadata_detail(*comic_id)?;
            detail.pages = self.page_index(*comic_id).unwrap_or_default();
            let (path, _, _) = self.comic_location(*comic_id)?;
            let file_name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("comic-{comic_id}"));
            let target = dir.join(format!("{file_name}.xml"));
            comic_core::fs::write_atomic(&target, comicinfo_xml(&detail).as_bytes())?;
            written += 1;
        }
        tracing::info!(written, dir = %dir.display(), "已导出 ComicInfo.xml");
        Ok(written)
    }

    /// 写一条整理/写回审计（LIB-21；M5-5/M5-6 也会用）。
    pub fn record_journal(
        &self,
        at: i64,
        action: &str,
        comic_id: Option<i64>,
        detail: &str,
    ) -> Result<(), LibraryError> {
        self.connection()?.execute(
            "INSERT INTO organize_journal (at, action, comic_id, detail) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![at, action, comic_id, detail],
        )?;
        Ok(())
    }

    /// 漫画的文件路径 / 元数据 id / 当前哈希。
    pub(crate) fn comic_location(
        &self,
        comic_id: i64,
    ) -> Result<(PathBuf, i64, String), LibraryError> {
        let connection = self.connection()?;
        let (relative, info_id, hash) = connection
            .query_row(
                "SELECT c.path, info.id, info.hash
                 FROM comic c JOIN comic_info info ON info.id = c.comic_info_id
                 WHERE c.id = ?1",
                [comic_id],
                |row| {
                    Ok((
                        PathBuf::from(row.get::<_, String>(0)?),
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .map_err(|err| match err {
                rusqlite::Error::QueryReturnedNoRows => {
                    LibraryError::NotFound(format!("漫画 {comic_id}"))
                }
                other => other.into(),
            })?;
        // 库内路径是相对库根的（与 remove.rs 一致）
        Ok((self.root().join(relative), info_id, hash))
    }

    /// 库内相对路径（`comic.path`，与 `cover://` / 重命名共用同一口径）。
    pub fn comic_relative_path(&self, comic_id: i64) -> Result<Option<String>, LibraryError> {
        let connection = self.connection()?;
        Ok(connection
            .query_row("SELECT path FROM comic WHERE id = ?1", [comic_id], |row| {
                row.get::<_, String>(0)
            })
            .ok())
    }
}

/// 生成 ComicInfo.xml（固定字段顺序、省略空字段；XML 特殊字符转义）。
pub fn comicinfo_xml(detail: &MetadataDetail) -> String {
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ComicInfo>\n");
    let mut push = |tag: &str, value: &str| {
        if !value.trim().is_empty() {
            xml.push_str(&format!("  <{tag}>{}</{tag}>\n", escape_xml(value)));
        }
    };
    push("Title", &detail.title);
    push("Series", &detail.series);
    push("Number", &detail.number);
    push("Volume", &detail.volume);
    push("AlternateSeries", &detail.alternate_series);
    push("AlternateNumber", &detail.alternate_number);
    push("Writer", &detail.writer);
    push("Penciller", &detail.penciller);
    push("Inker", &detail.inker);
    push("Colorist", &detail.colorist);
    push("Letterer", &detail.letterer);
    push("CoverArtist", &detail.cover_artist);
    push("Editor", &detail.editor);
    push("Publisher", &detail.publisher);
    push("Genre", &detail.genre);
    push("Summary", &detail.summary);
    push("Notes", &detail.notes);
    push("Imprint", &detail.imprint);
    push("Format", &detail.format);
    push("Web", &detail.web);
    push("LanguageISO", &detail.language_iso);
    push("Characters", &detail.characters);
    push("Teams", &detail.teams);
    push("Locations", &detail.locations);
    push("ScanInformation", &detail.scan_information);
    push("StoryArc", &detail.story_arc);
    push("SeriesGroup", &detail.series_group);
    push("AgeRating", &detail.age_rating);
    push("MainCharacterOrTeam", &detail.main_character_or_team);
    push("Review", &detail.review);
    // 数字字段：只在有值时写入
    if let Some(count) = detail.count {
        xml.push_str(&format!("  <Count>{count}</Count>\n"));
    }
    if let Some(count) = detail.alternate_count {
        xml.push_str(&format!("  <AlternateCount>{count}</AlternateCount>\n"));
    }
    if let Some(year) = detail.year {
        xml.push_str(&format!("  <Year>{year}</Year>\n"));
    }
    if let Some(month) = detail.month {
        xml.push_str(&format!("  <Month>{month}</Month>\n"));
    }
    if let Some(day) = detail.day {
        xml.push_str(&format!("  <Day>{day}</Day>\n"));
    }
    if detail.black_and_white {
        xml.push_str("  <BlackAndWhite>true</BlackAndWhite>\n");
    }
    if let Some(rating) = detail.community_rating {
        xml.push_str(&format!("  <CommunityRating>{rating}</CommunityRating>\n"));
    }
    // 逐页信息（docs/03 §4.2）：有逐页索引缓存才输出；`Image` 0 起（ComicInfo 约定），
    // 尺寸 / 跨页标记来自阅读器探测，封面页标 FrontCover（供其它阅读器直接使用）。
    if !detail.pages.is_empty() {
        xml.push_str("  <Pages>\n");
        for page in &detail.pages {
            let mut attributes = format!("Image=\"{}\"", page.page.saturating_sub(1));
            if let Some(width) = page.width {
                attributes.push_str(&format!(" ImageWidth=\"{width}\""));
            }
            if let Some(height) = page.height {
                attributes.push_str(&format!(" ImageHeight=\"{height}\""));
            }
            if page.is_double_page {
                attributes.push_str(" DoublePage=\"true\"");
            }
            if page.page == detail.cover_page {
                attributes.push_str(" Type=\"FrontCover\"");
            }
            xml.push_str(&format!("    <Page {attributes}/>\n"));
        }
        xml.push_str("  </Pages>\n");
    }
    xml.push_str("</ComicInfo>\n");
    xml
}

/// XML 文本转义（与 ComicRack 的写法一致：只转义必要字符）。
pub(crate) fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// ZIP 系（CBZ / ZIP）才支持原地写回。
pub fn is_zip_archive(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|value| value.to_str())
            .map(|value| value.to_ascii_lowercase())
            .as_deref(),
        Some("cbz") | Some("zip")
    )
}

/// 侧车 XML 路径：`书.cbr` → `书.cbr.xml`（与 YACReader 的 sidecar 约定一致，不覆盖同名文件）。
pub fn sidecar_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "comic".to_string());
    name.push_str(".xml");
    path.with_file_name(name)
}

/// 原地重建 ZIP：保留条目顺序与压缩方式，替换或新增 `ComicInfo.xml`。
///
/// 流程遵循 `docs/03` 第 4.3 节：临时文件 → fsync → 原子替换；
/// 目标被占用（PermissionDenied / WouldBlock）时重试 2 次。
pub fn write_zip_in_place(path: &Path, xml: &str) -> Result<(), LibraryError> {
    ensure_write_space(path)?;
    let temporary = temporary_path(path);
    let mut last_error: Option<LibraryError> = None;
    for attempt in 0..3 {
        match rebuild_zip(path, &temporary, xml) {
            Ok(()) => {
                last_error = None;
                break;
            }
            Err(err) => {
                let retryable = matches!(
                    &err,
                    LibraryError::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied
                        || io.kind() == std::io::ErrorKind::WouldBlock
                );
                tracing::warn!(attempt, path = %path.display(), error = %err, "写回失败");
                let _ = std::fs::remove_file(&temporary);
                last_error = Some(err);
                if !retryable || attempt == 2 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
    if let Some(err) = last_error {
        return Err(err);
    }
    std::fs::rename(&temporary, path)?;
    Ok(())
}

/// 重建 ZIP 到临时文件（不触碰原文件）。
fn rebuild_zip(path: &Path, temporary: &Path, xml: &str) -> Result<(), LibraryError> {
    let source = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(source)
        .map_err(|err| LibraryError::Invalid(format!("不是有效的 ZIP: {err}")))?;
    let target = std::fs::File::create(temporary)?;
    let mut writer = zip::ZipWriter::new(target);

    let mut replaced = false;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|err| LibraryError::Invalid(format!("读取条目失败: {err}")))?;
        let name = entry.name().to_string();
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(entry.compression())
            .large_file(entry.size() > u32::MAX as u64);
        if is_comicinfo_name(&name) {
            writer
                .start_file(name, options)
                .map_err(|err| LibraryError::Invalid(format!("写入 ComicInfo 失败: {err}")))?;
            writer.write_all(xml.as_bytes())?;
            replaced = true;
            continue;
        }
        writer
            .start_file(name, options)
            .map_err(|err| LibraryError::Invalid(format!("写入条目失败: {err}")))?;
        let mut buffer = vec![0_u8; 64 * 1024];
        loop {
            let read = entry.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            writer.write_all(&buffer[..read])?;
        }
    }
    if !replaced {
        writer
            .start_file(
                "ComicInfo.xml",
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .map_err(|err| LibraryError::Invalid(format!("新增 ComicInfo 失败: {err}")))?;
        writer.write_all(xml.as_bytes())?;
    }
    let mut finished = writer
        .finish()
        .map_err(|err| LibraryError::Invalid(format!("收尾失败: {err}")))?;
    // 数据落盘后再替换（docs/03 第 4.3 节）
    finished.flush()?;
    finished.sync_all()?;
    Ok(())
}

fn is_comicinfo_name(name: &str) -> bool {
    let trimmed = name.trim_start_matches("./");
    let last = trimmed.rsplit('/').next().unwrap_or(trimmed);
    last.eq_ignore_ascii_case("ComicInfo.xml") && !name.contains("__MACOSX")
}

/// 临时文件：`书.cbz` → `书.cbz.tmp`。
fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "comic".to_string());
    name.push_str(".tmp");
    path.with_file_name(name)
}

/// 写回前检查：可写 + 剩余空间 ≥ 文件大小 × 1.2（docs/03 第 4.3 节）。
fn ensure_write_space(path: &Path) -> Result<(), LibraryError> {
    let metadata = std::fs::metadata(path)?;
    if metadata.permissions().readonly() {
        return Err(LibraryError::Invalid(format!(
            "文件只读，无法写回: {}",
            path.display()
        )));
    }
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let available = fs4::available_space(dir)?;
    let required = (metadata.len() as f64 * SPACE_FACTOR) as u64;
    if available < required {
        return Err(LibraryError::Invalid(format!(
            "剩余空间不足：需要约 {} MB，可用 {} MB",
            required / (1024 * 1024),
            available / (1024 * 1024)
        )));
    }
    Ok(())
}

fn file_stamp(path: &Path) -> (i64, i64) {
    let Ok(metadata) = std::fs::metadata(path) else {
        return (0, 0);
    };
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    (metadata.len() as i64, mtime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata_edit::MetadataPatch;

    /// docs/17 #7a：新增字段要能写回 ComicInfo.xml（只有非空/为真的才写）。
    #[test]
    fn writes_new_v2_fields_into_xml() {
        let detail = MetadataDetail {
            series: "星落".to_string(),
            imprint: "某某分社".to_string(),
            format: "Annual".to_string(),
            web: "https://x.test".to_string(),
            language_iso: "zh-CN".to_string(),
            black_and_white: true,
            characters: "阿光, 小满".to_string(),
            teams: "夜航队".to_string(),
            locations: "轨道站".to_string(),
            scan_information: "自扫".to_string(),
            story_arc: "归途".to_string(),
            series_group: "星落宇宙".to_string(),
            age_rating: "Teen".to_string(),
            community_rating: Some(4.5),
            main_character_or_team: "阿光".to_string(),
            review: "很好".to_string(),
            year: Some(2024),
            month: Some(5),
            day: Some(6),
            ..MetadataDetail::default()
        };
        let xml = comicinfo_xml(&detail);
        for expected in [
            "<Imprint>某某分社</Imprint>",
            "<Format>Annual</Format>",
            "<Web>https://x.test</Web>",
            "<LanguageISO>zh-CN</LanguageISO>",
            "<BlackAndWhite>true</BlackAndWhite>",
            "<Characters>阿光, 小满</Characters>",
            "<Teams>夜航队</Teams>",
            "<Locations>轨道站</Locations>",
            "<ScanInformation>自扫</ScanInformation>",
            "<StoryArc>归途</StoryArc>",
            "<SeriesGroup>星落宇宙</SeriesGroup>",
            "<AgeRating>Teen</AgeRating>",
            "<CommunityRating>4.5</CommunityRating>",
            "<MainCharacterOrTeam>阿光</MainCharacterOrTeam>",
            "<Review>很好</Review>",
            "<Year>2024</Year>",
            "<Month>5</Month>",
            "<Day>6</Day>",
        ] {
            assert!(xml.contains(expected), "XML 缺 {expected}：\n{xml}");
        }
        // 空字段 / 假值不写：默认详情只留一个空壳
        let empty = comicinfo_xml(&MetadataDetail::default());
        assert!(!empty.contains("<BlackAndWhite>"));
        assert!(!empty.contains("<Month>"));
    }

    /// 逐页索引写回（`docs/12` R11 第②步 / `docs/03` §4.2）：`<Pages>` 里
    /// 宽页标 `DoublePage`、封面页标 `FrontCover`；没有缓存不输出这一段。
    #[test]
    fn writes_page_index_into_pages_element() {
        use crate::metadata_edit::PageIndexRow;

        let detail = MetadataDetail {
            cover_page: 2,
            pages: vec![
                PageIndexRow {
                    page: 1,
                    width: Some(1600),
                    height: Some(2400),
                    is_double_page: false,
                },
                PageIndexRow {
                    page: 2,
                    width: Some(3200),
                    height: Some(2400),
                    is_double_page: true,
                },
                PageIndexRow {
                    page: 3,
                    width: None,
                    height: None,
                    is_double_page: false,
                },
            ],
            ..MetadataDetail::default()
        };
        let xml = comicinfo_xml(&detail);
        assert!(xml.contains("<Pages>"), "有索引就输出 <Pages>：\n{xml}");
        assert!(xml.contains(r#"<Page Image="0" ImageWidth="1600" ImageHeight="2400"/>"#));
        assert!(xml.contains(
            r#"<Page Image="1" ImageWidth="3200" ImageHeight="2400" DoublePage="true" Type="FrontCover"/>"#
        ));
        assert!(xml.contains(r#"<Page Image="2"/>"#), "没有尺寸也要保留页码");
        assert!(
            !comicinfo_xml(&MetadataDetail::default()).contains("<Pages>"),
            "没有逐页缓存就不输出"
        );
    }

    /// 端到端：库里有 `page_index` 时，写回 ZIP 内的 ComicInfo.xml 要带 `<Pages>`。
    #[test]
    fn writeback_includes_stored_page_index() {
        let (_dir, store, cbz_id, _cbr_id) = seeded();
        {
            let connection = store.connection().expect("连接");
            let info_id: i64 = connection
                .query_row(
                    "SELECT comic_info_id FROM comic WHERE id = ?1",
                    [cbz_id],
                    |row| row.get(0),
                )
                .expect("comic_info 外键");
            connection
                .execute(
                    "INSERT INTO page_index (comic_info_id, page, width, height, is_double_page)
                     VALUES (?1, 1, 1600, 2400, 0), (?1, 2, 3200, 2400, 1)",
                    [info_id],
                )
                .expect("插入逐页索引");
        }
        let patch = MetadataPatch {
            series: Some("带逐页索引".to_string()),
            ..MetadataPatch::default()
        };
        store
            .update_metadata(cbz_id, &patch, None, 1_700_000_000)
            .expect("编辑");
        store
            .writeback_metadata(cbz_id, WritebackMode::Sidecar, 1_700_000_100)
            .expect("写回");

        let (path, _, _) = store.comic_location(cbz_id).expect("位置");
        let file = std::fs::File::open(&path).expect("打开");
        let mut archive = zip::ZipArchive::new(file).expect("解析");
        let mut xml = String::new();
        archive
            .by_name("ComicInfo.xml")
            .expect("ComicInfo")
            .read_to_string(&mut xml)
            .expect("读取");
        assert!(xml.contains("<Pages>"), "写回应带逐页索引：\n{xml}");
        assert!(xml.contains(r#"ImageWidth="3200" ImageHeight="2400" DoublePage="true""#));
    }

    /// 建库 + 一本 CBZ（含 ComicInfo.xml 与两页 PNG）与一本 CBR（裸文件占位）。
    fn seeded() -> (tempfile::TempDir, LibraryStore, i64, i64) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let cbz_path = dir.path().join("book.cbz");
        write_zip(&cbz_path, true);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let rows = store.list_comics(10).expect("列表");
        let cbz_id = rows
            .iter()
            .find(|row| row.file_name == "book.cbz")
            .expect("CBZ 入库")
            .id;
        // 侧车分支样本：非 ZIP 扩展名（内容无所谓，写回只按扩展名决定策略）
        std::fs::copy(dir.path().join("book.cbz"), dir.path().join("other.cbr")).expect("复制");
        let cbr_id = {
            let connection = store.connection().expect("连接");
            connection
                .execute(
                    "INSERT INTO comic_info (hash, num_pages, title, added) VALUES ('sidecar-hash', 2, 'Other', 0)",
                    [],
                )
                .expect("插入 comic_info");
            let info_id = connection.last_insert_rowid();
            connection
                .execute(
                    "INSERT INTO comic (parent_id, comic_info_id, file_name, path, size_bytes, mtime, added)
                     VALUES (0, ?1, 'other.cbr', 'other.cbr', 1024, 0, 0)",
                    [info_id],
                )
                .expect("插入 comic");
            connection.last_insert_rowid()
        };
        (dir, store, cbz_id, cbr_id)
    }

    fn write_zip(path: &Path, with_comicinfo: bool) {
        let file = std::fs::File::create(path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        if with_comicinfo {
            writer.start_file("ComicInfo.xml", options).expect("条目");
            writer
                .write_all(
                    b"<ComicInfo><Series>Starfall</Series><Writer>Smith</Writer></ComicInfo>",
                )
                .expect("元数据");
        }
        for page in 1..=2 {
            writer
                .start_file(format!("{page:03}.png"), options)
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([10, 20, 30, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("图片");
        }
        writer.finish().expect("收尾");
    }

    #[test]
    fn builds_comicinfo_xml_with_escaping() {
        let detail = MetadataDetail {
            series: "星落 & <伙伴>".to_string(),
            number: "7".to_string(),
            count: Some(12),
            year: Some(2024),
            writer: "Smith".to_string(),
            ..MetadataDetail::default()
        };
        let xml = comicinfo_xml(&detail);
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
        assert!(xml.contains("<Series>星落 &amp; &lt;伙伴&gt;</Series>"));
        assert!(xml.contains("<Number>7</Number>"));
        assert!(xml.contains("<Count>12</Count>"));
        assert!(xml.contains("<Year>2024</Year>"));
        assert!(!xml.contains("<Title></Title>"), "空字段应省略");
        // 幂等：同样输入生成同样输出（LIB-21 验收）
        assert_eq!(xml, comicinfo_xml(&detail));
    }

    #[test]
    fn writes_zip_in_place_and_preserves_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("book.cbz");
        write_zip(&path, true);
        let before = comic_archive::content_hash(&path).expect("哈希");

        write_zip_in_place(&path, "<ComicInfo><Series>New</Series></ComicInfo>").expect("写回");
        let after = comic_archive::content_hash(&path).expect("哈希");
        assert_ne!(before, after, "写回改变文件内容 → 哈希变化");

        let file = std::fs::File::open(&path).expect("打开");
        let mut archive = zip::ZipArchive::new(file).expect("解析");
        let names: Vec<String> = (0..archive.len())
            .map(|index| archive.by_index(index).expect("条目").name().to_string())
            .collect();
        assert_eq!(
            names,
            vec!["ComicInfo.xml", "001.png", "002.png"],
            "条目顺序保留"
        );
        let mut xml = String::new();
        archive
            .by_name("ComicInfo.xml")
            .expect("ComicInfo")
            .read_to_string(&mut xml)
            .expect("读取");
        assert!(xml.contains("<Series>New</Series>"));
        assert!(
            !path.with_file_name("book.cbz.tmp").exists(),
            "临时文件应已替换"
        );
    }

    #[test]
    fn writeback_updates_hash_but_keeps_user_state() {
        let (_dir, store, cbz_id, _cbr_id) = seeded();
        store.set_rating(cbz_id, 4.5).expect("评分");
        store.set_progress(cbz_id, 2, false).expect("进度");
        let label = store.create_label("待重读", None).expect("标签");
        store
            .set_comic_label(cbz_id, label.id, true)
            .expect("打标签");
        let (_, info_id, old_hash) = store.comic_location(cbz_id).expect("位置");

        let patch = MetadataPatch {
            series: Some("写回后的系列".to_string()),
            writer: Some("Smith".to_string()),
            ..MetadataPatch::default()
        };
        store
            .update_metadata(cbz_id, &patch, None, 1_700_000_000)
            .expect("编辑");
        let outcome = store
            .writeback_metadata(cbz_id, WritebackMode::Sidecar, 1_700_000_100)
            .expect("写回");
        assert!(outcome.hash_changed, "原地写回应更新哈希");
        assert_eq!(outcome.merged_into, None, "没有同内容记录时不合并");
        assert!(outcome.target.is_some());

        // 用户状态保留
        let rows = store.list_comics(10).expect("列表");
        let row = rows.iter().find(|row| row.id == cbz_id).expect("记录");
        assert_eq!(row.rating, 4.5);
        assert_eq!(row.current_page, 2);
        let taxonomy = store.taxonomy_of_comic(cbz_id).expect("归属");
        assert!(taxonomy.label_ids.contains(&label.id));
        let (_, new_info_id, new_hash) = store.comic_location(cbz_id).expect("位置");
        assert_eq!(new_info_id, info_id, "comic_info.id 不变");
        assert_ne!(new_hash, old_hash, "哈希已随内容更新");

        // 审计记录（LIB-21）
        let journal: i64 = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT COUNT(*) FROM organize_journal WHERE action = 'metadata_writeback'",
                [],
                |row| row.get(0),
            )
            .expect("查询");
        assert_eq!(journal, 1);
    }

    #[test]
    fn writeback_is_idempotent() {
        let (_dir, store, cbz_id, _cbr_id) = seeded();
        let patch = MetadataPatch {
            series: Some("幂等".to_string()),
            ..MetadataPatch::default()
        };
        store
            .update_metadata(cbz_id, &patch, None, 1_700_000_200)
            .expect("编辑");
        store
            .writeback_metadata(cbz_id, WritebackMode::Sidecar, 1_700_000_300)
            .expect("第一次写回");
        let (path, _, first_hash) = store.comic_location(cbz_id).expect("位置");
        let second = store
            .writeback_metadata(cbz_id, WritebackMode::Sidecar, 1_700_000_400)
            .expect("第二次写回");
        assert!(!second.hash_changed, "第二次内容相同 → 哈希不变");
        assert_eq!(
            comic_archive::content_hash(&path).expect("哈希"),
            first_hash,
            "连续两次写回结果一致"
        );
    }

    #[test]
    fn non_zip_writes_sidecar_and_skip_mode_writes_nothing() {
        let (_dir, store, _cbz_id, cbr_id) = seeded();
        assert!(cbr_id > 0, "侧车样本应入库");
        let outcome = store
            .writeback_metadata(cbr_id, WritebackMode::Sidecar, 1_700_000_500)
            .expect("侧车写回");
        let target = outcome.target.expect("侧车路径");
        assert!(target.to_string_lossy().ends_with("other.cbr.xml"));
        assert!(target.exists(), "应生成侧车 XML");
        assert!(!outcome.hash_changed, "侧车不改原文件");

        let skipped = store
            .writeback_metadata(cbr_id, WritebackMode::Skip, 1_700_000_600)
            .expect("skip 模式");
        assert!(skipped.target.is_none());
        assert!(WritebackMode::from_key("sidecar").is_ok());
        assert!(WritebackMode::from_key("sidecar").expect("sidecar").key() == "sidecar");
        assert!(WritebackMode::from_key("nope").is_err());
    }

    #[test]
    fn exports_metadata_to_directory() {
        let (dir, store, cbz_id, cbr_id) = seeded();
        let out = dir.path().join("out");
        let written = store
            .export_metadata_dir(&[cbz_id, cbr_id], &out)
            .expect("导出");
        assert_eq!(written, 2);
        assert!(out.join("book.cbz.xml").exists());
        assert!(out.join("other.cbr.xml").exists());
        assert!(store.export_metadata_dir(&[], &out).is_err());
    }
}
