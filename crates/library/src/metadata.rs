//! ComicInfo.xml 解析 + 文件自带元数据的合并（见 `docs/03` 第 4 节）。
//!
//! 数据来源：压缩包内的 `ComicInfo.xml`（ComicRack 标准，v2.0 字段子集）与文件内嵌元数据
//! （目前只有 PDF 的 Info 字典，经 `comic_archive::PageSource::metadata()`）。
//! 唯一写入方：`scan::scan_library` 调用本模块，把结果写入 `comic_info` 的元数据列。
//! 消费方：`query::search_library` 与书库应用的信息面板。

use std::path::Path;

use comic_archive::SourceMetadata;

/// 关注的元数据子集（空字符串表示缺失；共 20 个字段，见 `docs/08` M3-4 的黄金样本）。
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComicMetadata {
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
    pub month: Option<i64>,
    pub day: Option<i64>,
    pub imprint: String,
    pub format: String,
    pub web: String,
    pub language_iso: String,
    pub black_and_white: bool,
    pub characters: String,
    pub teams: String,
    pub locations: String,
    pub scan_information: String,
    pub story_arc: String,
    pub series_group: String,
    pub age_rating: String,
    pub community_rating: Option<f64>,
    pub main_character_or_team: String,
    pub review: String,
}

impl ComicMetadata {
    /// 是否没有任何字段（用于判断"没有元数据"）。
    pub fn is_empty(&self) -> bool {
        *self == ComicMetadata::default()
    }
}

/// 从漫画文件读取 `ComicInfo.xml`；没有或解析失败时返回 `None`（不阻断入库）。
pub fn read_metadata(comic_path: &Path) -> Option<ComicMetadata> {
    let xml = read_comic_info_xml(comic_path)?;
    parse_comic_info(&xml)
}

/// 把文件自带的元数据（PDF Info 字典）并进解析结果：**ComicInfo.xml 优先**。
///
/// ComicInfo.xml 是显式、可编辑的元数据（用户在书库里改的就是它），文件内嵌信息只在字段为空的
/// 时候补位——CBZ / CBR / EPUB 没有内嵌元数据，`source` 是默认值，这个函数是空操作。
/// 字段映射见 `docs/03` 第 4 节：`/Title`→`title`、`/Author`→`writer`、`/Subject`→`summary`、
/// `/Keywords`→`genre`、`/CreationDate` 的年份→`year`。
pub fn merge_source_metadata(target: &mut ComicMetadata, source: &SourceMetadata) {
    fill_if_empty(&mut target.title, &source.title);
    fill_if_empty(&mut target.writer, &source.author);
    fill_if_empty(&mut target.summary, &source.subject);
    fill_if_empty(&mut target.genre, &source.keywords);
    if target.year.is_none() {
        target.year = source.year;
    }
}

/// 目标为空（或只有空白）时用来源值覆盖；来源本身也是空白就什么都不做。
fn fill_if_empty(target: &mut String, source: &str) {
    if !target.trim().is_empty() {
        return;
    }
    let value = source.trim();
    if !value.is_empty() {
        *target = value.to_string();
    }
}

/// ComicInfo / 文件内嵌信息都没给的 `series` / `number` / `volume`，用文件名启发式补
/// （`docs/05` LIB-03 第 3 步）。
///
/// 只补空字段；文件名里没有编号 token 时什么都不做（见 [`crate::filename_metadata`]）。
pub fn apply_filename_hints(target: &mut ComicMetadata, file_name: &str) {
    let hints = crate::filename_metadata::parse_filename_metadata(file_name);
    if hints.series.is_empty() {
        return;
    }
    fill_if_empty(&mut target.series, &hints.series);
    fill_if_empty(&mut target.number, &hints.number);
    fill_if_empty(&mut target.volume, &hints.volume);
}

