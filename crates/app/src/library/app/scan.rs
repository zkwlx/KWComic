//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：库扫描（后台线程 + 进度）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::lifecycle::*;
#[allow(unused_imports)]
use super::metadata::*;
#[allow(unused_imports)]
use super::refresh::*;
#[allow(unused_imports)]
use super::rows::*;
#[allow(unused_imports)]
use super::selection::*;
#[allow(unused_imports)]
use super::sidebar::*;
#[allow(unused_imports)]
use super::stats::*;
#[allow(unused_imports)]
use super::status::*;
#[allow(unused_imports)]
use super::taxonomy::*;
#[allow(unused_imports)]
use super::view::*;
use super::*;

/// 手动扫描（LIB-02/LIB-03）：后台线程 + 进度回调（节流 100ms）。
pub(super) fn scan_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    scan_async_inner(inner, weak, false);
}

/// 文件监听触发的自动增量扫描（GAP-P2-5）：不弹「已经在扫描」这类打扰性提示，
/// 且已有扫描在跑时直接跳过（那次扫描本来就会带上新文件）。
pub(super) fn auto_scan_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    scan_async_inner(inner, weak, true);
}

fn scan_async_inner(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, quiet: bool) {
    let Some(store) = inner.store() else {
        if !quiet {
            toast_async(&weak, crate::tr!("请先打开漫画库").to_string());
        }
        return;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Ok(mut slot) = inner.scan_cancel.lock() else {
            return;
        };
        if slot.is_some() {
            if !quiet {
                toast_async(&weak, crate::tr!("扫描已经在进行中").to_string());
            } else {
                tracing::debug!("自动扫描跳过：已有扫描在跑");
            }
            return;
        }
        *slot = Some(Arc::clone(&cancel));
    }
    // 这段 UI 更新必须投回 UI 线程：create 流程是从**后台线程**调用 `scan_async` 的，
    // 而 Slint 的 `Weak::upgrade()` 在非 UI 线程直接返回 None（`i-slint-core` 的 api.rs）——
    // 早期实现因此静默跳过了「显示加载遮罩 / 状态条」，用户只看得到 toast（2026-09-30 修复）。
    let start_weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = start_weak.upgrade() else {
            return;
        };
        ui.set_scanning(true);
        ui.set_scan_progress(0.0);
        ui.set_scan_text(SharedString::from(crate::tr!("正在枚举文件…")));
        // 手动/首次扫描是阻塞式的：显示加载遮罩（自动增量扫描不打扰用户）
        if !quiet {
            ui.set_show_loading(true);
            ui.set_loading_progress(0.0);
            ui.set_loading_headline(SharedString::from(crate::tr!("正在加载漫画库…")));
            ui.set_loading_detail(SharedString::from(crate::tr!("正在枚举文件…")));
        }
    });
    std::thread::spawn(move || {
        let last = Arc::new(AtomicU64::new(0));
        let progress_weak = weak.clone();
        let options = ScanOptions {
            extract_covers: true,
            max_files: 0,
            cancel: Some(Arc::clone(&cancel)),
            on_progress: Some(Box::new(move |progress| {
                let now = now_millis();
                let previous = last.load(Ordering::Relaxed);
                let finished = progress.total > 0 && progress.scanned >= progress.total;
                if !finished && now.saturating_sub(previous) < 100 {
                    return;
                }
                last.store(now, Ordering::Relaxed);
                let fraction = if progress.total == 0 {
                    0.0
                } else {
                    progress.scanned as f32 / progress.total as f32
                };
                let text = crate::tr!(
                    "{}/{} · 新增 {} · 更新 {} · 跳过 {} · 失败 {}",
                    progress.scanned,
                    progress.total,
                    progress.added,
                    progress.updated,
                    progress.skipped,
                    progress.failed,
                );
                let headline = if progress.total == 0 {
                    crate::tr!("正在加载漫画库…").to_string()
                } else {
                    crate::tr!("正在加载漫画库… {} / {}", progress.scanned, progress.total)
                };
                let detail = crate::tr!(
                    "已入库 {} 本 · 当前：{}",
                    progress.added + progress.updated,
                    progress.current.clone().unwrap_or_default()
                );
                let weak = progress_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_scan_progress(fraction);
                        ui.set_scan_text(SharedString::from(text));
                        if !quiet {
                            ui.set_loading_progress(fraction);
                            ui.set_loading_headline(SharedString::from(headline));
                            ui.set_loading_detail(SharedString::from(detail));
                        }
                    }
                });
            })),
        };
        let scan_started = std::time::Instant::now();
        let summary = comic_library_core::scan_library(&store, options);
        let scan_ms = scan_started.elapsed().as_secs_f64() * 1000.0;
        if let Ok(mut slot) = inner.scan_cancel.lock() {
            *slot = None;
        }
        // 探针：建库首扫 / 手动扫描的总耗时（`docs/12` GAP-P3-3；正常启动时这一行不执行）
        if crate::common::perf::enabled() {
            let (added, updated, skipped, failed, missing, total) = match &summary {
                Ok(summary) => (
                    summary.added,
                    summary.updated,
                    summary.skipped,
                    summary.failed,
                    summary.missing,
                    summary.added + summary.updated + summary.skipped + summary.failed,
                ),
                Err(_) => (0, 0, 0, 0, 0, 0),
            };
            crate::common::perf::milestone(
                "library",
                "scan",
                &[
                    ("scan_ms".to_string(), crate::common::perf::round2(scan_ms)),
                    ("comics".to_string(), f64::from(total)),
                    ("added".to_string(), f64::from(added)),
                    ("updated".to_string(), f64::from(updated)),
                    ("skipped".to_string(), f64::from(skipped)),
                    ("failed".to_string(), f64::from(failed)),
                    ("missing".to_string(), f64::from(missing)),
                    (
                        "rss_mb".to_string(),
                        crate::common::perf::rss_mb().unwrap_or(0.0),
                    ),
                ],
            );
        }
        let (message, changed) = match summary {
            Ok(summary) => (
                crate::tr!(
                    "扫描完成：新增 {} · 更新 {} · 跳过 {} · 失败 {} · 缺失 {}{}{}",
                    summary.added,
                    summary.updated,
                    summary.skipped,
                    summary.failed,
                    summary.missing,
                    // PDF 暂不入库（docs/04 第 10 节）：说清楚，别让用户以为文件丢了
                    if summary.skipped_pdf > 0 {
                        crate::tr!(" · 跳过 {} 个 PDF（暂不支持）", summary.skipped_pdf)
                    } else {
                        String::new()
                    },
                    if summary.cancelled {
                        "（已取消）"
                    } else {
                        ""
                    },
                ),
                summary.added > 0 || summary.updated > 0 || summary.missing > 0,
            ),
            Err(error) => (crate::tr!("扫描失败：{}", error), true),
        };
        tracing::info!("{message}");
        let finish_weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = finish_weak.upgrade() {
                ui.set_scanning(false);
                ui.set_scan_progress(0.0);
                ui.set_scan_text(SharedString::default());
                ui.set_show_loading(false);
                // 自动扫描只在真的有变化（新增/更新/缺失/失败）时提示，避免每次都弹 toast
                if !quiet || changed {
                    ui.set_toast_text(SharedString::from(message));
                }
            }
        });
        refresh_all_async(inner, weak);
    });
}
