//! Comic Vine 三步向导（LIB-24）：配置 Key → 选卷 → 匹配期号并应用。
//!
//! 数据来源：`comic_library_core::comicvine`（搜索 / 期号 / 封面下载）与 `LibraryStore`
//! （读目标漫画、写元数据 / 自定义封面）；消费方：`ui/comicvine-dialogs.slint`。
//!
//! 网络全部走注入的 [`ComicVineTransport`]（生产 = 系统 `curl`，集成测试 = mock）；
//! 节流（1200 ms）、退避重试与 420/429 暂停都在 core 的客户端里，配置见 `docs/05` LIB-24。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_library_core::comicvine::{ComicVineClient, IssueHit, VolumeHit};

use super::refresh::*;
use super::status::*;
use super::*;
use crate::library::comicvine_view as view;

/// 向导第一步：配置 API Key（传给 Slint 的 `comicvine-step` 字符串，不用下标魔数）。
pub(super) const STEP_KEY: &str = "key";
/// 第二步：选择卷。
pub(super) const STEP_VOLUME: &str = "volume";
/// 第三步：匹配期号并应用。
pub(super) const STEP_ISSUES: &str = "issues";

/// 一本目标漫画的展示信息（匹配表的一行）。
#[derive(Clone)]
pub(crate) struct ComicVineTarget {
    pub id: i64,
    pub title: String,
    pub series: String,
    pub number: String,
}

/// 一次向导的会话状态（打开对话框时重建）。
#[derive(Default)]
pub(super) struct ComicVineState {
    pub targets: Vec<ComicVineTarget>,
    pub keyword: String,
    pub volumes: Vec<VolumeHit>,
    pub volume: Option<VolumeHit>,
    pub issues: Vec<IssueHit>,
    /// 每本目标漫画选中的期号下标；`-1` = 不写入（与 `ui/*.slint` 的约定）。
    pub matches: Vec<i32>,
    pub overwrite: bool,
    pub download_cover: bool,
}

/// 按 `number` 精确匹配期号，缺号时按顺序回退；返回每本目标选中的期号下标（`-1` = 未匹配）。
///
/// 纯逻辑（单测覆盖）：先整表精确匹配（`1` 与 `001` 视为同一期），剩下没命中的
/// 按库中顺序依次对齐到下一个没用过的期号——与 `docs/05` LIB-24 的「按序自动匹配」一致。
pub(super) fn auto_match_issues(issues: &[IssueHit], numbers: &[String]) -> Vec<i32> {
    let mut used = vec![false; issues.len()];
    let mut matched: Vec<i32> = Vec::with_capacity(numbers.len());
    for number in numbers {
        let key = normalize_number(number);
        let mut pick = -1;
        if !key.is_empty() {
            for (index, issue) in issues.iter().enumerate() {
                if !used[index] && normalize_number(&issue.issue_number) == key {
                    used[index] = true;
                    pick = index as i32;
                    break;
                }
            }
        }
        matched.push(pick);
    }
    let mut cursor = 0_usize;
    for slot in matched.iter_mut() {
        if *slot >= 0 {
            continue;
        }
        while cursor < issues.len() && used[cursor] {
            cursor += 1;
        }
        if cursor < issues.len() {
            used[cursor] = true;
            *slot = cursor as i32;
            cursor += 1;
        }
    }
    matched
}

/// 期号归一化：去空白、去 `#`、纯数字去前导零（`001` = `1`）。
fn normalize_number(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches('#').trim();
    if trimmed.chars().all(|ch| ch.is_ascii_digit()) && !trimmed.is_empty() {
        let stripped = trimmed.trim_start_matches('0');
        if stripped.is_empty() {
            "0".to_string()
        } else {
            stripped.to_string()
        }
    } else {
        trimmed.to_string()
    }
}

impl App {
    /// 网络功能开关（设置面板）：落盘 + 同步界面（关掉后右键不再出现 Comic Vine 入口）。
    pub(super) fn set_network_enabled(self: &Rc<Self>, enabled: bool) {
        if let Err(error) = self.settings.borrow_mut().set(
            crate::settings::SettingKey::NetworkEnabled,
            crate::settings::SettingValue::Flag(enabled),
        ) {
            if let Some(ui) = self.ui.upgrade() {
                ui.set_network_enabled(!enabled);
            }
            self.comicvine_fail(crate::tr!("保存设置失败：{}", error));
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_network_enabled(enabled);
        }
    }

