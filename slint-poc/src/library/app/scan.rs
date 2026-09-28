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

/// 扫描（LIB-02/LIB-03）：后台线程 + 进度回调（节流 100ms）。
pub(super) fn scan_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    let Some(store) = inner.store() else {
        toast_async(&weak, "请先打开漫画库".to_string());
        return;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Ok(mut slot) = inner.scan_cancel.lock() else {
            return;
        };
        if slot.is_some() {
            toast_async(&weak, "扫描已经在进行中".to_string());
            return;
        }
        *slot = Some(Arc::clone(&cancel));
    }
    if let Some(ui) = weak.upgrade() {
        ui.set_scanning(true);
        ui.set_scan_progress(0.0);
        ui.set_scan_text(SharedString::from("正在枚举文件…"));
    }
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
                let text = format!(
                    "{}/{} · 新增 {} · 更新 {} · 跳过 {} · 失败 {}",
                    progress.scanned,
                    progress.total,
                    progress.added,
                    progress.updated,
                    progress.skipped,
                    progress.failed
                );
                let weak = progress_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_scan_progress(fraction);
                        ui.set_scan_text(SharedString::from(text));
                    }
                });
            })),
        };
        let summary = comic_library_core::scan_library(&store, options);
        if let Ok(mut slot) = inner.scan_cancel.lock() {
            *slot = None;
        }
        let message = match summary {
            Ok(summary) => format!(
                "扫描完成：新增 {} · 更新 {} · 跳过 {} · 失败 {} · 缺失 {}{}",
                summary.added,
                summary.updated,
                summary.skipped,
                summary.failed,
                summary.missing,
                if summary.cancelled {
                    "（已取消）"
                } else {
                    ""
                }
            ),
            Err(error) => format!("扫描失败：{error}"),
        };
        tracing::info!("{message}");
        let finish_weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = finish_weak.upgrade() {
                ui.set_scanning(false);
                ui.set_scan_progress(0.0);
                ui.set_scan_text(SharedString::default());
                ui.set_toast_text(SharedString::from(message));
            }
        });
        refresh_all_async(inner, weak);
    });
}
