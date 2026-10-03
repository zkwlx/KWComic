//! 文件识别与过滤规则（见 `docs/04` 第 1 节）。

/// 是不是 PDF（只看扩展名，大小写不敏感）。
///
/// PDF 与其它格式走不同的页面模型（没有字节页，只能直接渲染），
/// 所以打开前要先分流，见 [`crate::open::open_source_with_pdfium`]。
pub fn is_pdf_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// 容器格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Rar,
    SevenZip,
    Tar,
    Pdf,
    Epub,
    Folder,
    Image,
}

/// 按扩展名判断漫画文件；未知扩展名时嗅探文件头。
pub fn format_from_path(path: &std::path::Path) -> Option<ArchiveFormat> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "cbz" | "zip" => Some(ArchiveFormat::Zip),
        "cbr" | "rar" => Some(ArchiveFormat::Rar),
        "cb7" | "7z" => Some(ArchiveFormat::SevenZip),
        "cbt" | "tar" => Some(ArchiveFormat::Tar),
        "pdf" => Some(ArchiveFormat::Pdf),
        "epub" => Some(ArchiveFormat::Epub),
        other if IMAGE_EXTENSIONS.contains(&other) => Some(ArchiveFormat::Image),
        _ => None,
    }
}

/// 从文件头字节嗅探格式（`docs/04` 第 1 节判定规则 2）。
pub fn sniff_format(header: &[u8]) -> Option<ArchiveFormat> {
    if header.starts_with(b"PK\x03\x04") || header.starts_with(b"PK\x05\x06") {
        return Some(ArchiveFormat::Zip);
    }
    if header.starts_with(b"Rar!\x1a\x07") {
        return Some(ArchiveFormat::Rar);
    }
    if header.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Some(ArchiveFormat::SevenZip);
    }
    if header.starts_with(b"%PDF-") {
        return Some(ArchiveFormat::Pdf);
    }
    if header.starts_with(b"\x89PNG\r\n\x1a\n")
        || header.starts_with(b"\xff\xd8\xff")
        || header.starts_with(b"GIF8")
        || (header.len() >= 12 && header.starts_with(b"RIFF") && &header[8..12] == b"WEBP")
    {
        return Some(ArchiveFormat::Image);
    }
    None
}

/// 支持的漫画文件扩展名（小写，含点）。
pub fn supported_file_extensions() -> &'static [&'static str] {
    CONTAINER_EXTENSIONS
}

/// 是否为受支持的图片条目。
pub fn is_image_entry(name: &str) -> bool {
    extension_of(name).is_some_and(|ext| IMAGE_EXTENSIONS.contains(&ext.as_str()))
}

/// 是否为应跳过的条目（隐藏文件、`__MACOSX`、说明文件等）。
pub fn should_skip_entry(name: &str) -> bool {
    const SKIPPED_DIRS: [&str; 3] = ["__MACOSX", "@eaDir", "#recycle"];
    const SKIPPED_EXTENSIONS: [&str; 4] = ["txt", "nfo", "sfv", "url"];

    let components: Vec<&str> = name
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    for component in &components {
        if component.starts_with('.') || SKIPPED_DIRS.contains(component) {
            return true;
        }
    }
    if components.last().is_some_and(|last| *last == "Thumbs.db") {
        return true;
    }

    let Some(extension) = extension_of(name) else {
        return false;
    };
    if SKIPPED_EXTENSIONS.contains(&extension.as_str()) {
        return true;
    }
    if extension == "xml" {
        let file_name = components.last().copied().unwrap_or(name);
        return !file_name.eq_ignore_ascii_case("ComicInfo.xml");
    }
    false
}

/// 容器类扩展名（不含图片）。
pub const CONTAINER_EXTENSIONS: &[&str] = &[
    ".cbz", ".zip", ".cbr", ".rar", ".cb7", ".7z", ".cbt", ".tar", ".pdf", ".epub",
];

/// 图片扩展名（小写，无点）。
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "avif", "tif", "tiff",
];

fn extension_of(name: &str) -> Option<String> {
    let file_name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (stem, extension) = file_name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    Some(extension.to_ascii_lowercase())
}

