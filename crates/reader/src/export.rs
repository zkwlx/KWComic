//! 保存当前页 / 导出页码范围（见 `docs/06` READ-22）。
//!
//! 数据来源：会话对应的压缩包页面；输出：原始分辨率的 JPG/PNG 文件。
//! 被谁消费：阅读器应用的「保存当前页」与「导出全部页」。
//! 规则：范围表达式支持 `5-12` 与 `1,3,5-9`；同名文件按覆盖策略处理；
//! 每页先写 `.part` 临时文件再 rename，失败或取消时清理，避免留下半成品。

use std::path::{Path, PathBuf};

use comic_imaging::{Filters, OutputFormat, Rotation};

use crate::error::ReaderError;
use crate::session::{ReaderSession, SessionManager, rotation_degrees};

/// 导出格式（READ-22 的 JPG/PNG/WebP；WebP 为无损编码，见 `docs/04` 第 6 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Jpeg,
    Png,
    Webp,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Jpeg => "jpg",
            ExportFormat::Png => "png",
            ExportFormat::Webp => "webp",
        }
    }

    /// 解析界面传来的格式键（`jpg` / `jpeg` / `png` / `webp`）。
    pub fn from_key(key: &str) -> Result<Self, ReaderError> {
        match key {
            "jpg" | "jpeg" => Ok(ExportFormat::Jpeg),
            "png" => Ok(ExportFormat::Png),
            "webp" => Ok(ExportFormat::Webp),
            other => Err(ReaderError::State(format!(
                "导出格式不支持：{other}（可选 jpg / png / webp）"
            ))),
        }
    }

    fn to_output(self) -> OutputFormat {
        match self {
            ExportFormat::Jpeg => OutputFormat::Jpeg,
            ExportFormat::Png => OutputFormat::Png,
            ExportFormat::Webp => OutputFormat::Webp,
        }
    }
}

/// 同名文件策略：「覆盖 / 全部覆盖」落到 `Overwrite`，「跳过」落到 `Skip`；取消由前端直接放弃。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwritePolicy {
    Overwrite,
    Skip,
}

impl OverwritePolicy {
    pub fn from_key(key: &str) -> Result<Self, ReaderError> {
        match key {
            "overwrite" => Ok(OverwritePolicy::Overwrite),
            "skip" => Ok(OverwritePolicy::Skip),
            other => Err(ReaderError::State(format!("覆盖策略不支持：{other}"))),
        }
    }
}

/// 输出文件命名来源：范围导出按「前缀 + 页码」生成，另存为用用户选定的文件名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportNaming {
    Pattern { prefix: String },
    Exact { file_name: String },
}

/// 导出请求（命令层从界面参数映射；图像调整另经 [`ExportJob::filters`] 传入）。
#[derive(Debug, Clone, PartialEq)]
pub struct ExportRequest {
    /// 形如 `5-12` 或 `1,3,5-9`；空串表示全部页。
    pub range: String,
    pub dir: PathBuf,
    pub format: ExportFormat,
    pub quality: u8,
    /// 是否套用会话当前的图像调整（READ-22 的开关）。
    pub apply_filters: bool,
    pub naming: ExportNaming,
    pub overwrite: OverwritePolicy,
}

/// 单页导出进度（`done`/`total` 用于进度条，`page` 用于「正在导出第 N 页」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportProgress {
    pub done: u32,
    pub total: u32,
    pub page: u32,
}

/// 一次导出作业：请求 + 会话当前图像调整 + 进度回调。
///
/// 回调返回 `false` 表示取消（前端进度对话框的「取消」按钮）；取消后不再写后续页。
pub struct ExportJob<'a> {
    pub request: &'a ExportRequest,
    /// 会话当前的图像调整；`request.apply_filters` 为 false 时忽略。
    pub filters: Filters,
    pub on_progress: Option<&'a mut dyn FnMut(ExportProgress) -> bool>,
}

/// 导出结果汇总（READ-22 的「已完成 N 张，跳过 N 张，失败 N 张」）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportSummary {
    pub written: u32,
    pub skipped: u32,
    pub failed: u32,
    /// 用户取消后为 true（已完成的部分保留）。
    pub cancelled: bool,
    /// 实际写出的页码（升序）。
    pub pages: Vec<u32>,
    pub dir: PathBuf,
}