/// 仅解析 XML 文本（便于单测）。
pub fn parse_comic_info(xml: &str) -> Option<ComicMetadata> {
    let mut metadata = ComicMetadata::default();
    for (tag, target) in [
        ("Title", &mut metadata.title),
        ("Series", &mut metadata.series),
        ("Number", &mut metadata.number),
        ("Volume", &mut metadata.volume),
        ("AlternateSeries", &mut metadata.alternate_series),
        ("AlternateNumber", &mut metadata.alternate_number),
        ("Writer", &mut metadata.writer),
        ("Penciller", &mut metadata.penciller),
        ("Inker", &mut metadata.inker),
        ("Colorist", &mut metadata.colorist),
        ("Letterer", &mut metadata.letterer),
        ("CoverArtist", &mut metadata.cover_artist),
        ("Editor", &mut metadata.editor),
        ("Publisher", &mut metadata.publisher),
        ("Genre", &mut metadata.genre),
        ("Notes", &mut metadata.notes),
        ("Summary", &mut metadata.summary),
        ("Imprint", &mut metadata.imprint),
        ("Format", &mut metadata.format),
        ("Web", &mut metadata.web),
        ("LanguageISO", &mut metadata.language_iso),
        ("Characters", &mut metadata.characters),
        ("Teams", &mut metadata.teams),
        ("Locations", &mut metadata.locations),
        ("ScanInformation", &mut metadata.scan_information),
        ("StoryArc", &mut metadata.story_arc),
        ("SeriesGroup", &mut metadata.series_group),
        ("AgeRating", &mut metadata.age_rating),
        ("MainCharacterOrTeam", &mut metadata.main_character_or_team),
        ("Review", &mut metadata.review),
    ] {
        if let Some(value) = element_text(xml, tag) {
            *target = value;
        }
    }
    for (tag, target) in [
        ("Year", &mut metadata.year),
        ("Count", &mut metadata.count),
        ("AlternateCount", &mut metadata.alternate_count),
        ("Month", &mut metadata.month),
        ("Day", &mut metadata.day),
    ] {
        if let Some(value) = element_text(xml, tag) {
            *target = value.trim().parse::<i64>().ok();
        }
    }
    if let Some(value) = element_text(xml, "BlackAndWhite") {
        metadata.black_and_white = matches!(value.trim(), "true" | "1" | "yes" | "True");
    }
    if let Some(value) = element_text(xml, "CommunityRating") {
        metadata.community_rating = value.trim().parse::<f64>().ok();
    }
    Some(metadata)
}

/// 读取 `<Tag>...</Tag>` 的文本内容（含基本实体解码与空白裁剪）。
pub(crate) fn element_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    let raw = xml[start..end].trim();
    if raw.is_empty() {
        return None;
    }
    Some(decode_entities(raw))
}

