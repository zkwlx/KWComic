//! 归集到作者目录（2026-11-08）：作者分组 → 用户确认目标目录 → 预览 → 移动/撤销。
//!
//! 数据来源：当前查询结果 `Inner.results` + `parse_creator_hint`。
//! 核心移动复用 `comic_library_core::organize_author_*`；UI 线程不做 SQLite / 移动。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::refresh::*;
use super::*;
use crate::library::author_archive_view::{AuthorGroup, CreatorSource, build_author_groups};
use comic_library_core::{
    AuthorArchiveTarget, ConflictPolicy, RenameRow, RenameStatus, RenameSummary, UndoSummary,
    sanitize_name,
};

#[derive(Debug, Clone)]
struct GroupDraft {
    key: String,
    author: String,
    organization: String,
    source: CreatorSource,
    ambiguous: bool,
    comic_ids: Vec<i64>,
    target_path: String,
}

#[derive(Debug, Default)]
pub(super) struct AuthorArchiveState {
    groups: Vec<GroupDraft>,
    previews: Vec<RenameRow>,
    targets: Vec<AuthorArchiveTarget>,
    run_id: Option<i64>,
    auto_suffix: bool,
    org_layer: bool,
}

impl App {
    /// 打开向导：优先右键的那部，否则当前选择；桌面头部的“全部结果”由 `open_author_archive_all` 使用。
    pub(super) fn open_author_archive(self: &Rc<Self>, comic_id: Option<i64>) {
        let ids = match comic_id {
            Some(id) => self.organize_targets_for(id),
            None => self.selected_ids(),
        };
        self.open_author_archive_ids(ids, false);
    }

    /// 搜索结果头：把当前结果全部放进向导。
    pub(super) fn open_author_archive_all(self: &Rc<Self>) {
        let ids = self
            .inner
            .results
            .lock()
            .map(|rows| rows.iter().map(|row| row.id).collect())
            .unwrap_or_default();
        self.open_author_archive_ids(ids, true);
    }