    /// 按当前设置里的 API Key 取客户端；同一 Key 复用同一个实例（节流跨请求生效），
    /// Key 在向导第一步被改过时自动换新。
    fn comicvine_client(&self) -> Arc<ComicVineClient> {
        let key = self.comic_vine_api_key();
        let mut cache = self.comicvine_client.borrow_mut();
        if let Some((cached_key, client)) = cache.as_ref()
            && cached_key == &key
        {
            return Arc::clone(client);
        }
        let client = Arc::new(ComicVineClient::new(
            Box::new(Arc::clone(&self.comicvine_transport)),
            key.clone(),
        ));
        *cache = Some((key, Arc::clone(&client)));
        client
    }

    /// 右键「从 Comic Vine 获取…」：目标 = 当前选中集合（右键那部不在集合里就只处理它）。
    pub(super) fn open_comicvine(self: &Rc<Self>, comic_id: i64) {
        // 关闭网络功能后连向导都不打开（菜单项此时也不显示，这里再兜底一次）
        if !self.settings.borrow().value().network_enabled {
            toast_async(
                &self.ui,
                crate::tr!("网络功能已在设置里关闭（设置 → 启用网络功能）").to_string(),
            );
            return;
        }
        let Some(store) = self.inner.store() else {
            return;
        };
        let mut targets = Vec::new();
        for id in self.organize_targets_for(comic_id) {
            if let Ok(Some(row)) = store.comic_row(id) {
                targets.push(ComicVineTarget {
                    id: row.id,
                    title: super::rows::display_title(&row),
                    series: row.series,
                    number: row.number,
                });
            }
        }
        if targets.is_empty() {
            return;
        }
        let keyword = if targets[0].series.trim().is_empty() {
            targets[0].title.clone()
        } else {
            targets[0].series.clone()
        };
        let key = self.comic_vine_api_key();
        {
            let Ok(mut state) = self.inner.comicvine.lock() else {
                return;
            };
            *state = ComicVineState {
                targets,
                keyword: keyword.clone(),
                download_cover: true,
                ..ComicVineState::default()
            };
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_comicvine_key_text(SharedString::from(key.clone()));
        ui.set_comicvine_keyword(SharedString::from(keyword.clone()));
        ui.set_comicvine_overwrite(false);
        ui.set_comicvine_download_cover(true);
        ui.set_comicvine_status(SharedString::default());
        ui.set_comicvine_picker(false);
        ui.set_comicvine_matches(ModelRc::default());
        ui.set_comicvine_volumes(ModelRc::default());
        ui.set_comicvine_issues(ModelRc::default());
        ui.set_show_comicvine(true);
        if key.trim().is_empty() {
            ui.set_comicvine_step(SharedString::from(STEP_KEY));
            return;
        }
        ui.set_comicvine_step(SharedString::from(STEP_VOLUME));
        self.comicvine_search(keyword);
    }

    /// 第一步：保存 API Key（写设置文件），随后立刻用预填关键词做一次连通性测试。
    pub(super) fn comicvine_save_key(self: &Rc<Self>, key: String) {
        let trimmed = key.trim().to_string();
        if trimmed.is_empty() {
            self.comicvine_fail(crate::tr!("请输入 Comic Vine API Key").to_string());
            return;
        }
        // 先写 Keychain（LIB-24 的「仍待补」项：不明文落盘）；Keychain 不可用时回退到设置文件
        match self.comicvine_key_store.save(&trimmed) {
            Ok(()) => {
                if let Err(error) = self.settings.borrow_mut().set(
                    crate::settings::SettingKey::ComicVineApiKey,
                    crate::settings::SettingValue::Text(String::new()),
                ) {
                    tracing::warn!(%error, "清除设置文件里的明文 API Key 失败");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "Keychain 写入失败，API Key 回退到设置文件");
                if let Err(save_error) = self.settings.borrow_mut().set(
                    crate::settings::SettingKey::ComicVineApiKey,
                    crate::settings::SettingValue::Text(trimmed.clone()),
                ) {
                    self.comicvine_fail(crate::tr!("保存 API Key 失败：{}", save_error));
                    return;
                }
            }
        }
        if let Ok(mut slot) = self.inner.comicvine_api_key.lock() {
            *slot = trimmed;
        }
        let keyword = self
            .inner
            .comicvine
            .lock()
            .map(|state| state.keyword.clone())
            .unwrap_or_default();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_comicvine_step(SharedString::from(STEP_VOLUME));
        }
        self.comicvine_search(keyword);
    }