impl SessionManager {
    /// 同名文件预检（READ-22 的「覆盖 / 全部覆盖 / 跳过 / 取消」提示）。
    ///
    /// 返回目标目录里已存在的文件路径；范围非法时同样报错，便于前端在导出前提示。
    pub fn export_conflicts(
        &self,
        session_id: &str,
        request: &ExportRequest,
    ) -> Result<Vec<PathBuf>, ReaderError> {
        let session = self.session(session_id)?;
        let pages = {
            let guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            parse_range(&request.range, guard.page_count)?
        };
        let mut conflicts = Vec::new();
        for page in pages {
            let target = request.dir.join(file_name_for(request, page)?);
            if target.exists() {
                conflicts.push(target);
            }
        }
        Ok(conflicts)
    }

    /// 导出指定页（**原始分辨率**，与当前显示尺寸无关）。
    pub fn export_pages(
        &self,
        session_id: &str,
        job: ExportJob<'_>,
    ) -> Result<ExportSummary, ReaderError> {
        let request = job.request;
        let session = self.session(session_id)?;
        let (hash, pages, base_rotation, page_rotation, estimate_bytes) = {
            let guard = session
                .lock()
                .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
            let pages = parse_range(&request.range, guard.page_count)?;
            let estimate = estimate_output_bytes(&guard, &pages);
            (
                guard.hash.clone(),
                pages,
                guard.state.rotation,
                guard.state.page_rotation.clone(),
                estimate,
            )
        };
        if let ExportNaming::Exact { .. } = request.naming {
            if pages.len() > 1 {
                return Err(ReaderError::State(
                    "另存为只支持单页；多页请使用「导出页码范围…」".to_string(),
                ));
            }
        }

        let mut summary = ExportSummary {
            dir: request.dir.clone(),
            ..ExportSummary::default()
        };
        if pages.is_empty() {
            return Ok(summary);
        }
        std::fs::create_dir_all(&request.dir)?;
        ensure_disk_space(&request.dir, estimate_bytes)?;

        let total = pages.len() as u32;
        let mut on_progress = job.on_progress;
        for (index, page) in pages.iter().copied().enumerate() {
            let target = request.dir.join(file_name_for(request, page)?);
            if target.exists() && request.overwrite == OverwritePolicy::Skip {
                summary.skipped += 1;
                continue;
            }
            let rotation = resolve_rotation(
                page_rotation.get(&page).copied(),
                rotation_degrees(base_rotation),
            );
            let filters = if request.apply_filters {
                job.filters
            } else {
                Filters::NONE
            };
            match self.write_export_page(session_id, page, filters, rotation, request, &target) {
                Ok(()) => {
                    summary.written += 1;
                    summary.pages.push(page);
                }
                Err(err) => {
                    tracing::warn!(page, error = %err, "导出页面失败");
                    summary.failed += 1;
                }
            }
            if let Some(callback) = on_progress.as_mut() {
                let keep_going = callback(ExportProgress {
                    done: index as u32 + 1,
                    total,
                    page,
                });
                if !keep_going {
                    summary.cancelled = true;
                    break;
                }
            }
        }
        tracing::info!(
            hash = %hash,
            written = summary.written,
            skipped = summary.skipped,
            failed = summary.failed,
            cancelled = summary.cancelled,
            dir = %request.dir.display(),
            "页码范围导出完成"
        );
        Ok(summary)
    }

    /// 渲染一页并原子写入目标路径（先 `.part` 再 rename，失败清理临时文件）。
    fn write_export_page(
        &self,
        session_id: &str,
        page: u32,
        filters: Filters,
        rotation: Rotation,
        request: &ExportRequest,
        target: &Path,
    ) -> Result<(), ReaderError> {
        let bytes = self.render_for_export(session_id, page, filters, rotation, request)?;
        let temporary = temporary_path(target);
        let write = std::fs::write(&temporary, bytes)
            .map_err(ReaderError::from)
            .and_then(|()| std::fs::rename(&temporary, target).map_err(ReaderError::from));
        if let Err(err) = write {
            let _ = std::fs::remove_file(&temporary);
            return Err(err);
        }
        Ok(())
    }