    fn open_author_archive_ids(self: &Rc<Self>, ids: Vec<i64>, from_header: bool) {
        if ids.is_empty() {
            return;
        }
        let rows: Vec<ComicRow> = self
            .inner
            .results
            .lock()
            .map(|rows| {
                rows.iter()
                    .filter(|row| ids.contains(&row.id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if rows.is_empty() {
            return;
        }
        let groups: Vec<GroupDraft> = build_author_groups(&rows)
            .into_iter()
            .map(group_draft)
            .collect();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Ok(mut state) = self.inner.author_archive.lock() {
            *state = AuthorArchiveState {
                groups: groups.clone(),
                auto_suffix: true,
                ..AuthorArchiveState::default()
            };
        }
        ui.set_author_archive_step(0);
        ui.set_author_archive_status(SharedString::from(if from_header {
            crate::tr!("已选中当前搜索结果中的 {} 部漫画", rows.len())
        } else {
            crate::tr!("已选中 {} 部漫画", rows.len())
        }));
        ui.set_author_archive_auto_suffix(true);
        ui.set_author_archive_org_layer(false);
        ui.set_author_archive_run_id(-1);
        ui.set_show_author_archive(true);
        self.push_author_groups(&ui);
        ui.set_author_archive_previews(ModelRc::default());
    }

    fn push_author_groups(&self, ui: &AppWindow) {
        let groups = self
            .inner
            .author_archive
            .lock()
            .map(|state| state.groups.clone())
            .unwrap_or_default();
        let rows: Vec<crate::AuthorArchiveGroupRow> = groups
            .iter()
            .map(|group| crate::AuthorArchiveGroupRow {
                key: group.key.clone().into(),
                author: group.author.clone().into(),
                organization: group.organization.clone().into(),
                source: source_label(group.source).into(),
                count: group.comic_ids.len() as i32,
                ambiguous: group.ambiguous,
                target_selected: !group.target_path.trim().is_empty(),
                target_path: group.target_path.clone().into(),
            })
            .collect();
        ui.set_author_archive_groups(ModelRc::new(VecModel::from(rows)));
    }

    pub(super) fn edit_author_group(
        self: &Rc<Self>,
        key: String,
        author: String,
        organization: String,
    ) {
        if let Ok(mut state) = self.inner.author_archive.lock()
            && let Some(group) = state.groups.iter_mut().find(|group| group.key == key)
        {
            group.author = author;
            group.organization = organization;
        }
        if let Some(ui) = self.ui.upgrade() {
            self.invalidate_author_preview(&ui);
            self.push_author_groups(&ui);
        }
    }

    /// 单方括号的“作为作者 / 作为组织”确认。
    pub(super) fn set_author_group_role(self: &Rc<Self>, key: String, as_author: bool) {
        if let Ok(mut state) = self.inner.author_archive.lock()
            && let Some(group) = state.groups.iter_mut().find(|group| group.key == key)
        {
            if as_author {
                group.organization.clear();
            } else {
                group.organization = group.author.clone();
                group.author.clear();
            }
            group.ambiguous = false;
        }
        if let Some(ui) = self.ui.upgrade() {
            self.invalidate_author_preview(&ui);
            self.push_author_groups(&ui);
        }
    }

    pub(super) fn edit_author_target(self: &Rc<Self>, key: String, path: String) {
        if let Ok(mut state) = self.inner.author_archive.lock()
            && let Some(group) = state.groups.iter_mut().find(|group| group.key == key)
        {
            group.target_path = path.trim_matches('/').to_string();
        }
        if let Some(ui) = self.ui.upgrade() {
            self.invalidate_author_preview(&ui);
            self.push_author_groups(&ui);
        }
    }

    /// 用系统目录选择器选一个库内目录；选择后仍以相对路径显示，用户可继续编辑。
    pub(super) fn choose_author_target(self: &Rc<Self>, key: String) {
        let Some(root) = self.inner.library.lock().ok().and_then(|slot| {
            slot.as_ref()
                .map(|library| PathBuf::from(&library.root_path))
        }) else {
            return;
        };
        let Some(folder) = rfd::FileDialog::new()
            .set_title(crate::tr!("选择作者目录"))
            .set_directory(&root)
            .pick_folder()
        else {
            return;
        };
        let Ok(relative) = folder.strip_prefix(&root) else {
            if let Some(ui) = self.ui.upgrade() {
                ui.set_author_archive_status(SharedString::from(crate::tr!(
                    "目标目录必须在当前书库内"
                )));
            }
            return;
        };
        self.edit_author_target(key, relative.to_string_lossy().to_string());
    }

    pub(super) fn set_author_auto_suffix(self: &Rc<Self>, enabled: bool) {
        if let Ok(mut state) = self.inner.author_archive.lock() {
            state.auto_suffix = enabled;
        }
        if let Some(ui) = self.ui.upgrade() {
            self.invalidate_author_preview(&ui);
            ui.set_author_archive_auto_suffix(enabled);
        }
    }

    pub(super) fn set_author_org_layer(self: &Rc<Self>, enabled: bool) {
        if let Ok(mut state) = self.inner.author_archive.lock() {
            state.org_layer = enabled;
        }
        if let Some(ui) = self.ui.upgrade() {
            self.invalidate_author_preview(&ui);
            ui.set_author_archive_org_layer(enabled);
        }
    }

    pub(super) fn preview_author_archive(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let targets = match self.author_targets() {
            Ok(targets) => targets,
            Err(message) => {
                ui.set_author_archive_status(SharedString::from(message));
                return;
            }
        };
        let policy = if ui.get_author_archive_auto_suffix() {
            ConflictPolicy::AutoSuffix
        } else {
            ConflictPolicy::Skip
        };
        ui.set_author_archive_status(SharedString::from(crate::tr!("正在生成预览…")));
        if let Ok(mut state) = self.inner.author_archive.lock() {
            state.targets = targets.clone();
        }
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let preview = store.organize_author_preview(&targets, policy);
            let payload = preview.map(|rows| {
                let model: Vec<crate::AuthorPreviewRow> = rows.iter().map(preview_row).collect();
                (rows, model)
            });
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match payload {
                    Ok((rows, model)) => {
                        let actionable = rows
                            .iter()
                            .filter(|row| {
                                matches!(
                                    row.status,
                                    RenameStatus::WillRename | RenameStatus::ManualChange
                                )
                            })
                            .count();
                        ui.set_author_archive_previews(ModelRc::new(VecModel::from(model)));
                        ui.set_author_archive_step(1);
                        ui.set_author_archive_status(SharedString::from(crate::tr!(
                            "预览：可归集 {} 部，可返回修改目标目录",
                            actionable
                        )));
                    }
                    Err(error) => ui.set_author_archive_status(SharedString::from(crate::tr!(
                        "预览失败：{}",
                        error
                    ))),
                }
            });
        });
    }

