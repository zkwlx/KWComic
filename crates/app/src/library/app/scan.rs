//! 书库应用状态机（由 `library/app.rs` 拆出的模块，行为不变）：库扫描（后台线程 + 进度）
//!
//! 拆分原因：`app.rs` 已超 800 行冻结线（AGENTS.md 规模控制），只能拆不能加。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::status::*;
use super::*;

/// 手动扫描（LIB-02/LIB-03）：后台线程 + 进度回调（节流 100ms）。
impl App {
    /// 启动分钟级看门狗（只在 `App::start()` 调用；测试不装定时器）。
    pub(super) fn start_scan_scheduler(self: &Rc<Self>) {
        let this = Rc::clone(self);
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_secs(60),
            move || this.tick_scheduled_scan(),
        );
        *self.scan_timer.borrow_mut() = Some(timer);
    }

    /// 每分钟一次：按设置判断是否到点，到点就走静默增量扫描。
    fn tick_scheduled_scan(self: &Rc<Self>) {
        let settings = self.settings.borrow().value().clone();
        let last = self.inner.last_scan_at.lock().ok().and_then(|slot| *slot);
        let now = util::now_unix();
        if !super::scan_schedule::due_for_scheduled_scan(
            &settings.scan_schedule,
            settings.scan_interval_minutes,
            &settings.scan_daily_time,
            last,
            now,
            util::local_utc_offset_seconds(),
        ) {
            return;
        }
        self.mark_scan_triggered(now);
        tracing::info!(schedule = %settings.scan_schedule, "定时扫描触发");
        auto_scan_async(Arc::clone(&self.inner), self.ui.clone());
    }

    /// 设置面板：启动时更新开关（立即生效）。
    pub(super) fn set_update_on_startup(self: &Rc<Self>, enabled: bool) {
        match self.settings.borrow_mut().set(
            crate::settings::SettingKey::UpdateOnStartup,
            crate::settings::SettingValue::Flag(enabled),
        ) {
            Ok(()) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_update_on_startup(enabled);
                }
            }
            Err(error) => toast_async(&self.ui, crate::tr!("保存设置失败：{}", error)),
        }
    }

    /// 启动检查更新（`updates.checkOnStart`）：只落盘，下次启动时读它决定要不要查
    /// GitHub Releases（`library::run` 在窗口显示后调用 `check_updates_on_start`）。
    pub(super) fn set_check_on_start(self: &Rc<Self>, enabled: bool) {
        match self.settings.borrow_mut().set(
            crate::settings::SettingKey::CheckOnStart,
            crate::settings::SettingValue::Flag(enabled),
        ) {
            Ok(()) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_check_on_start(enabled);
                }
                set_toast(
                    &self.ui,
                    if enabled {
                        crate::tr!("启动时检查更新：开（只提示新版本，不下载）")
                    } else {
                        crate::tr!("启动时检查更新：关")
                    },
                );
            }
            Err(error) => toast_async(&self.ui, crate::tr!("保存设置失败：{}", error)),
        }
    }

    /// 设置面板：定时扫描（`off` / `interval` / `daily`；立即生效）。
    pub(super) fn set_scan_schedule(self: &Rc<Self>, schedule: String) {
        match self.settings.borrow_mut().set(
            crate::settings::SettingKey::ScanSchedule,
            crate::settings::SettingValue::Text(schedule.clone()),
        ) {
            Ok(()) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_scan_schedule(SharedString::from(schedule));
                }
            }
            Err(error) => toast_async(&self.ui, crate::tr!("保存设置失败：{}", error)),
        }
    }

    /// 设置面板：间隔分钟数（5–1440；非法输入提示但不落盘）。
    pub(super) fn set_scan_interval(self: &Rc<Self>, text: String) {
        let trimmed = text.trim().to_string();
        let parsed = trimmed.parse::<f64>();
        match parsed {
            Ok(minutes) => match self.settings.borrow_mut().set(
                crate::settings::SettingKey::ScanIntervalMinutes,
                crate::settings::SettingValue::Number(minutes),
            ) {
                Ok(()) => {
                    if let Some(ui) = self.ui.upgrade() {
                        ui.set_scan_interval_text(SharedString::from(trimmed));
                    }
                }
                Err(error) => toast_async(&self.ui, crate::tr!("保存设置失败：{}", error)),
            },
            Err(_) => toast_async(&self.ui, crate::tr!("间隔必须是整数分钟（5–1440）")),
        }
    }

    /// 设置面板：每日时刻（`HH:MM`，非法输入提示但不落盘）。
    pub(super) fn set_scan_daily_time(self: &Rc<Self>, text: String) {
        let trimmed = text.trim().to_string();
        match self.settings.borrow_mut().set(
            crate::settings::SettingKey::ScanDailyTime,
            crate::settings::SettingValue::Text(trimmed.clone()),
        ) {
            Ok(()) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_scan_daily_time_text(SharedString::from(trimmed));
                }
            }
            Err(error) => toast_async(&self.ui, crate::tr!("保存设置失败：{}", error)),
        }
    }

    /// 记录一次「自动扫描已触发」（启动 / 定时共用；定时调度据此判断间隔与今天是否扫过）。
    pub(super) fn mark_scan_triggered(self: &Rc<Self>, now: i64) {
        if let Ok(mut slot) = self.inner.last_scan_at.lock() {
            *slot = Some(now);
        }
    }
}

