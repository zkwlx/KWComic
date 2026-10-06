//! Comic Vine 抓取（见 `docs/05` LIB-24）。
//!
//! 数据来源：Comic Vine JSON API（`/volumes/`、`/issues/`）。
//! 被谁消费：书库应用的 Comic Vine 三步向导；测试全部走 mock 传输（不发真网络请求）。
//!
//! 传输层刻意抽成 [`ComicVineTransport`]：真实实现走系统 `curl`（不新增 Rust TLS 依赖），
//! 单测用录制好的 fixture 断言节流 / 退避 / 420 暂停与字段映射。

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::error::LibraryError;

/// 传输响应（状态码 + 原始字节；JSON 与封面图共用同一条通道）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// HTTP 传输抽象。
pub trait ComicVineTransport: Send + Sync {
    fn get(&self, url: &str) -> Result<TransportResponse, LibraryError>;
}

/// 共享传输：`Arc<T>` 也是传输，便于每次请求按当前 API Key 现建客户端（`Box<Arc<dyn …>>`）。
impl<T: ComicVineTransport + ?Sized> ComicVineTransport for std::sync::Arc<T> {
    fn get(&self, url: &str) -> Result<TransportResponse, LibraryError> {
        (**self).get(url)
    }
}

/// 睡眠抽象：测试里记录请求的等待时长而不是真的睡。
pub trait Sleep: Send + Sync {
    fn sleep(&self, duration: Duration);
}

/// 真实睡眠。
#[derive(Debug, Default)]
pub struct RealSleep;

impl Sleep for RealSleep {
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// 节流与退避策略（docs/05 LIB-24：节流 1200 ms、重试 3 次指数退避、420/429 暂停 60 s）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComicVinePolicy {
    pub throttle: Duration,
    pub retries: u32,
    pub backoff: [Duration; 3],
    pub limit_pause: Duration,
}

impl Default for ComicVinePolicy {
    fn default() -> Self {
        Self {
            throttle: Duration::from_millis(1200),
            retries: 3,
            backoff: [
                Duration::from_secs(1),
                Duration::from_secs(4),
                Duration::from_secs(12),
            ],
            limit_pause: Duration::from_secs(60),
        }
    }
}

/// 卷搜索结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VolumeHit {
    pub id: i64,
    pub name: String,
    pub start_year: Option<i64>,
    pub publisher: String,
    pub count_of_issues: Option<i64>,
    pub description: String,
    pub cover_url: String,
}

/// 期号搜索结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssueHit {
    pub id: i64,
    pub issue_number: String,
    pub title: String,
    pub cover_date: String,
    pub store_date: String,
    pub description: String,
    pub writers: Vec<String>,
    pub pencillers: Vec<String>,
    pub characters: Vec<String>,
    pub teams: Vec<String>,
    pub locations: Vec<String>,
    pub story_arcs: Vec<String>,
    pub cover_url: String,
}

impl IssueHit {
    /// 发行年份（优先 store_date，其次 cover_date）。
    pub fn year(&self) -> Option<i64> {
        for raw in [&self.store_date, &self.cover_date] {
            if let Some(year) = raw.get(0..4).and_then(|head| head.parse::<i64>().ok()) {
                return Some(year);
            }
        }
        None
    }
}

/// Comic Vine 客户端：节流 + 重试 + 限流暂停。
pub struct ComicVineClient {
    transport: Box<dyn ComicVineTransport>,
    sleeper: Box<dyn Sleep>,
    api_key: String,
    policy: ComicVinePolicy,
    last_request: Mutex<Option<Instant>>,
    /// 最近一次因 420/429 暂停（供 UI 提示）。
    rate_limited: Mutex<bool>,
}

impl ComicVineClient {
    pub fn new(transport: Box<dyn ComicVineTransport>, api_key: impl Into<String>) -> Self {
        Self::with_policy(
            transport,
            api_key,
            ComicVinePolicy::default(),
            Box::new(RealSleep),
        )
    }

    pub fn with_policy(
        transport: Box<dyn ComicVineTransport>,
        api_key: impl Into<String>,
        policy: ComicVinePolicy,
        sleeper: Box<dyn Sleep>,
    ) -> Self {
        Self {
            transport,
            sleeper,
            api_key: api_key.into(),
            policy,
            last_request: Mutex::new(None),
            rate_limited: Mutex::new(false),
        }
    }

    pub fn api_key_is_empty(&self) -> bool {
        self.api_key.trim().is_empty()
    }

    pub fn was_rate_limited(&self) -> bool {
        self.rate_limited.lock().map(|flag| *flag).unwrap_or(false)
    }