    pub(super) fn apply_author_archive(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let targets = match self.author_targets() {
            Ok(targets) => targets,
            Err(message) => {
                ui.set_author_archive_status(SharedString::from(message));
                return;
            }
        };
        let policy = if ui.get_author_archive_auto_suffix() {
            ConflictPolicy::AutoSuffix
        } else {
            ConflictPolicy::Skip
        };
        ui.set_author_archive_status(SharedString::from(crate::tr!("正在归集…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let now = util::now_unix();
            let outcome = store
                .organize_author_preview(&targets, policy)
                .and_then(|rows| store.organize_author_apply(&rows, now))
                .map(|summary| (summary.run_id, rename_summary_text(&summary)));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok((run_id, text)) => {
                        if let Ok(mut state) = inner.author_archive.lock() {
                            state.run_id = run_id;
                        }
                        ui.set_author_archive_run_id(run_id.unwrap_or(-1) as i32);
                        ui.set_author_archive_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                    }
                    Err(error) => ui.set_author_archive_status(SharedString::from(crate::tr!(
                        "归集失败：{}",
                        error
                    ))),
                }
            });
        });
    }

    pub(super) fn undo_author_archive(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let run_id = ui.get_author_archive_run_id() as i64;
        if run_id < 0 {
            return;
        }
        ui.set_author_archive_status(SharedString::from(crate::tr!("正在撤销…")));
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let outcome = store
                .organize_undo(run_id, util::now_unix())
                .map(|summary| undo_summary_text(&summary));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                match outcome {
                    Ok(text) => {
                        ui.set_author_archive_run_id(-1);
                        ui.set_author_archive_status(SharedString::from(text));
                        refresh_all_async(Arc::clone(&inner), weak.clone());
                    }
                    Err(error) => ui.set_author_archive_status(SharedString::from(crate::tr!(
                        "撤销失败：{}",
                        error
                    ))),
                }
            });
        });
    }

    pub(super) fn close_author_archive(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_author_archive(false);
        }
    }

    fn invalidate_author_preview(&self, ui: &AppWindow) {
        if let Ok(mut state) = self.inner.author_archive.lock() {
            state.previews.clear();
            state.run_id = None;
        }
        ui.set_author_archive_step(0);
        ui.set_author_archive_previews(ModelRc::default());
        ui.set_author_archive_run_id(-1);
    }

    fn author_targets(&self) -> Result<Vec<AuthorArchiveTarget>, String> {
        let state = self
            .inner
            .author_archive
            .lock()
            .map_err(|_| crate::tr!("归集状态锁定失败"))?;
        let mut targets = Vec::new();
        for group in &state.groups {
            if group.ambiguous {
                return Err(crate::tr!("请先确认「{}」是作者还是组织", group.author));
            }
            if group.author.trim().is_empty() {
                return Err(crate::tr!("作者名不能为空"));
            }
            let target = group.target_path.trim().trim_matches('/');
            if target.is_empty() {
                return Err(crate::tr!("请为「{}」选择或填写目标目录", group.author));
            }
            let target = if state.org_layer && !group.organization.trim().is_empty() {
                format!("{target}/{}", sanitize_name(&group.organization))
            } else {
                target.to_string()
            };
            for id in &group.comic_ids {
                targets.push(AuthorArchiveTarget {
                    comic_id: *id,
                    target_dir: target.clone(),
                });
            }
        }
        Ok(targets)
    }
}

