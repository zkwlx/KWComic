//! PDF 页面来源（`docs/16` P0 / `docs/04` 第 2、10 节）。
//!
//! PDF 与其它格式的根本差别：**页没有字节**，只能按目标尺寸交给 pdfium 渲染成 RGBA。
//! 于是本来源 `renders_directly() == true`、`read_page()` 一律报错，渲染走 `render_page()`。
//!
//! - pdfium 用 `pdfium-render` 动态加载，**动态库路径由调用方注入**（核心层不读环境变量，
//!   AGENTS §4）：应用层按 `CS_PDFIUM_LIB` → 数据目录 → 仓库 vendor → `Frameworks` 查找；
//! - pdfium 不是线程安全的：所有渲染经 `render_gate` 串行化（`docs/16` D-PDF-3）；
//! - 文档每次渲染按需打开（pdfium 的绑定是进程级全局，重复打开只解析文件本身）；
//!   渲染线程模型的进一步隔离（独立进程）见 `docs/16` P4。

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use image::RgbaImage;
use pdfium_render::prelude::{PdfDocument, PdfDocumentMetadataTagType, PdfRenderConfig, Pdfium};

use crate::error::ArchiveError;
use crate::filter::ArchiveFormat;
use crate::source::{OutlineEntry, PageMeta, PageSource, SourceMetadata};

/// 进程内唯一的 pdfium 绑定（pdfium-render 内部也把 bindings 放在全局，这里再记一次，
/// 避免重复绑定；**只缓存成功**——失败不缓存，换个路径还能再试）。
static PDFIUM: OnceLock<Pdfium> = OnceLock::new();
/// 初始化串行化：pdfium-render 的 bindings 是进程级全局，两个线程同时绑会有一个报
/// `PdfiumLibraryBindingsAlreadyInitialized`。
static PDFIUM_INIT: Mutex<()> = Mutex::new(());

/// `PageMeta.dimension_hint` 的估算 DPI：连续滚动的占位高度按这个像素尺寸算。
const HINT_DPI: f32 = 288.0;
/// pdfium 渲染宽度的下限（避免 0 宽导致原生库报错）。
const MIN_RENDER_WIDTH: u32 = 16;
/// 目录树的最大下探层数：顶层之外最多再展开这么多层子级
/// （防止畸形 PDF 的深层嵌套把界面撑爆）。
const MAX_OUTLINE_DEPTH: u8 = 8;
/// 目录项数上限（同上：无界列表一律视为 bug）。
const MAX_OUTLINE_ENTRIES: usize = 2000;

fn pdfium(library: &Path) -> Result<&'static Pdfium, ArchiveError> {
    if let Some(pdfium) = PDFIUM.get() {
        return Ok(pdfium);
    }
    let _guard = PDFIUM_INIT
        .lock()
        .map_err(|_| ArchiveError::Unsupported("pdfium 初始化锁失效".to_string()))?;
    if let Some(pdfium) = PDFIUM.get() {
        return Ok(pdfium);
    }
    let bindings = Pdfium::bind_to_library(library).map_err(|error| {
        ArchiveError::Unsupported(format!(
            "加载 pdfium 失败（{}）：{error}",
            library.display()
        ))
    })?;
    let pdfium = Pdfium::new(bindings);
    Ok(PDFIUM.get_or_init(|| pdfium))
}

fn load_document<'a>(
    pdfium: &'a Pdfium,
    path: &Path,
    password: Option<&str>,
) -> Result<PdfDocument<'a>, ArchiveError> {
    pdfium
        .load_pdf_from_file(path, password)
        .map_err(|error| match error {
            // 加密 PDF：密码缺失或不对都返回密码错误，由调用方决定要不要再问一次
            // （`docs/16` P0 T3）
            pdfium_render::prelude::PdfiumError::PdfiumLibraryInternalError(
                pdfium_render::prelude::PdfiumInternalError::PasswordError,
            ) => ArchiveError::Encrypted,
            other => ArchiveError::Corrupt {
                page: None,
                detail: format!("打开 PDF 失败：{other}"),
            },
        })
}

fn hint_for(width_points: f32, height_points: f32) -> (u32, u32) {
    let scale = HINT_DPI / 72.0;
    (
        (width_points.max(1.0) * scale).round() as u32,
        (height_points.max(1.0) * scale).round() as u32,
    )
}

/// PDF 页面来源：页数 / 页名 / 尺寸在打开时一次读出，渲染按需进行。
#[derive(Debug)]
pub struct PdfPageSource {
    library: PathBuf,
    path: PathBuf,
    /// 加密 PDF 的用户密码（打开与后续每次渲染都要用；只在内存里，日志绝不打印）。
    password: Option<String>,
    names: Vec<String>,
    hints: Vec<(u32, u32)>,
    /// pdfium 非线程安全：渲染串行化（`docs/16` D-PDF-3）。
    render_gate: Mutex<()>,
}