    /// 搜索卷（第一步的连通性测试也走它）。
    pub(super) fn comicvine_search(self: &Rc<Self>, keyword: String) {
        let keyword = keyword.trim().to_string();
        if keyword.is_empty() {
            self.comicvine_fail(crate::tr!("请输入系列关键词").to_string());
            return;
        }
        self.set_comicvine_busy(true);
        self.comicvine_status(crate::tr!("正在搜索卷…").to_string());
        if let Some(ui) = self.ui.upgrade() {
            ui.set_comicvine_keyword(SharedString::from(keyword.clone()));
            ui.set_comicvine_volumes(ModelRc::default());
        }
        let client = self.comicvine_client();
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let result = client.search_volumes(&keyword);
            let rate_limited = client.was_rate_limited();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                ui.set_comicvine_busy(false);
                match result {
                    Ok(volumes) if volumes.is_empty() => {
                        ui.set_comicvine_status(SharedString::from(crate::tr!(
                            "没有匹配的卷：换个关键词，或直接输入 Volume ID"
                        )));
                    }
                    Ok(volumes) => {
                        if let Ok(mut state) = inner.comicvine.lock() {
                            state.keyword = keyword;
                            state.volumes = volumes;
                            state.volume = None;
                            state.issues.clear();
                            state.matches.clear();
                        }
                        let rows = inner
                            .comicvine
                            .lock()
                            .map(|state| view::volume_rows(&state.volumes))
                            .unwrap_or_default();
                        ui.set_comicvine_volumes(ModelRc::new(VecModel::from(rows)));
                        ui.set_comicvine_status(SharedString::from(if rate_limited {
                            crate::tr!("Comic Vine 限流，已暂停后重试；结果可能不完整")
                        } else {
                            crate::tr!("选一卷，然后进入期号匹配")
                        }));
                    }
                    Err(error) => {
                        ui.set_comicvine_status(SharedString::from(crate::tr!(
                            "搜索失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 第二步：选定一卷 → 拉取期号 → 自动匹配（进入第三步）。
    pub(super) fn comicvine_pick_volume(self: &Rc<Self>, index: i32) {
        let volume = self
            .inner
            .comicvine
            .lock()
            .ok()
            .and_then(|state| state.volumes.get(index.max(0) as usize).cloned());
        let Some(volume) = volume else {
            return;
        };
        self.set_comicvine_busy(true);
        self.comicvine_status(crate::tr!("正在读取期号…").to_string());
        let client = self.comicvine_client();
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let result = client.list_issues(volume.id);
            let rate_limited = client.was_rate_limited();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                ui.set_comicvine_busy(false);
                match result {
                    Ok(issues) if issues.is_empty() => {
                        ui.set_comicvine_status(SharedString::from(crate::tr!(
                            "这一卷没有期号数据，换一卷试试"
                        )));
                    }
                    Ok(issues) => {
                        if let Ok(mut state) = inner.comicvine.lock() {
                            let numbers: Vec<String> =
                                state.targets.iter().map(|t| t.number.clone()).collect();
                            state.matches = auto_match_issues(&issues, &numbers);
                            state.issues = issues;
                            state.volume = Some(volume);
                        }
                        ui.set_comicvine_step(SharedString::from(STEP_ISSUES));
                        ui.set_comicvine_issues(ModelRc::new(VecModel::from(
                            inner
                                .comicvine
                                .lock()
                                .map(|state| view::issue_rows(&state.issues))
                                .unwrap_or_default(),
                        )));
                        push_comicvine_matches(&inner, &ui);
                        ui.set_comicvine_status(SharedString::from(if rate_limited {
                            crate::tr!("Comic Vine 限流，已暂停后重试；结果可能不完整")
                        } else {
                            crate::tr!("已按期号自动匹配：点「匹配」列可以改")
                        }));
                    }
                    Err(error) => {
                        ui.set_comicvine_status(SharedString::from(crate::tr!(
                            "读取期号失败：{}",
                            error
                        )));
                    }
                }
            });
        });
    }

    /// 第三步：回到选卷（保留关键词与结果）。
    pub(super) fn comicvine_back_to_volumes(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_comicvine_picker(false);
        ui.set_comicvine_step(SharedString::from(STEP_VOLUME));
        ui.set_comicvine_status(SharedString::default());
    }

    /// 第三步：重新自动匹配（用户手改过之后也能一键回到建议值）。
    pub(super) fn comicvine_auto_match(self: &Rc<Self>) {
        if let Ok(mut state) = self.inner.comicvine.lock() {
            let numbers: Vec<String> = state.targets.iter().map(|t| t.number.clone()).collect();
            state.matches = auto_match_issues(&state.issues, &numbers);
        }
        if let Some(ui) = self.ui.upgrade() {
            push_comicvine_matches(&self.inner, &ui);
            ui.set_comicvine_picker(false);
        }
    }

    /// 第三步：打开某一行的期号选择浮层。
    pub(super) fn comicvine_open_picker(self: &Rc<Self>, row: i32) {
        let rows = self
            .inner
            .comicvine
            .lock()
            .map(|state| state.targets.len())
            .unwrap_or(0);
        if row < 0 || row as usize >= rows {
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_comicvine_picker_row(row);
            ui.set_comicvine_picker(true);
        }
    }

    pub(super) fn comicvine_close_picker(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_comicvine_picker(false);
        }
    }

    /// 第三步：把某一行改成指定的期号（`-1` = 不写入）。
    pub(super) fn comicvine_choose_issue(self: &Rc<Self>, row: i32, issue_index: i32) {
        if let Ok(mut state) = self.inner.comicvine.lock() {
            if let Some(slot) = state.matches.get_mut(row.max(0) as usize) {
                *slot = issue_index;
            }
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_comicvine_picker(false);
            push_comicvine_matches(&self.inner, &ui);
        }
    }

    pub(super) fn comicvine_set_overwrite(self: &Rc<Self>, overwrite: bool) {
        if let Ok(mut state) = self.inner.comicvine.lock() {
            state.overwrite = overwrite;
        }
    }

    pub(super) fn comicvine_set_download_cover(self: &Rc<Self>, download: bool) {
        if let Ok(mut state) = self.inner.comicvine.lock() {
            state.download_cover = download;
        }
    }

    /// 第三步：应用（后台串行执行；每本一次进度回投，N 通常很小）。
    pub(super) fn comicvine_apply(self: &Rc<Self>) {
        let Some(store) = self.inner.store() else {
            return;
        };
        let Some(plan) = comicvine_plan(&self.inner) else {
            self.comicvine_fail(crate::tr!("还没有匹配到任何期号").to_string());
            return;
        };
        self.set_comicvine_busy(true);
        self.comicvine_status(crate::tr!("正在写入…").to_string());
        let client = self.comicvine_client();
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        std::thread::spawn(move || {
            let summary = apply_comicvine_plan(&store, &client, &plan);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                ui.set_comicvine_busy(false);
                ui.set_comicvine_status(SharedString::from(view::apply_summary(
                    summary.applied,
                    summary.fields,
                    summary.covers,
                    summary.failed,
                )));
                toast_async(
                    &weak,
                    view::apply_summary(
                        summary.applied,
                        summary.fields,
                        summary.covers,
                        summary.failed,
                    ),
                );
                refresh_all_async(Arc::clone(&inner), weak.clone());
            });
        });
    }

    pub(super) fn close_comicvine(self: &Rc<Self>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_comicvine_picker(false);
            ui.set_show_comicvine(false);
        }
    }

    /// 失败提示：状态条 + 保持对话框可用。
    fn comicvine_fail(self: &Rc<Self>, message: String) {
        self.set_comicvine_busy(false);
        self.comicvine_status(message);
    }

    fn set_comicvine_busy(self: &Rc<Self>, busy: bool) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_comicvine_busy(busy);
        }
    }

    fn comicvine_status(self: &Rc<Self>, message: String) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_comicvine_status(SharedString::from(message));
        }
    }
}