fn group_draft(group: AuthorGroup) -> GroupDraft {
    let target_path = if !group.author.is_empty() {
        sanitize_name(&group.author)
    } else if !group.organization.is_empty() {
        sanitize_name(&group.organization)
    } else {
        String::new()
    };
    GroupDraft {
        key: group.key,
        author: group.author,
        organization: group.organization,
        source: group.source,
        ambiguous: group.ambiguous,
        comic_ids: group.comic_ids,
        target_path,
    }
}

fn source_label(source: CreatorSource) -> String {
    match source {
        CreatorSource::ComicInfo => crate::tr!("ComicInfo"),
        CreatorSource::Filename => crate::tr!("文件名"),
        CreatorSource::Manual => crate::tr!("手动"),
    }
}

fn preview_row(row: &RenameRow) -> crate::AuthorPreviewRow {
    let status = match row.status {
        RenameStatus::WillRename | RenameStatus::ManualChange => crate::tr!("将移动"),
        RenameStatus::Unchanged => crate::tr!("无需移动"),
        RenameStatus::Conflict => crate::tr!("冲突"),
        RenameStatus::Missing => crate::tr!("源文件缺失"),
        RenameStatus::NoMetadata => crate::tr!("目标无效"),
    };
    crate::AuthorPreviewRow {
        id: row.comic_id as i32,
        current_name: row.current_name.clone().into(),
        target_path: row.target_path.clone().into(),
        status: status.into(),
        detail: row.detail.clone().into(),
    }
}

fn rename_summary_text(summary: &RenameSummary) -> String {
    crate::tr!(
        "已归集 {} 部 · 跳过 {} · 失败 {}",
        summary.renamed,
        summary.skipped,
        summary.failed
    )
}

fn undo_summary_text(summary: &UndoSummary) -> String {
    crate::tr!("已撤销 {} 部 · 失败 {}", summary.restored, summary.failed)
}

/// Slint 回调接线（由 `App::wire` 调用）。
pub(super) fn wire_author_archive(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_open_author_archive(move |comic_id| {
        this.open_author_archive((comic_id >= 0).then_some(comic_id as i64));
    });

    let this = Rc::clone(app);
    ui.on_open_author_archive_all(move || this.open_author_archive_all());

    let this = Rc::clone(app);
    ui.on_edit_author_group(move |key, author, organization| {
        this.edit_author_group(
            key.to_string(),
            author.to_string(),
            organization.to_string(),
        );
    });

    let this = Rc::clone(app);
    ui.on_set_author_group_role(move |key, as_author| {
        this.set_author_group_role(key.to_string(), as_author);
    });

    let this = Rc::clone(app);
    ui.on_edit_author_target(move |key, path| {
        this.edit_author_target(key.to_string(), path.to_string());
    });

    let this = Rc::clone(app);
    ui.on_choose_author_target(move |key| this.choose_author_target(key.to_string()));

    let this = Rc::clone(app);
    ui.on_set_author_auto_suffix(move |enabled| this.set_author_auto_suffix(enabled));

    let this = Rc::clone(app);
    ui.on_set_author_org_layer(move |enabled| this.set_author_org_layer(enabled));

    let this = Rc::clone(app);
    ui.on_preview_author_archive(move || this.preview_author_archive());

    let this = Rc::clone(app);
    ui.on_apply_author_archive(move || this.apply_author_archive());

    let this = Rc::clone(app);
    ui.on_undo_author_archive(move || this.undo_author_archive());

    let this = Rc::clone(app);
    ui.on_close_author_archive(move || this.close_author_archive());
}