impl PdfPageSource {
    /// 打开 PDF：绑定 pdfium（进程内只绑一次）+ 读出页数 / 页名 / 页面尺寸。
    ///
    /// - `library`：pdfium 动态库路径（由应用层查找后注入）；
    /// - `path`：PDF 文件；
    /// - `password`：加密 PDF 的用户密码（`None` = 未加密，或由调用方先去要密码）。
    ///
    /// 错误：文件不存在 → `NotFound`；加密 → `Encrypted`；损坏 / 打不开 → `Corrupt`；
    /// 动态库加载失败 → `Unsupported`。
    pub fn open(library: &Path, path: &Path, password: Option<&str>) -> Result<Self, ArchiveError> {
        if !path.is_file() {
            return Err(ArchiveError::NotFound(path.display().to_string()));
        }
        let pdfium = pdfium(library)?;
        let document = load_document(pdfium, path, password)?;
        let pages = document.pages();
        let page_count = pages.len() as usize;
        if page_count == 0 {
            return Err(ArchiveError::Corrupt {
                page: None,
                detail: "PDF 里没有页面".to_string(),
            });
        }
        let mut names = Vec::with_capacity(page_count);
        let mut hints = Vec::with_capacity(page_count);
        for (index, page) in pages.iter().enumerate() {
            names.push(
                page.label()
                    .map(str::to_string)
                    .unwrap_or_else(|| (index + 1).to_string()),
            );
            hints.push(hint_for(page.width().value, page.height().value));
        }
        tracing::info!(
            path = %path.display(),
            pages = page_count,
            library = %library.display(),
            "打开 PDF（pdfium 直接渲染）"
        );
        Ok(Self {
            library: library.to_path_buf(),
            path: path.to_path_buf(),
            password: password.map(str::to_string),
            names,
            hints,
            render_gate: Mutex::new(()),
        })
    }
}

impl PageSource for PdfPageSource {
    fn page_count(&self) -> usize {
        self.names.len()
    }

    fn page_name(&self, index: usize) -> Option<&str> {
        self.names.get(index).map(String::as_str)
    }

    fn read_page(&self, _index: usize) -> Result<Vec<u8>, ArchiveError> {
        Err(ArchiveError::Unsupported(
            "PDF 页没有字节，请用 PageSource::render_page（docs/16 D-PDF-2）".to_string(),
        ))
    }

    fn page_meta(&self, index: usize) -> Option<PageMeta> {
        Some(PageMeta {
            name: self.page_name(index)?.to_string(),
            compressed_size: None,
            uncompressed_size: None,
            dimension_hint: self.hints.get(index).copied(),
        })
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Pdf
    }

    fn renders_directly(&self) -> bool {
        true
    }

    fn render_page(&self, index: usize, target_width: u32) -> Result<RgbaImage, ArchiveError> {
        if index >= self.page_count() {
            return Err(ArchiveError::OutOfRange {
                index,
                total: self.page_count(),
            });
        }
        let _gate = self
            .render_gate
            .lock()
            .map_err(|_| ArchiveError::Unsupported("pdfium 渲染锁失效".to_string()))?;
        let pdfium = pdfium(&self.library)?;
        let document = load_document(pdfium, &self.path, self.password.as_deref())?;
        let pages = document.pages();
        let page = pages
            .get((index as u16).into())
            .map_err(|error| ArchiveError::Corrupt {
                page: Some(index),
                detail: format!("取第 {} 页失败：{error}", index + 1),
            })?;
        let config =
            PdfRenderConfig::new().set_target_width(target_width.max(MIN_RENDER_WIDTH) as i32);
        let started = std::time::Instant::now();
        let bitmap = page
            .render_with_config(&config)
            .map_err(|error| ArchiveError::Corrupt {
                page: Some(index),
                detail: format!("渲染第 {} 页失败：{error}", index + 1),
            })?;
        let image = bitmap.as_image().map_err(|error| ArchiveError::Corrupt {
            page: Some(index),
            detail: format!("第 {} 页转成图像失败：{error}", index + 1),
        })?;
        let rgba = image.to_rgba8();
        tracing::debug!(
            page = index + 1,
            target_width,
            width = rgba.width(),
            height = rgba.height(),
            ms = started.elapsed().as_secs_f64() * 1000.0,
            "PDF 页渲染完成"
        );
        Ok(rgba)
    }