/// 应用计划：卷 + 每本目标的期号（已在打开对话框时快照，后台线程只读它）。
struct ComicVinePlan {
    volume: VolumeHit,
    targets: Vec<ComicVineTarget>,
    issues: Vec<IssueHit>,
    matches: Vec<i32>,
    overwrite: bool,
    download_cover: bool,
}

fn comicvine_plan(inner: &Arc<Inner>) -> Option<ComicVinePlan> {
    let state = inner.comicvine.lock().ok()?;
    let volume = state.volume.clone()?;
    if !state.matches.iter().any(|index| *index >= 0) {
        return None;
    }
    Some(ComicVinePlan {
        volume,
        targets: state.targets.clone(),
        issues: state.issues.clone(),
        matches: state.matches.clone(),
        overwrite: state.overwrite,
        download_cover: state.download_cover,
    })
}

/// 应用结果的计数（`fields` = 写入的元数据字段总数）。
#[derive(Default)]
struct ApplySummary {
    applied: u32,
    fields: u32,
    covers: u32,
    failed: u32,
}

fn apply_comicvine_plan(
    store: &LibraryStore,
    client: &ComicVineClient,
    plan: &ComicVinePlan,
) -> ApplySummary {
    let mut summary = ApplySummary::default();
    let now = util::now_unix();
    for (index, target) in plan.targets.iter().enumerate() {
        let Some(issue) = plan
            .matches
            .get(index)
            .and_then(|slot| usize::try_from(*slot).ok())
            .and_then(|slot| plan.issues.get(slot))
        else {
            continue;
        };
        match store.apply_comicvine_issue(target.id, &plan.volume, issue, plan.overwrite, now) {
            Ok(written) => {
                summary.applied += 1;
                summary.fields += written;
            }
            Err(error) => {
                summary.failed += 1;
                tracing::warn!(comic_id = target.id, %error, "写入 Comic Vine 元数据失败");
                continue;
            }
        }
        if plan.download_cover && !issue.cover_url.trim().is_empty() {
            match client
                .fetch_cover(&issue.cover_url)
                .and_then(|bytes| store.set_custom_cover(target.id, &bytes))
            {
                Ok(()) => summary.covers += 1,
                Err(error) => {
                    tracing::warn!(comic_id = target.id, %error, "Comic Vine 封面写入失败");
                }
            }
        }
    }
    summary
}