    /// 以原始分辨率渲染一页（导出用）。
    fn render_for_export(
        &self,
        session_id: &str,
        page: u32,
        filters: Filters,
        rotation: Rotation,
        request: &ExportRequest,
    ) -> Result<Vec<u8>, ReaderError> {
        let session = self.session(session_id)?;
        let guard = session
            .lock()
            .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
        let index = (page - 1) as usize;
        let mut image = if guard.source.renders_directly() {
            // PDF 这类来源没有字节页（`docs/16` D-PDF-2）：按「导出分辨率」直接渲染。
            // 页尺寸提示是 288 DPI 的估算值，作为导出分辨率足够清晰。
            let width = guard
                .source
                .page_meta(index)
                .and_then(|meta| meta.dimension_hint)
                .map(|(width, _)| width)
                .unwrap_or(1600);
            guard.source.render_page(index, width)?
        } else {
            let bytes = guard.source.read_page(index)?;
            comic_imaging::decode(&bytes)?.image
        };
        if !filters.is_none() {
            comic_imaging::apply_filters(&mut image, &filters);
        }
        if rotation != Rotation::None {
            image = comic_imaging::apply_rotation(&image, rotation);
        }
        comic_imaging::encode_image(&image, request.format.to_output(), request.quality.max(1))
            .map_err(ReaderError::from)
    }
}

/// 解析范围表达式；空串返回全部页。非法值报错并给出正确格式示例（READ-22 边界）。
pub fn parse_range(expression: &str, page_count: u32) -> Result<Vec<u32>, ReaderError> {
    if page_count == 0 {
        return Ok(Vec::new());
    }
    let trimmed = expression.trim();
    if trimmed.is_empty() {
        return Ok((1..=page_count).collect());
    }
    let mut pages: Vec<u32> = Vec::new();
    for part in trimmed.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(invalid_range(expression));
        }
        let (start, end) = match part.split_once('-') {
            Some((start, end)) => {
                let start = start
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| invalid_range(expression))?;
                let end = end
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| invalid_range(expression))?;
                (start, end)
            }
            None => {
                let page = part.parse::<u32>().map_err(|_| invalid_range(expression))?;
                (page, page)
            }
        };
        if start == 0 || end == 0 || start > end || end > page_count {
            return Err(invalid_range(expression));
        }
        for page in start..=end {
            if !pages.contains(&page) {
                pages.push(page);
            }
        }
    }
    pages.sort_unstable();
    Ok(pages)
}

/// 输出文件名：另存为用用户选定的名字，范围导出用「前缀 - 第N页.扩展名」。
fn file_name_for(request: &ExportRequest, page: u32) -> Result<String, ReaderError> {
    let extension = request.format.extension();
    match &request.naming {
        ExportNaming::Pattern { prefix } => {
            let prefix = prefix.trim();
            if prefix.is_empty() {
                Ok(format!("第{page}页.{extension}"))
            } else {
                Ok(format!("{prefix} - 第{page}页.{extension}"))
            }
        }
        ExportNaming::Exact { file_name } => {
            if file_name.trim().is_empty() {
                return Err(ReaderError::State("另存为文件名不能为空".to_string()));
            }
            Ok(file_name.clone())
        }
    }
}

/// 临时文件路径：在目标文件名后追加 `.part`，rename 后不残留（READ-22 取消清理）。
fn temporary_path(target: &Path) -> PathBuf {
    let mut name = target
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "export".to_string());
    name.push_str(".part");
    target.with_file_name(name)
}

/// 逐页旋转：命中 `page_rotation` 用逐页值，否则用会话全局值（与 READ-10 的渲染规则一致）。
fn resolve_rotation(page_override: Option<u16>, base_degrees: u16) -> Rotation {
    match page_override.unwrap_or(base_degrees) % 360 {
        90 => Rotation::Cw90,
        180 => Rotation::Cw180,
        270 => Rotation::Cw270,
        _ => Rotation::None,
    }
}

/// 估算输出体积：源图未压缩体积之和 × 1.5 + 32 MiB 余量（解码缓冲 + 重编码波动）。
fn estimate_output_bytes(session: &ReaderSession, pages: &[u32]) -> u64 {
    let mut total: u64 = 0;
    for page in pages {
        let index = (*page - 1) as usize;
        let Some(meta) = session.source.page_meta(index) else {
            continue;
        };
        total = total.saturating_add(meta.uncompressed_size.or(meta.compressed_size).unwrap_or(0));
    }
    total
        .saturating_add(total / 2)
        .saturating_add(32 * 1024 * 1024)
}