    /// 搜索卷（`filter=name:<query>`）。
    pub fn search_volumes(&self, query: &str) -> Result<Vec<VolumeHit>, LibraryError> {
        if self.api_key_is_empty() {
            return Err(LibraryError::Invalid(
                "未配置 Comic Vine API Key（设置 → Comic Vine）".to_string(),
            ));
        }
        let filter = format!("name:{}", query.trim());
        let path = format!(
            "/volumes/?filter={}&limit=10&field_list=id,name,start_year,publisher,count_of_issues,description,image",
            urlencode(&filter)
        );
        let json = self.get_json(&path)?;
        let results: Vec<VolumeResource> = parse_results(&json)?;
        Ok(results
            .into_iter()
            .map(|resource| VolumeHit {
                id: resource.id,
                name: resource.name.unwrap_or_default(),
                start_year: resource.start_year,
                publisher: resource
                    .publisher
                    .and_then(|publisher| publisher.name)
                    .unwrap_or_default(),
                count_of_issues: resource.count_of_issues,
                description: resource.description.unwrap_or_default(),
                cover_url: resource
                    .image
                    .and_then(|image| image.medium_url.or(image.small_url))
                    .unwrap_or_default(),
            })
            .collect())
    }

    /// 列出某卷的期号（`filter=volume:<id>`）。
    pub fn list_issues(&self, volume_id: i64) -> Result<Vec<IssueHit>, LibraryError> {
        if self.api_key_is_empty() {
            return Err(LibraryError::Invalid(
                "未配置 Comic Vine API Key（设置 → Comic Vine）".to_string(),
            ));
        }
        let path = format!(
            "/issues/?filter=volume:{volume_id}&limit=100&field_list=id,issue_number,name,cover_date,store_date,description,person_credits,character_credits,team_credits,location_credits,story_arc_credits,image"
        );
        let json = self.get_json(&path)?;
        let results: Vec<IssueResource> = parse_results(&json)?;
        Ok(results
            .into_iter()
            .map(|resource| IssueHit {
                id: resource.id,
                issue_number: resource.issue_number.unwrap_or_default(),
                title: resource.name.unwrap_or_default(),
                cover_date: resource.cover_date.unwrap_or_default(),
                store_date: resource.store_date.unwrap_or_default(),
                description: resource.description.unwrap_or_default(),
                writers: credits(&resource.person_credits, "writer"),
                pencillers: credits(&resource.person_credits, "penciller"),
                characters: names(&resource.character_credits),
                teams: names(&resource.team_credits),
                locations: names(&resource.location_credits),
                story_arcs: names(&resource.story_arc_credits),
                cover_url: resource
                    .image
                    .and_then(|image| image.medium_url.or(image.small_url))
                    .unwrap_or_default(),
            })
            .collect())
    }

    /// 下载封面图片字节（供 `set_custom_cover` 使用）。
    pub fn fetch_cover(&self, url: &str) -> Result<Vec<u8>, LibraryError> {
        if url.trim().is_empty() {
            return Err(LibraryError::Invalid("该期号没有封面图".to_string()));
        }
        self.throttle();
        let response = self.transport.get(url)?;
        if response.status != 200 {
            return Err(LibraryError::Invalid(format!(
                "封面下载失败（HTTP {}）",
                response.status
            )));
        }
        Ok(response.body)
    }

    /// 一次 GET：先节流，再按策略重试；420/429 暂停后重试一次。
    fn get_json(&self, path: &str) -> Result<serde_json::Value, LibraryError> {
        let mut attempt = 0_usize;
        let mut paused = false;
        loop {
            self.throttle();
            let url = format!(
                "{}{}{}api_key={}",
                API_BASE,
                path,
                separator(path),
                self.api_key
            );
            match self.transport.get(&url) {
                Ok(response) if response.status == 200 => {
                    let json: serde_json::Value =
                        serde_json::from_slice(&response.body).map_err(|err| {
                            LibraryError::Invalid(format!("响应不是合法 JSON: {err}"))
                        })?;
                    return Ok(json);
                }
                Ok(response) if response.status == 420 || response.status == 429 => {
                    if let Ok(mut flag) = self.rate_limited.lock() {
                        *flag = true;
                    }
                    if paused {
                        return Err(LibraryError::Invalid(format!(
                            "Comic Vine 限流（HTTP {}），请稍后再试",
                            response.status
                        )));
                    }
                    tracing::warn!(status = response.status, "Comic Vine 限流，暂停后重试");
                    self.sleeper.sleep(self.policy.limit_pause);
                    paused = true;
                    continue;
                }
                Ok(response) if response.status == 401 || response.status == 403 => {
                    return Err(LibraryError::Invalid(
                        "API Key 无效或权限不足，请重新输入".to_string(),
                    ));
                }
                Ok(response) => {
                    if attempt >= self.policy.retries as usize {
                        return Err(LibraryError::Invalid(format!(
                            "Comic Vine 返回 HTTP {}",
                            response.status
                        )));
                    }
                    self.sleeper.sleep(self.backoff_for(attempt));
                    attempt += 1;
                }
                Err(err) => {
                    if attempt >= self.policy.retries as usize {
                        return Err(LibraryError::Invalid(format!(
                            "网络不可用或请求失败：{err}"
                        )));
                    }
                    self.sleeper.sleep(self.backoff_for(attempt));
                    attempt += 1;
                }
            }
        }
    }