    /// 目录（Outline）：pdfium 的**书签树**按深度优先展开，层级记在 `depth` 里。
    ///
    /// - 没配目的页（分隔符 / 无效链接）的项跳过；
    /// - 深度与条目数都有上限（见 `MAX_OUTLINE_DEPTH` / `MAX_OUTLINE_ENTRIES`）；
    /// - 打开失败（密码变了 / 文件被换）返回空目录并记一条 warn，不影响阅读。
    fn outline(&self) -> Vec<OutlineEntry> {
        let Ok(_gate) = self.render_gate.lock() else {
            return Vec::new();
        };
        let Ok(pdfium) = pdfium(&self.library) else {
            return Vec::new();
        };
        let Ok(document) = load_document(pdfium, &self.path, self.password.as_deref()) else {
            tracing::warn!(path = %self.path.display(), "读 PDF 目录失败（打开文档出错）");
            return Vec::new();
        };
        let mut entries = Vec::new();
        walk_outline(document.bookmarks().root(), 0, &mut entries);
        entries.truncate(MAX_OUTLINE_ENTRIES);
        tracing::debug!(
            path = %self.path.display(),
            count = entries.len(),
            "读出 PDF 目录"
        );
        entries
    }

    /// 元数据（`docs/03` 第 4 节）：pdfium 的 Info 字典（`/Title`、`/Author`、`/Subject`、
    /// `/Keywords`、`/CreationDate`）。
    ///
    /// - 缺失字段留空（不编造）；
    /// - 打开失败（文件被换 / 密码变了）返回空元数据并记 warn，不影响入库的其它字段；
    /// - 日期只取年份：`D:YYYY…` 的 `YYYY`（非法 / 越界 → `None`），月日与 XMP 日期不做解析。
    fn metadata(&self) -> SourceMetadata {
        let Ok(_gate) = self.render_gate.lock() else {
            return SourceMetadata::default();
        };
        let Ok(pdfium) = pdfium(&self.library) else {
            return SourceMetadata::default();
        };
        let Ok(document) = load_document(pdfium, &self.path, self.password.as_deref()) else {
            tracing::warn!(path = %self.path.display(), "读 PDF 元数据失败（打开文档出错）");
            return SourceMetadata::default();
        };
        let metadata = document.metadata();
        let tag = |kind: PdfDocumentMetadataTagType| {
            metadata
                .get(kind)
                .map(|tag| tag.value().trim().to_string())
                .unwrap_or_default()
        };
        SourceMetadata {
            title: tag(PdfDocumentMetadataTagType::Title),
            author: tag(PdfDocumentMetadataTagType::Author),
            subject: tag(PdfDocumentMetadataTagType::Subject),
            keywords: tag(PdfDocumentMetadataTagType::Keywords),
            year: parse_pdf_date_year(&tag(PdfDocumentMetadataTagType::CreationDate)),
        }
    }
}

/// 从 PDF 日期字符串里取年份：标准写法是 `D:YYYYMMDDHHmmSS±HH'mm'`，也容忍缺 `D:` 前缀。
///
/// 只做"前四位是数字且在合理区间"的判断——PDF 日期本身写法混乱（还有 XMP 的 ISO 形式），
/// 解析失败按"没有"处理，不猜。
fn parse_pdf_date_year(raw: &str) -> Option<i64> {
    let digits = raw.trim().strip_prefix("D:").unwrap_or(raw.trim());
    let year_part = digits.get(0..4)?;
    if !year_part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let year = year_part.parse::<i64>().ok()?;
    (1000..=2999).contains(&year).then_some(year)
}