/// 写盘前检查目标目录可用空间（READ-22「写入前检查磁盘空间」）。
fn ensure_disk_space(dir: &Path, required_bytes: u64) -> Result<(), ReaderError> {
    let available = fs4::available_space(dir)?;
    if available < required_bytes {
        return Err(ReaderError::State(format!(
            "目标目录可用空间不足：需要约 {}，可用 {}",
            format_bytes(required_bytes),
            format_bytes(available)
        )));
    }
    Ok(())
}

/// 人类可读的体积（错误信息用，MB 足够）。
fn format_bytes(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        format!("{} MB", bytes / MIB)
    } else {
        format!("{} KB", bytes.max(1) / 1024)
    }
}

fn invalid_range(expression: &str) -> ReaderError {
    ReaderError::State(format!(
        "页码范围非法：{expression}（示例：5-12 或 1,3,5-9）"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionManager;
    use crate::state_store::ReaderStateStore;
    use crate::test_fixtures::write_cbz;
    use std::sync::Arc;

    fn manager() -> Arc<SessionManager> {
        let store = ReaderStateStore::in_memory().expect("内存状态库");
        Arc::new(SessionManager::new(Arc::new(store)))
    }

    fn request(dir: &Path, range: &str, format: ExportFormat) -> ExportRequest {
        ExportRequest {
            range: range.to_string(),
            dir: dir.to_path_buf(),
            format,
            quality: 90,
            apply_filters: false,
            naming: ExportNaming::Pattern {
                prefix: "星落 7".to_string(),
            },
            overwrite: OverwritePolicy::Skip,
        }
    }

    #[test]
    fn parses_range_expressions() {
        assert_eq!(parse_range("5-7", 10).expect("范围"), vec![5, 6, 7]);
        assert_eq!(parse_range("1,3,5-6", 10).expect("混合"), vec![1, 3, 5, 6]);
        assert_eq!(parse_range("", 3).expect("空 = 全部"), vec![1, 2, 3]);
        assert_eq!(parse_range("3,3,1", 5).expect("去重并排序"), vec![1, 3]);
        assert_eq!(parse_range("", 0).expect("空书"), Vec::<u32>::new());
        assert!(parse_range("0-2", 5).is_err());
        assert!(parse_range("4-2", 5).is_err());
        assert!(parse_range("1-99", 5).is_err());
        assert!(parse_range("abc", 5).is_err());
        assert!(parse_range("1,,2", 5).is_err());
    }

    #[test]
    fn exports_range_at_original_resolution() {
        let dir = tempfile::tempdir().expect("临时目录");
        let cbz = write_cbz(dir.path(), "book.cbz", 8, 90, 140);
        let out = dir.path().join("out");
        let manager = manager();
        let opened = manager.open(&cbz, None).expect("打开漫画");

        let summary = manager
            .export_pages(
                &opened.session_id,
                ExportJob {
                    request: &request(&out, "5-6", ExportFormat::Jpeg),
                    filters: Filters::NONE,
                    on_progress: None,
                },
            )
            .expect("导出页码范围");

        assert_eq!(summary.written, 2, "应写出两页：{summary:?}");
        assert_eq!(summary.failed, 0);
        assert_eq!(summary.pages, vec![5, 6]);
        for page in [5, 6] {
            let path = out.join(format!("星落 7 - 第{page}页.jpg"));
            assert!(path.exists(), "缺少 {}", path.display());
            let bytes = std::fs::read(&path).expect("读回导出文件");
            let decoded = comic_imaging::decode(&bytes).expect("解码导出文件");
            assert_eq!(
                (decoded.image.width(), decoded.image.height()),
                (90, 140),
                "导出分辨率应与原始一致"
            );
        }
    }

    /// PDF（`docs/16` D-PDF-2）：没有字节页的来源也要能导出——按页尺寸提示（288 DPI）直接渲染。
    #[test]
    fn exports_pdf_page_when_pdfium_available() {
        let Some(library) = crate::test_fixtures::pdfium_library() else {
            eprintln!("没有 pdfium 动态库，跳过 PDF 导出用例");
            return;
        };
        let dir = tempfile::tempdir().expect("临时目录");
        let pdf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic.pdf");
        let out = dir.path().join("out");
        let manager = manager();
        manager.set_pdfium_library(Some(library));
        let opened = manager.open(&pdf, None).expect("打开 PDF");
        assert_eq!(opened.page_count, 3);

        let summary = manager
            .export_pages(
                &opened.session_id,
                ExportJob {
                    request: &request(&out, "2", ExportFormat::Png),
                    filters: Filters::NONE,
                    on_progress: None,
                },
            )
            .expect("导出 PDF 页");
        assert_eq!(summary.written, 1, "应写出 1 页：{summary:?}");
        assert_eq!(summary.failed, 0);

        let exported = out.join("星落 7 - 第2页.png");
        assert!(exported.exists(), "缺少 {}", exported.display());
        let decoded = comic_imaging::decode(&std::fs::read(&exported).expect("读回导出文件"))
            .expect("解码导出文件");
        // A5 幅面按 288 DPI ≈ 1680×2380：只断言「明显大于缩略图」与纵横比（不同 pdfium 版本取整略有差异）
        assert!(
            decoded.image.width() > 1000,
            "PDF 导出应接近原始分辨率，实际 {}",
            decoded.image.width()
        );
        let ratio = decoded.image.height() as f32 / decoded.image.width() as f32;
        assert!((ratio - 595.0 / 420.0).abs() < 0.05, "纵横比 {ratio}");
    }

    #[test]
    fn skips_or_overwrites_existing_files() {
        let dir = tempfile::tempdir().expect("临时目录");
        let cbz = write_cbz(dir.path(), "book.cbz", 3, 60, 80);
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).expect("建目录");
        let manager = manager();
        let opened = manager.open(&cbz, None).expect("打开漫画");
        let existing = out.join("星落 7 - 第2页.jpg");
        std::fs::write(&existing, b"old").expect("预置同名文件");

        let skip = manager
            .export_pages(
                &opened.session_id,
                ExportJob {
                    request: &request(&out, "2", ExportFormat::Jpeg),
                    filters: Filters::NONE,
                    on_progress: None,
                },
            )
            .expect("跳过导出");
        assert_eq!((skip.written, skip.skipped), (0, 1));
        assert_eq!(std::fs::read(&existing).expect("读同名文件"), b"old");

        let mut overwrite = request(&out, "2", ExportFormat::Jpeg);
        overwrite.overwrite = OverwritePolicy::Overwrite;
        let forced = manager
            .export_pages(
                &opened.session_id,
                ExportJob {
                    request: &overwrite,
                    filters: Filters::NONE,
                    on_progress: None,
                },
            )
            .expect("覆盖导出");
        assert_eq!((forced.written, forced.skipped), (1, 0));
        let bytes = std::fs::read(&existing).expect("读覆盖后的文件");
        assert_ne!(bytes.as_slice(), b"old");
        assert!(comic_imaging::decode(&bytes).is_ok());
    }

    #[test]
    fn rejects_invalid_range_without_writing() {
        let dir = tempfile::tempdir().expect("临时目录");
        let cbz = write_cbz(dir.path(), "book.cbz", 3, 60, 80);
        let out = dir.path().join("out");
        let manager = manager();
        let opened = manager.open(&cbz, None).expect("打开漫画");
        let err = manager
            .export_pages(
                &opened.session_id,
                ExportJob {
                    request: &request(&out, "9-12", ExportFormat::Jpeg),
                    filters: Filters::NONE,
                    on_progress: None,
                },
            )
            .expect_err("非法范围应报错");
        assert!(err.to_string().contains("页码范围非法"), "实际：{err}");
        assert!(!out.exists(), "非法范围不应写任何文件");
    }

    #[test]
    fn cancel_keeps_written_pages_and_leaves_no_partial_files() {
        let dir = tempfile::tempdir().expect("临时目录");
        let cbz = write_cbz(dir.path(), "book.cbz", 4, 60, 80);
        let out = dir.path().join("out");
        let manager = manager();
        let opened = manager.open(&cbz, None).expect("打开漫画");
        let mut seen = Vec::new();
        let mut on_progress = |progress: ExportProgress| {
            seen.push(progress);
            progress.done < 2
        };
        let summary = manager
            .export_pages(
                &opened.session_id,
                ExportJob {
                    request: &request(&out, "1-4", ExportFormat::Jpeg),
                    filters: Filters::NONE,
                    on_progress: Some(&mut on_progress),
                },
            )
            .expect("取消导出");
        assert!(summary.cancelled, "应标记为取消：{summary:?}");
        assert_eq!(summary.written, 2);
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].total, 4);
        let leftovers: Vec<String> = std::fs::read_dir(&out)
            .expect("读目录")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.ends_with(".part"))
            .collect();
        assert!(leftovers.is_empty(), "不应留下临时文件：{leftovers:?}");
        assert!(!out.join("星落 7 - 第3页.jpg").exists());
    }

    #[test]
    fn applies_filters_and_page_rotation_when_requested() {
        let dir = tempfile::tempdir().expect("临时目录");
        let cbz = write_cbz(dir.path(), "book.cbz", 2, 60, 80);
        let out = dir.path().join("out");
        let manager = manager();
        let opened = manager.open(&cbz, None).expect("打开漫画");
        manager
            .set_rotation(&opened.session_id, Some(1), 90)
            .expect("设置逐页旋转");
        let mut rotated = request(&out, "1", ExportFormat::Png);
        rotated.apply_filters = true;
        rotated.naming = ExportNaming::Exact {
            file_name: "当前页.png".to_string(),
        };
        rotated.overwrite = OverwritePolicy::Overwrite;
        manager
            .export_pages(
                &opened.session_id,
                ExportJob {
                    request: &rotated,
                    filters: Filters {
                        brightness: 40,
                        contrast: 0,
                        gamma: 0,
                    },
                    on_progress: None,
                },
            )
            .expect("应用调整导出");
        let bytes = std::fs::read(out.join("当前页.png")).expect("读导出文件");
        let decoded = comic_imaging::decode(&bytes).expect("解码");
        assert_eq!(
            (decoded.image.width(), decoded.image.height()),
            (80, 60),
            "旋转 90° 后宽高应互换"
        );
    }

    #[test]
    fn exact_naming_rejects_multiple_pages() {
        let dir = tempfile::tempdir().expect("临时目录");
        let cbz = write_cbz(dir.path(), "book.cbz", 3, 60, 80);
        let manager = manager();
        let opened = manager.open(&cbz, None).expect("打开漫画");
        let mut exact = request(&dir.path().join("out"), "1-2", ExportFormat::Jpeg);
        exact.naming = ExportNaming::Exact {
            file_name: "一页.jpg".to_string(),
        };
        let err = manager
            .export_pages(
                &opened.session_id,
                ExportJob {
                    request: &exact,
                    filters: Filters::NONE,
                    on_progress: None,
                },
            )
            .expect_err("多页另存为应报错");
        assert!(err.to_string().contains("另存为只支持单页"), "实际：{err}");
    }

    #[test]
    fn refuses_when_disk_space_is_insufficient() {
        let dir = tempfile::tempdir().expect("临时目录");
        let err = ensure_disk_space(dir.path(), u64::MAX / 2).expect_err("空间不足应报错");
        assert!(err.to_string().contains("可用空间不足"), "实际：{err}");
    }

    #[test]
    fn reports_existing_targets_before_export() {
        let dir = tempfile::tempdir().expect("临时目录");
        let cbz = write_cbz(dir.path(), "book.cbz", 3, 60, 80);
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).expect("建目录");
        std::fs::write(out.join("星落 7 - 第2页.jpg"), b"old").expect("预置同名文件");
        let manager = manager();
        let opened = manager.open(&cbz, None).expect("打开漫画");

        let conflicts = manager
            .export_conflicts(
                &opened.session_id,
                &request(&out, "1-3", ExportFormat::Jpeg),
            )
            .expect("预检同名文件");
        assert_eq!(conflicts, vec![out.join("星落 7 - 第2页.jpg")]);
    }

    #[test]
    fn format_keys_map_to_supported_formats() {
        assert_eq!(
            ExportFormat::from_key("jpg").expect("jpg"),
            ExportFormat::Jpeg
        );
        assert_eq!(
            ExportFormat::from_key("png").expect("png"),
            ExportFormat::Png
        );
        assert_eq!(
            ExportFormat::from_key("webp").expect("webp"),
            ExportFormat::Webp
        );
        assert!(ExportFormat::from_key("gif").is_err());
        assert_eq!(
            OverwritePolicy::from_key("skip").expect("skip"),
            OverwritePolicy::Skip
        );
    }
}
