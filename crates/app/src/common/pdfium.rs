//! pdfium 动态库定位（`docs/16` P0 / `docs/12` GAP-P0-6）。
//!
//! 两个应用共用：阅读器用它渲染 PDF 页，书库用它给 PDF 数页数 / 抽封面。
//! 「动态库放在哪」是应用层的事（核心层不读环境变量，AGENTS §4）：这里按
//! `CS_PDFIUM_LIB` → `<data>/pdfium/` → 仓库 `vendor/pdfium/lib/` → 可执行文件同级 /
//! `../Frameworks` 的顺序查找，找到后由启动流程注入（阅读器给 `SessionManager`，
//! 书库给扫描与封面服务）。
//! 真正的 PDF 页面来源是 `comic_archive::PdfPageSource`（按目标宽度渲染、串行化）。
//!
//! 打包清单见 `docs/12` §7.2：macOS 放 `Contents/Frameworks` 并设 `@rpath`，
//! Windows 与 exe 同目录，Linux 加 `$ORIGIN` rpath；dylib 需单独签名 + 公证。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

/// 查找 pdfium 动态库（按优先级）：
/// 1. `CS_PDFIUM_LIB` 环境变量；
/// 2. 应用数据目录 `<data>/pdfium/libpdfium.dylib`（打包后的正式位置）；
/// 3. 仓库内 `vendor/pdfium/lib/libpdfium.dylib`（开发用，gitignore）；
/// 4. 可执行文件同级目录 / `../Frameworks`（`.app` 打包形态）。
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
