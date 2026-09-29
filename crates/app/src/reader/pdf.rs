//! PDF spike（`docs/12` GAP-P0-6 / `docs/11` §3.6）。
//!
//! 目的：验证「Slint 没有 WebView，PDF 必须自带 pdfium 动态库」这条路在 macOS 上能走通：
//! 动态加载预编译 `libpdfium.dylib` → 打开 PDF → 按目标宽度渲染成 RGBA（与页面渲染池同一交付形态）。
//!
//! 数据来源：`vendor/pdfium/lib/libpdfium.dylib`（bblanchon/pdfium-binaries，gitignore，不进仓库）
//! 或环境变量 `CS_PDFIUM_LIB` / 可执行文件同级目录。
//! 被谁消费：阅读器打开 `.pdf` 时做能力探测（能渲染就打印页数）；真正的「PDF 会话」尚未接入，
//! 失败/未接入都降级为「用系统程序打开」（`docs/11` §3.6 的降级要求）。
//!
//! 生产化要点（打包清单）见 `docs/12` §7.2 的 GAP-P0-6 记录：
//! macOS 放 `Contents/Frameworks` 并设 `@rpath`，Windows 与 exe 同目录，Linux 加 rpath；
//! 渲染放独立线程（崩溃时降级外部打开）；`pdfium-render`（BSD-3）与 pdfium 自带第三方许可清单。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use image::RgbaImage;
use pdfium_render::prelude::{PdfRenderConfig, Pdfium};

/// 查找 pdfium 动态库（按优先级）：
/// 1. `CS_PDFIUM_LIB` 环境变量；
/// 2. 应用数据目录 `<data>/pdfium/libpdfium.dylib`（打包后的正式位置）；
/// 3. 仓库内 `vendor/pdfium/lib/libpdfium.dylib`（开发用，gitignore）。
pub fn locate_library() -> Option<PathBuf> {
    let file_name = library_file_name();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(value) = std::env::var("CS_PDFIUM_LIB") {
        candidates.push(PathBuf::from(value));
    }
    if let Some(data_root) = comic_core::paths::default_app_data_root() {
        candidates.push(data_root.join("pdfium").join(file_name));
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    candidates.push(
        manifest
            .join("vendor")
            .join("pdfium")
            .join("lib")
            .join(file_name),
    );
    if let Ok(current) = std::env::current_exe()
        && let Some(dir) = current.parent()
    {
        candidates.push(dir.join(file_name));
        candidates.push(dir.join("..").join("Frameworks").join(file_name));
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn library_file_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "libpdfium.dylib"
    } else if cfg!(target_os = "windows") {
        "pdfium.dll"
    } else {
        "libpdfium.so"
    }
}

/// PDF spike 句柄：持有 pdfium 绑定，按需打开文档渲染单页。
///
/// 生产化时应把 `Pdfium` + 文档常驻在独立渲染线程里（这里是 spike，调用方按需构造）。
pub struct PdfSpike {
    pdfium: Pdfium,
    path: PathBuf,
}

impl PdfSpike {
    pub fn new(library: &Path, pdf: &Path) -> Result<Self, String> {
        let bindings = Pdfium::bind_to_library(library)
            .map_err(|error| crate::tr!("加载 pdfium 失败（{}）：{}", library.display(), error))?;
        Ok(Self {
            pdfium: Pdfium::new(bindings),
            path: pdf.to_path_buf(),
        })
    }

    pub fn page_count(&self) -> Result<usize, String> {
        let document = self
            .pdfium
            .load_pdf_from_file(&self.path, None)
            .map_err(|error| crate::tr!("打开 PDF 失败：{}", error))?;
        Ok(document.pages().len() as usize)
    }

    /// 渲染第 `index` 页（0 起）到 RGBA；`target_width` 是目标像素宽度（高度按页面比例）。
    pub fn render_page(&self, index: usize, target_width: u32) -> Result<RgbaImage, String> {
        let document = self
            .pdfium
            .load_pdf_from_file(&self.path, None)
            .map_err(|error| crate::tr!("打开 PDF 失败：{}", error))?;
        let page = document
            .pages()
            .get((index as u16).into())
            .map_err(|error| crate::tr!("取第 {} 页失败：{}", index + 1, error))?;
        let config = PdfRenderConfig::new().set_target_width(target_width.max(16) as i32);
        let bitmap = page
            .render_with_config(&config)
            .map_err(|error| crate::tr!("渲染第 {} 页失败：{}", index + 1, error))?;
        let image = bitmap
            .as_image()
            .map_err(|error| crate::tr!("转成图像失败：{}", error))?;
        Ok(image.to_rgba8())
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{PdfSpike, locate_library};

    /// 手写一个合法的一页 PDF（自带 xref），避免测试依赖外部 fixture。
    fn minimal_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>",
            "<< /Length 44 >>\nstream\nBT /F1 24 Tf 40 90 Td (Hello PDF) Tj ET\nendstream",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        ];
        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{}\nendobj\n", index + 1, body));
        }
        let xref_offset = out.len();
        out.push_str(&format!("xref\n0 {}\n", objects.len() + 1));
        out.push_str("0000000000 65535 f \n");
        for offset in &offsets {
            out.push_str(&format!("{offset:010} 00000 n \n"));
        }
        out.push_str(&format!(
            "trailer\n<< /Root 1 0 R /Size {} >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        ));
        out.into_bytes()
    }

    #[test]
    fn renders_first_page_when_pdfium_is_vendored() {
        let Some(library) = locate_library() else {
            eprintln!("跳过：未找到 pdfium 动态库（见 docs/12 GAP-P0-6 的获取方式）");
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let pdf_path = dir.path().join("sample.pdf");
        std::fs::write(&pdf_path, minimal_pdf()).expect("写 PDF");

        let spike = PdfSpike::new(&library, &pdf_path).expect("加载 pdfium + 打开 PDF");
        assert_eq!(spike.page_count().expect("页数"), 1);

        let image = spike.render_page(0, 400).expect("渲染第一页");
        assert!(
            image.width() >= 380 && image.width() <= 420,
            "宽度：{}",
            image.width()
        );
        assert!(
            image.height() >= 180 && image.height() <= 220,
            "高度：{}",
            image.height()
        );
        // 页面是白底 + 黑字：至少要有纯白像素，且不能全白（说明文字画上去了）
        let white = image
            .pixels()
            .filter(|pixel| pixel[0] > 240 && pixel[1] > 240)
            .count();
        assert!(white > 100, "应有白色背景像素：{white}");
        assert!(
            image.pixels().any(|pixel| pixel[0] < 80),
            "应有黑色文字像素"
        );
    }
}
