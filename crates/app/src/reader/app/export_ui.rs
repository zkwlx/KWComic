//! 导出与「保存当前页」（`docs/06` READ-22 / READ-25）。
//!
//! 子模块（`crates/app/src/reader/app.rs`）：页码范围解析 → 冲突预检 → 后台导出 → 进度与取消。
//! 真正的写盘在 `comic_reader_core::export`（`ExportJob`），这里只管界面状态与参数校验。

use super::*;

impl App {
    /// 保存当前页（READ-22）：另存为原始分辨率的 JPG。
    pub fn save_current_page(self: &Rc<Self>) {
        let Some((session_id, page, title)) = self.current_export_target() else {
            toast_async(&self.ui, crate::tr!("还没有打开的漫画").to_string());
            return;
        };
        let default_name = crate::tr!(
            "{} 第 {} 页.jpg",
            title.trim_end_matches(".cbz").trim_end_matches(".zip"),
            page,
        );
        let Some(path) = rfd::FileDialog::new()
            .set_title(crate::tr!("保存当前页"))
            .set_file_name(&default_name)
            .add_filter(crate::tr!("JPEG 图片"), &["jpg", "jpeg"])
            .save_file()
        else {
            return;
        };
        let dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or(default_name);
        self.run_export(
            session_id,
            ExportRequest {
                range: page.to_string(),
                dir,
                format: ExportFormat::Jpeg,
                quality: 88,
                apply_filters: true,
                naming: ExportNaming::Exact { file_name },
                overwrite: OverwritePolicy::Overwrite,
            },
            &crate::tr!("保存当前页"),
        );
    }

    /// 导出全部页（READ-22「导出页码范围…」的可选目录版）：命名 = 书名 + 三位页码。
    pub fn export_all_pages(self: &Rc<Self>) {
        let Some((session_id, _page, title)) = self.current_export_target() else {
            toast_async(&self.ui, crate::tr!("还没有打开的漫画").to_string());
            return;
        };
        let Some(dir) = rfd::FileDialog::new()
            .set_title(crate::tr!("导出到目录"))
            .pick_folder()
        else {
            return;
        };
        let prefix = title
            .trim_end_matches(".cbz")
            .trim_end_matches(".zip")
            .to_string();
        let request = ExportRequest {
            range: String::new(), // 空串 = 全部页
            dir,
            format: ExportFormat::Jpeg,
            quality: 88,
            apply_filters: true,
            naming: ExportNaming::Pattern { prefix },
            overwrite: OverwritePolicy::Overwrite,
        };
        self.export_after_conflict_check(session_id, request, &crate::tr!("导出全部页"));
    }