    fn backoff_for(&self, attempt: usize) -> Duration {
        let index = attempt.min(self.policy.backoff.len().saturating_sub(1));
        self.policy
            .backoff
            .get(index)
            .copied()
            .unwrap_or(Duration::from_secs(1))
    }

    /// 官方限流：两次请求之间至少间隔 `throttle`。
    fn throttle(&self) {
        let Ok(mut last) = self.last_request.lock() else {
            return;
        };
        if let Some(previous) = *last {
            let elapsed = previous.elapsed();
            if elapsed < self.policy.throttle {
                self.sleeper.sleep(self.policy.throttle - elapsed);
            }
        }
        *last = Some(Instant::now());
    }
}

/// API 根地址（可被测试用的 mock 传输忽略）。
pub const API_BASE: &str = "https://comicvine.gamespot.com/api";

/// 系统 `curl` 传输：macOS 自带，避免为一次抓取引入 Rust TLS 依赖。
///
/// 注意：API Key 走 URL 查询参数（与官方 API 的用法一致，见 docs/05 LIB-24），
/// 不写入命令行参数里的敏感文件；如需完全离线/无外部进程，可替换为纯 Rust TLS 客户端。
#[derive(Debug, Default)]
pub struct CurlTransport;

impl ComicVineTransport for CurlTransport {
    fn get(&self, url: &str) -> Result<TransportResponse, LibraryError> {
        let output = std::process::Command::new("/usr/bin/curl")
            .args([
                "--silent",
                "--show-error",
                "--location",
                "--max-time",
                "20",
                "--write-out",
                "\n%{http_code}",
                url,
            ])
            .output()
            .map_err(|err| LibraryError::Invalid(format!("无法执行 curl: {err}")))?;
        if !output.status.success() && output.stdout.is_empty() {
            return Err(LibraryError::Invalid(format!(
                "请求失败：{}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        // 保留原始字节：同一传输既送 JSON 也送封面图（二进制）。
        let stdout = output.stdout;
        // 末行是 curl 写出的状态码
        let (body, status) = match stdout.iter().rposition(|byte| *byte == b'\n') {
            Some(index) => {
                let status = String::from_utf8_lossy(&stdout[index + 1..])
                    .trim()
                    .parse::<u16>()
                    .unwrap_or(0);
                (stdout[..index].to_vec(), status)
            }
            None => (stdout, 0),
        };
        Ok(TransportResponse { status, body })
    }
}

/// 把一期 Comic Vine 数据合并进库内元数据（LIB-24）。
///
/// `overwrite = false`（默认）时只填空字段；返回写入的字段数。
impl crate::store::LibraryStore {
    pub fn apply_comicvine_issue(
        &self,
        comic_id: i64,
        volume: &VolumeHit,
        issue: &IssueHit,
        overwrite: bool,
        now: i64,
    ) -> Result<u32, LibraryError> {
        use crate::metadata_edit::MetadataPatch;

        let detail = self.metadata_detail(comic_id)?;
        let mut patch = MetadataPatch::default();
        let mut written = 0_u32;
        let set_text = |target: &mut Option<String>, value: String, current: &str| {
            if value.trim().is_empty() {
                return;
            }
            if !overwrite && !current.trim().is_empty() {
                return;
            }
            *target = Some(value);
        };
        set_text(&mut patch.series, volume.name.clone(), &detail.series);
        set_text(
            &mut patch.number,
            issue.issue_number.clone(),
            &detail.number,
        );
        set_text(&mut patch.title, issue.title.clone(), &detail.title);
        set_text(
            &mut patch.summary,
            issue.description.clone(),
            &detail.summary,
        );
        set_text(&mut patch.writer, issue.writers.join(", "), &detail.writer);
        set_text(
            &mut patch.penciller,
            issue.pencillers.join(", "),
            &detail.penciller,
        );
        // docs/17 #7a：这些字段现在有本地列了，抓取结果不再丢弃
        set_text(
            &mut patch.characters,
            issue.characters.join(", "),
            &detail.characters,
        );
        set_text(&mut patch.teams, issue.teams.join(", "), &detail.teams);
        set_text(
            &mut patch.locations,
            issue.locations.join(", "),
            &detail.locations,
        );
        set_text(
            &mut patch.story_arc,
            issue.story_arcs.join(", "),
            &detail.story_arc,
        );
        patch.comic_vine_id = Some(issue.id);
        set_text(
            &mut patch.publisher,
            volume.publisher.clone(),
            &detail.publisher,
        );
        if let Some(year) = issue.year() {
            if overwrite || detail.year.is_none() {
                patch.year = Some(Some(year));
            }
        }
        for value in [
            patch.title.as_ref(),
            patch.series.as_ref(),
            patch.number.as_ref(),
            patch.publisher.as_ref(),
            patch.writer.as_ref(),
            patch.penciller.as_ref(),
            patch.summary.as_ref(),
            patch.characters.as_ref(),
            patch.teams.as_ref(),
            patch.locations.as_ref(),
            patch.story_arc.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            if !value.trim().is_empty() {
                written += 1;
            }
        }
        if patch.year.is_some() {
            written += 1;
        }
        if written == 0 {
            return Ok(0);
        }
        self.update_metadata(comic_id, &patch, None, now)?;
        tracing::info!(comic_id, written, overwrite, "已应用 Comic Vine 数据");
        Ok(written)
    }
}

fn separator(path: &str) -> &'static str {
    if path.contains('?') { "&" } else { "?" }
}

/// 极简百分号编码（关键词里常有空格与中文）。
fn urlencode(raw: &str) -> String {
    let mut encoded = String::new();
    for byte in raw.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b',' => {
                encoded.push(*byte as char)
            }
            other => encoded.push_str(&format!("%{other:02X}")),
        }
    }
    encoded
}

fn parse_results<T: for<'de> Deserialize<'de>>(
    json: &serde_json::Value,
) -> Result<Vec<T>, LibraryError> {
    let status = json.get("status_code").and_then(|value| value.as_i64());
    if status != Some(1) {
        let message = json
            .get("error")
            .and_then(|value| value.as_str())
            .unwrap_or("未知错误");
        return Err(LibraryError::Invalid(format!(
            "Comic Vine 返回错误：{message}"
        )));
    }
    let results = json
        .get("results")
        .cloned()
        .unwrap_or_else(|| serde_json::Value::Array(Vec::new()));
    serde_json::from_value(results)
        .map_err(|err| LibraryError::Invalid(format!("解析 Comic Vine 结果失败: {err}")))
}

/// `person_credits` 里按角色取人名（Comic Vine 用逗号分隔角色）。
fn credits(resources: &Option<Vec<CreditResource>>, role: &str) -> Vec<String> {
    let Some(resources) = resources else {
        return Vec::new();
    };
    let needle = role.to_lowercase();
    let mut names: Vec<String> = resources
        .iter()
        .filter(|resource| {
            resource
                .role
                .as_deref()
                .map(|value| value.to_lowercase().contains(&needle))
                .unwrap_or(false)
        })
        .filter_map(|resource| resource.name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn names(resources: &Option<Vec<NamedResource>>) -> Vec<String> {
    let Some(resources) = resources else {
        return Vec::new();
    };
    let mut names: Vec<String> = resources
        .iter()
        .filter_map(|resource| resource.name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

#[derive(Debug, Deserialize)]
struct VolumeResource {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    start_year: Option<i64>,
    #[serde(default)]
    publisher: Option<NamedResource>,
    #[serde(default)]
    count_of_issues: Option<i64>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    image: Option<ImageResource>,
}

#[derive(Debug, Deserialize)]
struct IssueResource {
    id: i64,
    #[serde(default)]
    issue_number: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    cover_date: Option<String>,
    #[serde(default)]
    store_date: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    person_credits: Option<Vec<CreditResource>>,
    #[serde(default)]
    character_credits: Option<Vec<NamedResource>>,
    #[serde(default)]
    team_credits: Option<Vec<NamedResource>>,
    #[serde(default)]
    location_credits: Option<Vec<NamedResource>>,
    #[serde(default)]
    story_arc_credits: Option<Vec<NamedResource>>,
    #[serde(default)]
    image: Option<ImageResource>,
}

#[derive(Debug, Deserialize)]
struct NamedResource {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CreditResource {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    role: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ImageResource {
    #[serde(default)]
    medium_url: Option<String>,
    #[serde(default)]
    small_url: Option<String>,
}

#[cfg(test)]
mod tests;
