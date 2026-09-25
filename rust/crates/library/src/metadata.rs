//! ComicInfo.xml 解析（见 `docs/03` 第 4 节）。
//!
//! 数据来源：压缩包内的 `ComicInfo.xml`（ComicRack 标准，v2.0 字段子集）。
//! 唯一写入方：`scan::scan_library` 调用本模块，把结果写入 `comic_info` 的元数据列。
//! 消费方：`query::search_library` 与书库应用的信息面板。

use std::path::Path;

/// 关注的元数据子集（空字符串表示缺失）。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComicMetadata {
    pub title: String,
    pub series: String,
    pub number: String,
    pub volume: String,
    pub writer: String,
    pub publisher: String,
    pub year: Option<i64>,
    pub genre: String,
    pub summary: String,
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

/// 仅解析 XML 文本（便于单测）。
pub fn parse_comic_info(xml: &str) -> Option<ComicMetadata> {
    let mut metadata = ComicMetadata::default();
    for field in [
        "Title",
        "Series",
        "Number",
        "Volume",
        "Writer",
        "Publisher",
        "Genre",
        "Summary",
    ] {
        if let Some(value) = element_text(xml, field) {
            match field {
                "Title" => metadata.title = value,
                "Series" => metadata.series = value,
                "Number" => metadata.number = value,
                "Volume" => metadata.volume = value,
                "Writer" => metadata.writer = value,
                "Publisher" => metadata.publisher = value,
                "Genre" => metadata.genre = value,
                "Summary" => metadata.summary = value,
                _ => {}
            }
        }
    }
    if let Some(value) = element_text(xml, "Year") {
        metadata.year = value.trim().parse::<i64>().ok();
    }
    Some(metadata)
}

/// 读取 `<Tag>...</Tag>` 的文本内容（含基本实体解码与空白裁剪）。
fn element_text(xml: &str, tag: &str) -> Option<String> {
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

fn decode_entities(raw: &str) -> String {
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
}