    /// 打开「导出页码范围」对话框（READ-22）：范围留空 = 全部页。
    pub(super) fn open_export_dialog(self: &Rc<Self>) {
        let Some((_session_id, _page, _title)) = self.current_export_target() else {
            toast_async(&self.ui, crate::tr!("还没有打开的漫画").to_string());
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_export_range(SharedString::default());
        ui.set_export_format(0);
        ui.set_export_apply_filters(true);
        ui.set_show_export(true);
        self.validate_export_range("", self.current_page_count().max(1));
    }

    /// 校验范围表达式并把结果写进对话框（hint / 能否导出）。
    pub(super) fn validate_export_range(self: &Rc<Self>, text: &str, page_count: u32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let page_count = page_count.max(1);
        if text.trim().is_empty() {
            ui.set_export_hint(SharedString::from(crate::tr!(
                "将导出全部 {} 页",
                page_count
            )));
            ui.set_export_hint_error(false);
            ui.set_export_can_confirm(true);
            return;
        }
        match comic_reader_core::parse_range(text, page_count) {
            Ok(pages) => {
                ui.set_export_hint(SharedString::from(crate::tr!(
                    "将导出 {} 页（第 {} 页起）",
                    pages.len(),
                    pages.first().copied().unwrap_or(1)
                )));
                ui.set_export_hint_error(false);
                ui.set_export_can_confirm(!pages.is_empty());
            }
            Err(error) => {
                ui.set_export_hint(SharedString::from(crate::tr!("{}", error)));
                ui.set_export_hint_error(true);
                ui.set_export_can_confirm(false);
            }
        }
    }

    /// 确认导出：选目录 → 组装请求 → 同名预检 → 后台导出。
    pub(super) fn confirm_export(self: &Rc<Self>) {
        let Some((session_id, _page, title)) = self.current_export_target() else {
            return;
        };
        let page_count = self.current_page_count().max(1);
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let range = ui.get_export_range().to_string();
        let format = match ui.get_export_format() {
            1 => ExportFormat::Png,
            2 => ExportFormat::Webp,
            _ => ExportFormat::Jpeg,
        };
        let apply_filters = ui.get_export_apply_filters();
        ui.set_show_export(false);
        let Some(dir) = rfd::FileDialog::new()
            .set_title(crate::tr!("导出到目录"))
            .pick_folder()
        else {
            return;
        };
        let prefix = title
            .trim_end_matches(".cbz")
            .trim_end_matches(".zip")
            .to_string();
        let request = ExportRequest {
            range: range.clone(),
            dir,
            format,
            quality: if format == ExportFormat::Jpeg {
                88
            } else {
                100
            },
            apply_filters,
            naming: ExportNaming::Pattern { prefix },
            overwrite: OverwritePolicy::Overwrite,
        };
        // 范围在确认前再校验一次：非法就不发起导出（对话框里已经红字说明）
        if !range.trim().is_empty() && comic_reader_core::parse_range(&range, page_count).is_err() {
            self.validate_export_range(&range, page_count);
            ui.set_show_export(true);
            return;
        }
        self.export_after_conflict_check(session_id, request, &crate::tr!("导出页码范围"));
    }

    /// 当前打开的漫画页数（没有会话时 0）。
    pub(super) fn current_page_count(self: &Rc<Self>) -> u32 {
        self.current()
            .map(|current| current.page_count)
            .unwrap_or(0)
    }

    /// 同名文件预检（覆盖 / 跳过 / 取消）→ 后台导出；两条导出入口共用。
    pub(super) fn export_after_conflict_check(
        self: &Rc<Self>,
        session_id: String,
        request: ExportRequest,
        label: &str,
    ) {
        // 同名文件预检（READ-22 的「覆盖 / 跳过 / 取消」）
        let conflicts = self.inner.manager.export_conflicts(&session_id, &request);
        let overwrite = match conflicts {
            Ok(list) if list.is_empty() => OverwritePolicy::Overwrite,
            Ok(list) => {
                let answer = rfd::MessageDialog::new()
                    .set_title(crate::tr!("有同名文件"))
                    .set_description(crate::tr!(
                        "目标目录里已有 {} 个同名文件。覆盖（是）/ 跳过（否）/ 取消？",
                        list.len(),
                    ))
                    .set_buttons(rfd::MessageButtons::YesNoCancel)
                    .show();
                match answer {
                    rfd::MessageDialogResult::Yes => OverwritePolicy::Overwrite,
                    rfd::MessageDialogResult::No => OverwritePolicy::Skip,
                    _ => return,
                }
            }
            Err(error) => {
                toast_async(&self.ui, crate::tr!("导出预检失败：{}", error));
                return;
            }
        };
        self.run_export(
            session_id,
            ExportRequest {
                overwrite,
                ..request
            },
            label,
        );
    }

    /// 取消正在进行的导出（菜单「取消导出」）。
    pub fn cancel_export(self: &Rc<Self>) {
        let cancel = self
            .inner
            .export_cancel
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        match cancel {
            Some(flag) => {
                flag.store(true, Ordering::Relaxed);
                toast_async(&self.ui, crate::tr!("正在取消导出…").to_string());
            }
            None => toast_async(&self.ui, crate::tr!("没有正在进行的导出").to_string()),
        }
    }

    /// 当前会话的（session_id, 当前页, 标题）；没有打开漫画时为 None。
    pub(super) fn current_export_target(&self) -> Option<(String, u32, String)> {
        let inner = Arc::clone(&self.inner);
        let current = inner.state.lock().ok().and_then(|slot| slot.clone())?;
        let page = self
            .ui
            .upgrade()
            .map(|ui| ui.get_page_index().max(1) as u32)
            .unwrap_or(1);
        let title = self
            .ui
            .upgrade()
            .map(|ui| ui.get_title_text().to_string())
            .unwrap_or_default();
        Some((current.id.clone(), page, title))
    }

    /// 后台导出 + 进度写进轻提示（每 300ms 一次）；取消标记一置就停。
    pub(super) fn run_export(
        self: &Rc<Self>,
        session_id: String,
        request: ExportRequest,
        label: &str,
    ) {
        let filters = self
            .inner
            .state
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|current| current.filters))
            .unwrap_or_default();
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut slot) = self.inner.export_cancel.lock() {
            if slot.is_some() {
                toast_async(&self.ui, crate::tr!("已经有一个导出在进行").to_string());
                return;
            }
            *slot = Some(Arc::clone(&cancel));
        }
        let manager = Arc::clone(&self.inner.manager);
        let weak = self.ui.clone();
        let inner = Arc::clone(&self.inner);
        let label = label.to_string();
        toast_async(&self.ui, crate::tr!("{}：正在准备…", label));
        std::thread::spawn(move || {
            let mut last = 0u64;
            let progress_weak = weak.clone();
            let label_for_progress = label.clone();
            let mut on_progress = |progress: comic_reader_core::ExportProgress| {
                let now = now_millis();
                let finished = progress.done >= progress.total;
                if !finished && now.saturating_sub(last) < 300 {
                    return !cancel.load(Ordering::Relaxed);
                }
                last = now;
                let text = crate::tr!(
                    "{}：{}/{}（第 {} 页）",
                    label_for_progress,
                    progress.done,
                    progress.total,
                    progress.page,
                );
                let weak = progress_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_toast_text(SharedString::from(text));
                    }
                });
                !cancel.load(Ordering::Relaxed)
            };
            let job = ExportJob {
                request: &request,
                filters,
                on_progress: Some(&mut on_progress),
            };
            let outcome = manager.export_pages(&session_id, job);
            if let Ok(mut slot) = inner.export_cancel.lock() {
                *slot = None;
            }
            let message = match outcome {
                Ok(summary) => crate::tr!(
                    "{}完成：写出 {} · 跳过 {} · 失败 {}{} → {}",
                    label,
                    summary.written,
                    summary.skipped,
                    summary.failed,
                    if summary.cancelled {
                        "（已取消）"
                    } else {
                        ""
                    },
                    summary.dir.display(),
                ),
                Err(error) => crate::tr!("{}失败：{}", label, error),
            };
            tracing::info!("{message}");
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_toast_text(SharedString::from(message));
                }
            });
        });
    }
}