/// 解码压缩包内条目名。
///
/// ZIP 未设置 UTF-8 标志时，`zip` crate 会按 CP437 解码——中文漫画（Windows 工具打包）
/// 常见 GBK/GB18030 文件名，于是变成乱码，进而影响自然排序。
/// 规则：原始字节是合法 UTF-8 时直接用；否则尝试 GB18030，解码无替换字符则采用。
pub fn decode_entry_name(name: &str, raw: &[u8]) -> String {
    if std::str::from_utf8(raw).is_ok() {
        return name.to_string();
    }
    let (decoded, _encoding, had_errors) = encoding_rs::GB18030.decode(raw);
    if had_errors || decoded.contains('\u{FFFD}') {
        return name.to_string();
    }
    decoded.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn format_of(path: &str) -> Option<ArchiveFormat> {
        format_from_path(&PathBuf::from(path))
    }

    #[test]
    fn detects_formats_by_extension_case_insensitively() {
        assert_eq!(format_of("a.CBZ"), Some(ArchiveFormat::Zip));
        assert_eq!(format_of("a.zip"), Some(ArchiveFormat::Zip));
        assert_eq!(format_of("a.cbr"), Some(ArchiveFormat::Rar));
        assert_eq!(format_of("a.rar"), Some(ArchiveFormat::Rar));
        assert_eq!(format_of("a.cb7"), Some(ArchiveFormat::SevenZip));
        assert_eq!(format_of("a.7z"), Some(ArchiveFormat::SevenZip));
        assert_eq!(format_of("a.cbt"), Some(ArchiveFormat::Tar));
        assert_eq!(format_of("a.tar"), Some(ArchiveFormat::Tar));
        assert_eq!(format_of("a.pdf"), Some(ArchiveFormat::Pdf));
        assert_eq!(format_of("a.epub"), Some(ArchiveFormat::Epub));
        assert_eq!(format_of("01.jpg"), Some(ArchiveFormat::Image));
        assert_eq!(format_of("a.txt"), None);
    }

    #[test]
    fn supported_extensions_are_lowercase_and_prefixed_with_dot() {
        let extensions = supported_file_extensions();
        assert!(extensions.contains(&".cbz"));
        assert!(extensions.contains(&".cbr"));
        assert!(extensions.contains(&".cb7"));
        assert!(extensions.contains(&".pdf"));
        for extension in extensions {
            assert!(extension.starts_with('.'), "{extension} 应以点开头");
            assert_eq!(
                *extension,
                extension.to_ascii_lowercase(),
                "{extension} 应小写"
            );
        }
    }

    #[test]
    fn sniffs_formats_from_magic_bytes() {
        assert_eq!(sniff_format(b"PK\x03\x04rest"), Some(ArchiveFormat::Zip));
        assert_eq!(
            sniff_format(b"Rar!\x1a\x07\x00rest"),
            Some(ArchiveFormat::Rar)
        );
        assert_eq!(
            sniff_format(b"Rar!\x1a\x07\x01\x00rest"),
            Some(ArchiveFormat::Rar)
        );
        assert_eq!(
            sniff_format(b"7z\xbc\xaf\x27\x1crest"),
            Some(ArchiveFormat::SevenZip)
        );
        assert_eq!(sniff_format(b"%PDF-1.7"), Some(ArchiveFormat::Pdf));
        assert_eq!(
            sniff_format(b"\xff\xd8\xff\xe0"),
            Some(ArchiveFormat::Image)
        );
        assert_eq!(
            sniff_format(b"\x89PNG\r\n\x1a\n"),
            Some(ArchiveFormat::Image)
        );
        assert_eq!(
            sniff_format(b"RIFF\x00\x00\x00\x00WEBP"),
            Some(ArchiveFormat::Image)
        );
        assert_eq!(sniff_format(b"GIF89a"), Some(ArchiveFormat::Image));
        assert_eq!(sniff_format(b"not an archive"), None);
        assert_eq!(sniff_format(b""), None);
    }

    #[test]
    fn recognises_image_entries() {
        for name in [
            "1.jpg",
            "1.JPEG",
            "a.png",
            "b.gif",
            "c.bmp",
            "d.webp",
            "e.avif",
            "nested/f.tiff",
        ] {
            assert!(is_image_entry(name), "{name} 应被识别为图片");
        }
        for name in ["a.txt", "a.xml", "a.pdf", "a"] {
            assert!(!is_image_entry(name), "{name} 不应被识别为图片");
        }
    }

    #[test]
    fn skips_junk_entries_but_keeps_comicinfo() {
        for name in [
            "__MACOSX/x.jpg",
            ".DS_Store",
            "Thumbs.db",
            "@eaDir/1.jpg",
            "#recycle/1.jpg",
            ".hidden.jpg",
            "readme.txt",
            "info.nfo",
            "release.sfv",
            "link.url",
        ] {
            assert!(should_skip_entry(name), "{name} 应被跳过");
        }
        for name in ["1.jpg", "ComicInfo.xml", "nested/2.png"] {
            assert!(!should_skip_entry(name), "{name} 不应被跳过");
        }
    }

    #[test]
    fn nested_hidden_directories_are_skipped() {
        assert!(should_skip_entry("dir/.hidden/1.jpg"));
        assert!(should_skip_entry("a/b/__MACOSX/c.jpg"));
        assert!(!should_skip_entry("dir/1.jpg"));
    }

    #[test]
    fn decodes_gbk_entry_names_when_not_utf8() {
        // “第01话.jpg” 的 GBK 字节；zip crate 会按 CP437 解码成乱码
        let raw = b"\xb5\xda01\xbb\xb0.jpg";
        let mojibake = "╡┌01╗░.jpg";
        assert_eq!(decode_entry_name(mojibake, raw), "第01话.jpg");
    }

    #[test]
    fn keeps_utf8_entry_names_as_is() {
        let raw = "第01话.jpg".as_bytes();
        assert_eq!(decode_entry_name("第01话.jpg", raw), "第01话.jpg");
    }

    #[test]
    fn falls_back_when_bytes_are_not_decodable() {
        // 无效的 GB18030 序列 → 保留原始（CP437）结果，不产生替换字符
        let raw = b"\xff\xfe\xfd";
        let fallback = decode_entry_name("mojibake.jpg", raw);
        assert!(
            !fallback.contains('\u{FFFD}'),
            "不应产生替换字符: {fallback}"
        );
    }
}