fn push_comicvine_matches(inner: &Arc<Inner>, ui: &AppWindow) {
    let rows = inner
        .comicvine
        .lock()
        .map(|state| view::match_rows(&state.targets, &state.issues, &state.matches))
        .unwrap_or_default();
    ui.set_comicvine_matches(ModelRc::new(VecModel::from(rows)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(id: i64, number: &str) -> IssueHit {
        IssueHit {
            id,
            issue_number: number.to_string(),
            ..IssueHit::default()
        }
    }

    #[test]
    fn auto_match_prefers_exact_number_then_sequential_fallback() {
        let issues = vec![issue(1, "1"), issue(2, "2"), issue(3, "3"), issue(4, "4")];
        // 第 1 本精确命中 #2；第 2 本没有 number（回退到还没用过的 #1，即下标 0）
        let numbers = vec!["2".to_string(), String::new()];
        assert_eq!(auto_match_issues(&issues, &numbers), vec![1, 0]);
    }

    #[test]
    fn auto_match_treats_leading_zeros_and_hashes_as_equal() {
        let issues = vec![issue(1, "001"), issue(2, "002")];
        let numbers = vec!["#1".to_string(), "2".to_string()];
        assert_eq!(auto_match_issues(&issues, &numbers), vec![0, 1]);
    }

    #[test]
    fn auto_match_returns_unmatched_when_issues_run_out() {
        let issues = vec![issue(1, "1")];
        let numbers = vec!["1".to_string(), "2".to_string()];
        assert_eq!(auto_match_issues(&issues, &numbers), vec![0, -1]);
    }
}