pub(super) fn scan_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    scan_async_inner(inner, weak, false, None);
}

/// 文件监听触发的自动增量扫描（GAP-P2-5）：不弹「已经在扫描」这类打扰性提示，
/// 且已有扫描在跑时直接跳过（那次扫描本来就会带上新文件）。
pub(super) fn auto_scan_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>) {
    scan_async_inner(inner, weak, true, None);
}

/// 子树扫描（`docs/12` R12「更新此文件夹」）：只枚举 / 判定这个目录的子树，
/// 缺失标记与空目录清理都限制在前缀内（`ScanOptions.under`）。
pub(super) fn scan_subtree_async(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, folder_id: i64) {
    scan_async_inner(inner, weak, false, Some(folder_id));
}

fn scan_async_inner(
    inner: Arc<Inner>,
    weak: slint::Weak<AppWindow>,
    quiet: bool,
    subtree_folder: Option<i64>,
) {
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
        // 子树扫描（R12）：把目录 id 换成相对路径；目录已经不在了就提示并收尾
        let (under, scope_name) = match subtree_folder {
            Some(folder_id) => {
                let folder = store
                    .list_folders()
                    .ok()
                    .and_then(|folders| folders.into_iter().find(|folder| folder.id == folder_id));
                match folder {
                    Some(folder) => (Some(folder.path.clone()), Some(folder.name)),
                    None => {
                        if let Ok(mut slot) = inner.scan_cancel.lock() {
                            *slot = None;
                        }
                        let weak = weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.set_scanning(false);
                                ui.set_show_loading(false);
                                ui.set_toast_text(SharedString::from(crate::tr!(
                                    "这个目录已经不存在了（可能在别处删掉了）"
                                )));
                            }
                        });
                        return;
                    }
                }
            }
            None => (None, None),
        };
        let last = Arc::new(AtomicU64::new(0));
        let progress_weak = weak.clone();
        let options = ScanOptions {
            extract_covers: true,
            max_files: 0,
            cancel: Some(Arc::clone(&cancel)),
            // PDF（docs/16 P0）：把 pdfium 路径交给扫描，PDF 才能数页数 / 抽封面；
            // 没找到时扫描会跳过 PDF 并计数（界面提示「跳过 N 个 PDF」）。
            pdfium_library: crate::common::pdfium::locate_library(),
            under: under.clone(),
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
            let (added, updated, skipped, failed, removed, total) = match &summary {
                Ok(summary) => (
                    summary.added,
                    summary.updated,
                    summary.skipped,
                    summary.failed,
                    summary.removed,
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
                    ("removed".to_string(), f64::from(removed)),
                    (
                        "rss_mb".to_string(),
                        crate::common::perf::rss_mb().unwrap_or(0.0),
                    ),
                ],
            );
        }
        let (message, changed) = match summary {
            Ok(summary) => {
                let detail = crate::tr!(
                    "新增 {} · 更新 {} · 跳过 {} · 失败 {} · 移除 {}{}{}",
                    summary.added,
                    summary.updated,
                    summary.skipped,
                    summary.failed,
                    summary.removed,
                    // PDF 暂不入库（docs/04 第 10 节）：说清楚，别让用户以为文件丢了
                    if summary.skipped_pdf > 0 {
                        crate::tr!(" · 跳过 {} 个 PDF（缺少 pdfium）", summary.skipped_pdf)
                    } else {
                        String::new()
                    },
                    if summary.cancelled {
                        "（已取消）"
                    } else {
                        ""
                    },
                );
                let message = match &scope_name {
                    Some(name) => crate::tr!("「{}」更新完成：{}", name, detail),
                    None => crate::tr!("扫描完成：{}", detail),
                };
                (
                    message,
                    summary.added > 0 || summary.updated > 0 || summary.removed > 0,
                )
            }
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