pub(crate) fn decode_entities(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// 从 ZIP 压缩包读取 `ComicInfo.xml`（大小写不敏感，忽略 `__MACOSX`）。
fn read_comic_info_xml(comic_path: &Path) -> Option<String> {
    let file = std::fs::File::open(comic_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).ok()?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_ascii_lowercase();
        if name.starts_with("__macosx/") || !name.ends_with("comicinfo.xml") {
            continue;
        }
        let mut xml = String::new();
        if std::io::Read::read_to_string(&mut entry, &mut xml).is_ok() {
            return Some(xml);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const SAMPLE: &str = r#"<?xml version="1.0"?>
<ComicInfo>
  <Title>星落纪年 第7话</Title>
  <Series>星落纪年</Series>
  <Number>7</Number>
  <Volume>2</Volume>
  <Writer>张三, 李四</Writer>
  <Publisher>示例社</Publisher>
  <Year>2024</Year>
  <Genre>科幻</Genre>
  <Summary>主角在轨道站醒来。</Summary>
</ComicInfo>"#;

    #[test]
    fn parses_core_fields() {
        let metadata = parse_comic_info(SAMPLE).expect("应解析成功");
        assert_eq!(metadata.title, "星落纪年 第7话");
        assert_eq!(metadata.series, "星落纪年");
        assert_eq!(metadata.number, "7");
        assert_eq!(metadata.volume, "2");
        assert_eq!(metadata.writer, "张三, 李四");
        assert_eq!(metadata.publisher, "示例社");
        assert_eq!(metadata.year, Some(2024));
        assert_eq!(metadata.genre, "科幻");
        assert_eq!(metadata.summary, "主角在轨道站醒来。");
        assert!(!metadata.is_empty());
    }

    #[test]
    fn filename_hints_only_fill_empty_fields() {
        let mut metadata = ComicMetadata {
            series: "已有系列".to_string(),
            ..ComicMetadata::default()
        };
        apply_filename_hints(&mut metadata, "[汉化组] 夜航西飞 第12话.cbz");
        assert_eq!(metadata.series, "已有系列", "已有值不能被文件名覆盖");
        assert_eq!(metadata.number, "12", "空的期号应被补上");

        let mut empty = ComicMetadata::default();
        apply_filename_hints(&mut empty, "[汉化组] 夜航西飞 第12话.cbz");
        assert_eq!(empty.series, "夜航西飞");
        assert_eq!(empty.number, "12");
        assert_eq!(empty.volume, "");
    }

    /// docs/17 #7a：0015 迁移带来的 v2.0 字段要能解析（读写回写见 writeback 的单测）。
    #[test]
    fn parses_full_v2_fields() {
        let xml = "<ComicInfo>\
            <Imprint>某某分社</Imprint><Format>Annual</Format><Web>https://x.test</Web>\
            <LanguageISO>zh-CN</LanguageISO><BlackAndWhite>true</BlackAndWhite>\
            <Characters>阿光, 小满</Characters><Teams>夜航队</Teams><Locations>轨道站</Locations>\
            <ScanInformation>自扫</ScanInformation><StoryArc>归途</StoryArc><SeriesGroup>星落宇宙</SeriesGroup>\
            <AgeRating>Teen</AgeRating><CommunityRating>4.5</CommunityRating>\
            <MainCharacterOrTeam>阿光</MainCharacterOrTeam><Review>很好</Review>\
            <Year>2024</Year><Month>5</Month><Day>6</Day></ComicInfo>";
        let metadata = parse_comic_info(xml).expect("应解析成功");
        assert_eq!(metadata.imprint, "某某分社");
        assert_eq!(metadata.format, "Annual");
        assert_eq!(metadata.web, "https://x.test");
        assert_eq!(metadata.language_iso, "zh-CN");
        assert!(metadata.black_and_white);
        assert_eq!(metadata.characters, "阿光, 小满");
        assert_eq!(metadata.teams, "夜航队");
        assert_eq!(metadata.locations, "轨道站");
        assert_eq!(metadata.scan_information, "自扫");
        assert_eq!(metadata.story_arc, "归途");
        assert_eq!(metadata.series_group, "星落宇宙");
        assert_eq!(metadata.age_rating, "Teen");
        assert_eq!(metadata.community_rating, Some(4.5));
        assert_eq!(metadata.main_character_or_team, "阿光");
        assert_eq!(metadata.review, "很好");
        assert_eq!(
            (metadata.year, metadata.month, metadata.day),
            (Some(2024), Some(5), Some(6))
        );
    }

    #[test]
    fn decodes_entities_and_trims() {
        let xml = "<ComicInfo><Title>  A &amp; B &lt;C&gt;  </Title></ComicInfo>";
        let metadata = parse_comic_info(xml).expect("解析");
        assert_eq!(metadata.title, "A & B <C>");
    }

    #[test]
    fn missing_fields_are_empty_and_year_is_optional() {
        let metadata =
            parse_comic_info("<ComicInfo><Series>只有系列</Series></ComicInfo>").expect("解析");
        assert_eq!(metadata.series, "只有系列");
        assert_eq!(metadata.year, None);
        assert!(metadata.title.is_empty());
    }

    #[test]
    fn reads_metadata_from_zip_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("with-info.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        writer.write_all(SAMPLE.as_bytes()).expect("写入");
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(4, 6, image::Rgba([10, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("写图片");
        writer.finish().expect("收尾");

        let metadata = read_metadata(&path).expect("应读到元数据");
        assert_eq!(metadata.series, "星落纪年");
    }

    #[test]
    fn returns_none_without_comic_info() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("plain.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("001.png", zip::write::SimpleFileOptions::default())
            .expect("条目");
        writer.write_all(b"data").expect("写入");
        writer.finish().expect("收尾");
        assert!(read_metadata(&path).is_none());
    }

    /// PDF 内嵌元数据：空字段补位、ComicInfo.xml 已有的字段不被覆盖（`docs/03` 第 4 节）。
    #[test]
    fn source_metadata_fills_only_empty_fields() {
        let source = SourceMetadata {
            title: "  星落纪年 第7话  ".to_string(),
            author: "KWComic Demo".to_string(),
            subject: "PDF 样例".to_string(),
            keywords: "demo, sample".to_string(),
            year: Some(2023),
        };

        // 没有 ComicInfo.xml：全部来自内嵌元数据（值会被裁剪空白）
        let mut empty = ComicMetadata::default();
        merge_source_metadata(&mut empty, &source);
        assert_eq!(empty.title, "星落纪年 第7话");
        assert_eq!(empty.writer, "KWComic Demo");
        assert_eq!(empty.summary, "PDF 样例");
        assert_eq!(empty.genre, "demo, sample");
        assert_eq!(empty.year, Some(2023));

        // ComicInfo.xml 已有 title / writer / year：不被内嵌元数据覆盖，空字段照常补位
        let mut explicit = ComicMetadata {
            title: "手工标题".to_string(),
            writer: "手工作者".to_string(),
            year: Some(1999),
            ..ComicMetadata::default()
        };
        merge_source_metadata(&mut explicit, &source);
        assert_eq!(explicit.title, "手工标题");
        assert_eq!(explicit.writer, "手工作者");
        assert_eq!(explicit.year, Some(1999));
        assert_eq!(explicit.summary, "PDF 样例", "空字段应被补位");
        assert_eq!(explicit.genre, "demo, sample");

        // 空白目标视为空：只写了空格的字段也会被补上
        let mut blank = ComicMetadata {
            title: "   ".to_string(),
            ..ComicMetadata::default()
        };
        merge_source_metadata(&mut blank, &source);
        assert_eq!(blank.title, "星落纪年 第7话");
    }

    /// 内嵌元数据全空时是空操作（CBZ / CBR / EPUB 走的路径）。
    #[test]
    fn empty_source_metadata_leaves_target_untouched() {
        let mut target = ComicMetadata {
            title: "只有标题".to_string(),
            ..ComicMetadata::default()
        };
        merge_source_metadata(&mut target, &SourceMetadata::default());
        assert_eq!(
            target,
            ComicMetadata {
                title: "只有标题".to_string(),
                ..ComicMetadata::default()
            }
        );
    }
}

#[cfg(test)]
mod golden_tests {
    use super::*;

    /// 黄金样本：20 个字段（见 docs/08 M3-4）全部从 ComicInfo.xml 解析出来。
    const GOLDEN_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo>
  <Title>星落 vol.1</Title>
  <Series>星落纪年</Series>
  <Number>7</Number>
  <Count>12</Count>
  <Volume>2</Volume>
  <AlternateSeries>Starfall</AlternateSeries>
  <AlternateNumber>7.5</AlternateNumber>
  <AlternateCount>24</AlternateCount>
  <Writer>张三 &amp; Smith</Writer>
  <Penciller>Lee</Penciller>
  <Inker>Kim</Inker>
  <Colorist>Chen</Colorist>
  <Letterer>Wang</Letterer>
  <CoverArtist>Zhao</CoverArtist>
  <Editor>Liu</Editor>
  <Publisher>示例社</Publisher>
  <Year>2024</Year>
  <Genre>科幻,冒险</Genre>
  <Notes>扫描自纸质版</Notes>
  <Summary>一次关于星落的旅程。</Summary>
</ComicInfo>"#;

    #[test]
    fn parses_twenty_golden_fields() {
        let metadata = parse_comic_info(GOLDEN_XML).expect("应能解析");
        assert_eq!(metadata.title, "星落 vol.1");
        assert_eq!(metadata.series, "星落纪年");
        assert_eq!(metadata.number, "7");
        assert_eq!(metadata.count, Some(12));
        assert_eq!(metadata.volume, "2");
        assert_eq!(metadata.alternate_series, "Starfall");
        assert_eq!(metadata.alternate_number, "7.5");
        assert_eq!(metadata.alternate_count, Some(24));
        assert_eq!(metadata.writer, "张三 & Smith", "实体应解码");
        assert_eq!(metadata.penciller, "Lee");
        assert_eq!(metadata.inker, "Kim");
        assert_eq!(metadata.colorist, "Chen");
        assert_eq!(metadata.letterer, "Wang");
        assert_eq!(metadata.cover_artist, "Zhao");
        assert_eq!(metadata.editor, "Liu");
        assert_eq!(metadata.publisher, "示例社");
        assert_eq!(metadata.year, Some(2024));
        assert_eq!(metadata.genre, "科幻,冒险");
        assert_eq!(metadata.notes, "扫描自纸质版");
        assert_eq!(metadata.summary, "一次关于星落的旅程。");
    }

    #[test]
    fn tolerates_missing_and_broken_numbers() {
        let metadata =
            parse_comic_info("<ComicInfo><Count>abc</Count><Series>x</Series></ComicInfo>")
                .expect("缺字段也要能解析");
        assert_eq!(metadata.count, None, "非数字字段按缺失处理");
        assert_eq!(metadata.series, "x");
        assert_eq!(metadata.title, "");
    }
}