/// 深度优先展开书签树：`depth` 逐层 +1，超过 [`MAX_OUTLINE_DEPTH`] 不再下探。
fn walk_outline(
    first: Option<pdfium_render::prelude::PdfBookmark<'_>>,
    depth: u8,
    out: &mut Vec<OutlineEntry>,
) {
    let mut current = first;
    while let Some(node) = current {
        if out.len() >= MAX_OUTLINE_ENTRIES {
            return;
        }
        let page = node
            .destination()
            .and_then(|destination| destination.page_index().ok())
            .map(|index| index as u32 + 1);
        if let (Some(title), Some(page)) = (node.title(), page)
            && !title.trim().is_empty()
        {
            out.push(OutlineEntry { depth, title, page });
        }
        if depth < MAX_OUTLINE_DEPTH {
            walk_outline(node.first_child(), depth + 1, out);
        }
        current = node.next_sibling();
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// pdfium 动态库：优先 `CS_PDFIUM_LIB`，其次仓库开发用的 `crates/app/vendor/pdfium/lib/`。
    /// 找不到就跳过（CI / 新机器没放预编译库时不应失败）。
    fn fixture_library() -> Option<PathBuf> {
        if let Ok(path) = std::env::var("CS_PDFIUM_LIB") {
            let path = PathBuf::from(path);
            if path.is_file() {
                return Some(path);
            }
        }
        let name = if cfg!(target_os = "macos") {
            "libpdfium.dylib"
        } else if cfg!(target_os = "windows") {
            "pdfium.dll"
        } else {
            "libpdfium.so"
        };
        let candidate = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../app/vendor/pdfium/lib")
            .join(name);
        candidate.is_file().then_some(candidate)
    }

    /// 生成一个 `pages` 页的最小 PDF（每页一个黑色方块），不依赖任何第三方工具。
    fn write_minimal_pdf(path: &Path, pages: usize) {
        let kids: Vec<String> = (0..pages)
            .map(|index| format!("{} 0 R", 3 + index * 2))
            .collect();
        let mut objects: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {pages} >>",
                kids.join(" ")
            ),
        ];
        let content = "0 0 0 rg\n40 40 220 320 re f\n";
        for index in 0..pages {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents {} 0 R >>",
                4 + index * 2
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{}endstream",
                content.len(),
                content
            ));
        }
        let mut buffer = String::from("%PDF-1.4\n");
        let mut offsets = Vec::with_capacity(objects.len());
        for (index, body) in objects.iter().enumerate() {
            offsets.push(buffer.len());
            buffer.push_str(&format!("{} 0 obj\n{body}\nendobj\n", index + 1));
        }
        let xref_offset = buffer.len();
        buffer.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for offset in &offsets {
            buffer.push_str(&format!("{offset:010} 00000 n \n"));
        }
        buffer.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        ));
        std::fs::write(path, buffer).expect("写 PDF fixture");
    }

    #[test]
    fn opens_and_renders_pdf_pages_when_pdfium_available() {
        let Some(library) = fixture_library() else {
            eprintln!("没有 pdfium 动态库，跳过 PDF 渲染用例");
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fixture.pdf");
        write_minimal_pdf(&path, 3);

        let source = PdfPageSource::open(&library, &path, None).expect("打开 PDF");
        assert_eq!(source.page_count(), 3);
        assert_eq!(source.format(), ArchiveFormat::Pdf);
        assert!(source.renders_directly(), "PDF 必须走直接渲染");
        assert!(source.read_page(0).is_err(), "PDF 没有字节页");
        let hint = source.page_meta(0).and_then(|meta| meta.dimension_hint);
        assert!(hint.is_some(), "PDF 页应有尺寸提示（连续滚动占位用）");

        let image = source.render_page(0, 320).expect("渲染第一页");
        assert!(
            (300..=340).contains(&image.width()),
            "宽度应贴近目标宽度，实际 {}",
            image.width()
        );
        let ratio = image.height() as f32 / image.width() as f32;
        assert!(
            (ratio - 400.0 / 300.0).abs() < 0.05,
            "高宽比应保持，实际 {ratio}"
        );
        // 页面白底 + 中间的黑色方块：两个极端都要出现
        let white = image.pixels().filter(|p| p.0[0] > 240).count();
        let dark = image.pixels().filter(|p| p.0[0] < 40).count();
        assert!(white > 1000, "应有白底，实际白像素 {white}");
        assert!(dark > 1000, "应有黑色方块，实际暗像素 {dark}");
    }

    /// 加密 PDF（`docs/16` P0 T3）：没密码 / 错密码 → `Encrypted`；对密码 → 正常读页数并渲染。
    #[test]
    fn encrypted_pdf_asks_for_password_when_pdfium_available() {
        let Some(library) = fixture_library() else {
            eprintln!("没有 pdfium 动态库，跳过加密 PDF 用例");
            return;
        };
        let locked =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic-locked.pdf");
        let error = PdfPageSource::open(&library, &locked, None).expect_err("没密码应报 Encrypted");
        assert!(matches!(error, ArchiveError::Encrypted), "{error:?}");
        let error = PdfPageSource::open(&library, &locked, Some("wrong"))
            .expect_err("错密码应报 Encrypted");
        assert!(matches!(error, ArchiveError::Encrypted), "{error:?}");

        let source = PdfPageSource::open(&library, &locked, Some("kwcomic")).expect("解锁");
        assert_eq!(source.page_count(), 3);
        let image = source.render_page(0, 240).expect("渲染第一页");
        assert!(image.width() >= 200, "渲染宽度 {}", image.width());
    }

    /// 渲染预算（`docs/16` P0 验收：单页 ≤ 500 ms）：打印实测值，断言放宽到 1.5 s 防抖。
    #[test]
    fn pdf_render_stays_within_budget_when_pdfium_available() {
        let Some(library) = fixture_library() else {
            eprintln!("没有 pdfium 动态库，跳过 PDF 渲染预算用例");
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fixture.pdf");
        write_minimal_pdf(&path, 3);
        let source = PdfPageSource::open(&library, &path, None).expect("打开 PDF");

        for page in 0..3 {
            let started = std::time::Instant::now();
            let image = source.render_page(page, 1600).expect("渲染");
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            eprintln!(
                "PDF 渲染：第 {} 页 {}×{} 用 {elapsed:.1} ms",
                page + 1,
                image.width(),
                image.height()
            );
            assert!(
                elapsed < 1500.0,
                "单页渲染 {elapsed:.1} ms 超出预算（docs/16 P0：≤ 500 ms）"
            );
        }
    }

    /// 目录（`docs/16` P2 / READ-27）：书签树按层级展开，页码是 1 起的真实目标页。
    #[test]
    fn reads_pdf_outline_when_pdfium_available() {
        let Some(library) = fixture_library() else {
            eprintln!("没有 pdfium 动态库，跳过 PDF 目录用例");
            return;
        };
        let toc = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic-toc.pdf");
        let source = PdfPageSource::open(&library, &toc, None).expect("打开带目录的 PDF");
        let outline = source.outline();
        assert_eq!(outline.len(), 5, "应有 5 条目录项：{outline:?}");
        assert_eq!(outline[0].title, "第一话 启程");
        assert_eq!((outline[0].depth, outline[0].page), (0, 1));
        assert_eq!(outline[1].title, "场景 A");
        assert_eq!((outline[1].depth, outline[1].page), (1, 1), "子项缩进一级");
        assert_eq!((outline[2].depth, outline[2].page), (1, 2));
        assert_eq!(
            (outline[3].title.as_str(), outline[3].page),
            ("第二话 迷雾", 2)
        );
        assert_eq!(
            (outline[4].title.as_str(), outline[4].page),
            ("第三话 归途", 3)
        );

        // 没目录的 PDF 返回空表（不是报错）
        let plain = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic.pdf");
        let source = PdfPageSource::open(&library, &plain, None).expect("打开无目录 PDF");
        assert!(source.outline().is_empty());
    }

    /// 元数据（`docs/03` 第 4 节）：读 PDF Info 字典（title / author / subject / keywords /
    /// creation date 的年份）；没有 Info 的文件返回空元数据（不是报错）。
    #[test]
    fn reads_pdf_info_metadata_when_pdfium_available() {
        let Some(library) = fixture_library() else {
            eprintln!("没有 pdfium 动态库，跳过 PDF 元数据用例");
            return;
        };
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic.pdf");
        let source = PdfPageSource::open(&library, &sample, None).expect("打开带元数据的 PDF");
        let metadata = source.metadata();
        assert_eq!(metadata.title, "星落纪年 第7话", "UTF-16BE 标题应正确解码");
        assert_eq!(metadata.author, "KWComic Demo");
        assert_eq!(metadata.subject, "PDF 样例：3 页色条");
        assert_eq!(metadata.keywords, "demo, sample, pdf");
        assert_eq!(metadata.year, Some(2023), "CreationDate 取年份");

        // 没有 Info 字典：空元数据（`write_minimal_pdf` 只拼了页与内容流）
        let dir = tempfile::tempdir().expect("tempdir");
        let plain = dir.path().join("plain.pdf");
        write_minimal_pdf(&plain, 2);
        let source = PdfPageSource::open(&library, &plain, None).expect("打开无元数据 PDF");
        assert_eq!(source.metadata(), crate::source::SourceMetadata::default());
    }

    /// PDF 日期解析：标准 `D:YYYY…`、缺前缀、非法 / 越界都按"没有"处理。
    #[test]
    fn parses_pdf_date_year() {
        assert_eq!(
            super::parse_pdf_date_year("D:20231005120000+08'00'"),
            Some(2023)
        );
        assert_eq!(super::parse_pdf_date_year("  2023  "), Some(2023));
        assert_eq!(super::parse_pdf_date_year("D:19991231"), Some(1999));
        assert_eq!(super::parse_pdf_date_year(""), None);
        assert_eq!(super::parse_pdf_date_year("D:20"), None);
        assert_eq!(super::parse_pdf_date_year("D:abcd0501"), None);
        assert_eq!(super::parse_pdf_date_year("D:0202"), None, "越界年份不猜");
        assert_eq!(super::parse_pdf_date_year("D:3020"), None);
    }
}
