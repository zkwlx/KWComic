//! 页面渲染服务：解码 → 双页合成 → 滤镜/旋转 → 缩放 → RGBA 像素。
//!
//! 对应 `docs/11` 第 3.3 节的像素交付路径：不经过 JPEG 编码，直接给 Slint 纹理上传。
//! 解码与缩放都在工作线程里做，UI 线程只创建 `slint::Image`。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use comic_imaging::{
    Filters, FitMode, ResizeAlgorithm, Rotation, apply_filters, apply_rotation, compose_horizontal,
    fit_size, resize_to,
};
use comic_reader_core::{ProblemKind, ReaderSession, decode_page_bytes, layout::ReadingDirection};
use image::RgbaImage;

use crate::common::LruCache;
use crate::reader::disk_cache::{DiskPageCache, digest};

/// 该任务里是否有「已跳过」的问题页；有则交付占位图（返回首个命中页与原因）。
fn skipped_page(job: &Job) -> Option<(u32, String)> {
    let guard = job.session.lock().ok()?;
    for page in &job.pages {
        if let Some(problem) = guard
            .problems()
            .iter()
            .find(|problem| problem.page == *page && problem.skipped)
        {
            return Some((problem.page, problem.reason.clone()));
        }
    }
    None
}

/// 占位像素：深灰底 + 稍亮边框（跳过的问题页交付这个，不重试损坏页）。
fn placeholder_pixels(viewport: (f32, f32), scale: f32) -> (Vec<u8>, u32, u32) {
    let width = ((viewport.0.max(32.0) * scale).round() as u32).clamp(1, 4096);
    let height = ((viewport.1.max(32.0) * scale).round() as u32).clamp(1, 4096);
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let edge = x < 2 || y < 2 || x + 2 >= width || y + 2 >= height;
            let value = if edge { 96 } else { 38 };
            let offset = (y as usize * width as usize + x as usize) * 4;
            pixels[offset] = value;
            pixels[offset + 1] = value;
            pixels[offset + 2] = value;
            pixels[offset + 3] = 255;
        }
    }
    (pixels, width, height)
}

/// 键 =（会话 id, 页码），值 = 解码后的源图（多线程共享，锁粒度很短）。
type DecodeCache = LruCache<(String, u32), Arc<RgbaImage>>;
type SharedDecodeCache = Arc<Mutex<DecodeCache>>;

/// 渲染像素预算（约 16M 像素 = 64 MB RGBA）。
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
/// 单边像素上限。
const MAX_DIMENSION: u32 = 4096;
/// 连续滚动模式的预算：一屏里会同时挂若干页，必须更省（约 6M 像素 = 24 MB）。
const MAX_PIXELS_CONTINUOUS: u64 = 6 * 1024 * 1024;
const MAX_DIMENSION_CONTINUOUS: u32 = 2048;
/// 设备像素比上限（Retina 2× 足够；再高只是白吃内存）。
pub const MAX_SCALE: f32 = 2.0;
/// 解码后的源图缓存条数（一张 4K 页 ≈ 96 MB，不能多留）。
const DECODE_CACHE: usize = 2;
/// 超过这个像素数的页不进解码缓存。
const DECODE_CACHE_MAX_PIXELS: u64 = 20 * 1024 * 1024;
/// 同时在途的**预取**上限（2026-10-02）：渲染队列本身是无界 channel，靠这里限制预取深度。
/// 预取丢了不影响当前屏（用户翻到那一页会重新提交），当前屏任务永远不受这个上限影响。
const PREFETCH_INFLIGHT_LIMIT: usize = 24;

/// 一次渲染的输入参数（同时用于缓存键去重）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderSpec {
    /// 页面区逻辑尺寸。
    pub viewport: (f32, f32),
    /// 设备像素比（已按 [`MAX_SCALE`] 截断）。
    pub scale: f32,
    pub fit: FitMode,
    pub zoom: f32,
    /// true = 原始尺寸（1 逻辑像素对 1 源像素），忽略 fit 与 zoom。
    pub original: bool,
    pub filters: Filters,
    /// 逐页旋转（READ-10）：`[0]` 是第一页、`[1]` 是双页模式的第二页（单页 / 连续只用 `[0]`）。
    /// 每页可以有自己的角度，必须在双页拼接**之前**应用（否则拼出来的方向是错的）。
    pub rotations: [Rotation; 2],
    pub direction: ReadingDirection,
    /// 缩放算法（设置 `image.scaling`，默认 Lanczos3）。
    pub algorithm: ResizeAlgorithm,
    /// 低性能模式：交付分辨率 -30%、不做 Retina 超采样（设置 `lowPerformanceMode`）。
    pub low_performance: bool,
}

impl RenderSpec {
    fn scale_limited(&self) -> f32 {
        let limit = if self.low_performance { 1.0 } else { MAX_SCALE };
        self.scale.clamp(1.0, limit)
    }

    /// 低性能模式把像素预算压到 70%（`docs/06` M4-12）。
    fn budget_factor(&self) -> f32 {
        if self.low_performance { 0.7 } else { 1.0 }
    }
}

/// 渲染任务。
pub struct Job {
    pub key: RenderKey,
    pub session: Arc<Mutex<ReaderSession>>,
    /// 1 起的页码；双页模式是 `[左, 右]`，单页/连续是单元素。
    pub pages: Vec<u32>,
    pub spec: RenderSpec,
    /// 连续模式：按视口宽度适配，高度按原图比例。
    pub continuous: bool,
    /// 预取任务：只为填缓存，**不是当前屏**——被更新的当前屏请求「挤掉」时可以直接丢弃
    /// （连翻时这个标记能省下一大批 4K 页的渲染与内存，见 `docs/12` R10）。
    pub prefetch: bool,
    /// 提交时由 [`PageService::submit`] 盖章的请求序号（判断预取是否已经过期）。
    pub request_id: u64,
}

/// 缓存键：会话 + 页 + 渲染参数。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RenderKey {
    pub generation: u64,
    pub session_id: String,
    /// 内容哈希（`<sha1>:<size>`）——磁盘缓存键用它而不是 `session_id`：
    /// 后者每次启动都是新的随机会话号（`sess-…`），拿它做键永远不可能跨重启命中。
    pub content_hash: String,
    pub pages: Vec<u32>,
    pub viewport: (u32, u32),
    pub scale_milli: u32,
    pub fit: u8,
    pub original: bool,
    pub continuous: bool,
    /// 0 = 页面，1 = 缩略图。
    pub purpose: u8,
    pub zoom_milli: u32,
    pub filters: (i16, i16, i16),
    /// 逐页旋转角度（READ-10）：第一页 / 第二页（单页渲染时第二项恒为 0）。
    pub rotations: (u16, u16),
    pub direction: u8,
    /// 0 = nearest，1 = bilinear，2 = lanczos3。
    pub algorithm: u8,
    pub low_performance: u8,
}

/// 一次渲染的阶段耗时（毫秒）与规模（像素）。
///
/// 读（归档 IO）与解码分开记：快速翻页的瓶颈要么在存储要么在 codec，混在一起看不出是谁。
/// `transform_ms` 是旋转 + 双页合成 + 滤镜；`resize_ms` 是交付尺寸缩放（含两段式的预缩）。
#[derive(Clone, Copy, Default)]
pub struct RenderSample {
    pub pages: u32,
    /// true = 命中磁盘交付缓存（此时只有读盘，没有解码/缩放）。
    pub disk_hit: bool,
    pub read_ms: f64,
    pub decode_ms: f64,
    pub transform_ms: f64,
    pub resize_ms: f64,
    pub total_ms: f64,
    pub source_pixels: u64,
    pub deliver_pixels: u64,
}

/// 渲染阶段样本收集器（`docs/12` GAP-P3-3）。只在探针模式创建，
/// 生产路径里所有记录点都是 `Option<&RenderStats>` 判空 + 一次 `Instant::now()`。
#[derive(Default)]
pub struct RenderStats {
    samples: Mutex<Vec<RenderSample>>,
}

impl RenderStats {
    fn push(&self, sample: RenderSample) {
        if let Ok(mut samples) = self.samples.lock() {
            samples.push(sample);
        }
    }

    /// 取一份样本快照（探针汇总用；不清空，允许重复读取）。
    pub fn snapshot(&self) -> Vec<RenderSample> {
        self.samples
            .lock()
            .map(|samples| samples.clone())
            .unwrap_or_default()
    }
}

/// 探针模式下的渲染统计句柄（`PageService::new` 里按 [`crate::common::perf::enabled`] 创建）。
static PROBE_RENDER_STATS: std::sync::OnceLock<Arc<RenderStats>> = std::sync::OnceLock::new();

/// 探针模式的渲染统计；没开探针时返回 `None`（`reader::probe` 汇总阶段用）。
pub fn probe_render_stats() -> Option<Arc<RenderStats>> {
    PROBE_RENDER_STATS.get().cloned()
}

impl RenderKey {
    /// 磁盘缓存键：影响像素的字段按固定顺序拼成规范串再取 sha1。
    ///
    /// **不含 `generation`**（进程内的会话代数，重启就变）——磁盘缓存的意义正是跨重启命中；
    /// `session_id` 本身就是内容哈希（`f:<sha1>:<size>`），内容变了自然换键。
    pub fn cache_digest(&self) -> String {
        digest(&self.cache_canonical())
    }

    /// 规范串本身（排障用：日志里能看到两次运行到底哪个字段不一样）。
    pub fn cache_canonical(&self) -> String {
        format!(
            "content={}|pages={:?}|viewport={}x{}|scale={}|fit={}|original={}|continuous={}|purpose={}|zoom={}|filters={}-{}-{}|rotations={}-{}|direction={}|algorithm={}|low_performance={}",
            self.content_hash,
            self.pages,
            self.viewport.0,
            self.viewport.1,
            self.scale_milli,
            self.fit,
            self.original,
            self.continuous,
            self.purpose,
            self.zoom_milli,
            self.filters.0,
            self.filters.1,
            self.filters.2,
            self.rotations.0,
            self.rotations.1,
            self.direction,
            self.algorithm,
            self.low_performance,
        )
    }

    pub fn new(
        generation: u64,
        session_id: &str,
        content_hash: &str,
        pages: &[u32],
        spec: &RenderSpec,
        continuous: bool,
        purpose: u8,
    ) -> Self {
        Self {
            generation,
            session_id: session_id.to_string(),
            content_hash: content_hash.to_string(),
            pages: pages.to_vec(),
            viewport: (spec.viewport.0 as u32, spec.viewport.1 as u32),
            scale_milli: (spec.scale_limited() * 1000.0) as u32,
            fit: fit_code(spec.fit),
            original: spec.original,
            continuous,
            purpose,
            zoom_milli: (spec.zoom * 1000.0) as u32,
            filters: (
                spec.filters.brightness,
                spec.filters.contrast,
                spec.filters.gamma,
            ),
            rotations: (
                rotation_degrees(spec.rotations[0]),
                rotation_degrees(spec.rotations[1]),
            ),
            direction: match spec.direction {
                ReadingDirection::LeftToRight => 0,
                ReadingDirection::RightToLeft => 1,
            },
            algorithm: match spec.algorithm {
                ResizeAlgorithm::Nearest => 0,
                ResizeAlgorithm::Bilinear => 1,
                ResizeAlgorithm::Lanczos3 => 2,
            },
            low_performance: u8::from(spec.low_performance),
        }
    }
}

fn fit_code(fit: FitMode) -> u8 {
    match fit {
        FitMode::Contain => 0,
        FitMode::Cover => 1,
        FitMode::Width => 2,
        FitMode::Height => 3,
    }
}

/// 渲染失败：区分「某页自身的问题」（登记进问题面板 / READ-30）与「会话失效」等非文件问题。
pub enum RenderFailure {
    /// 页级失败（读取 / 解码 / 缩放），`page` 1 起。
    Page { page: u32, message: String },
    /// 会话已切换、页码越界、参数错误等——不是文件的问题，不登记。
    Aborted(String),
}

impl RenderFailure {
    pub fn message(&self) -> &str {
        match self {
            RenderFailure::Page { message, .. } => message,
            RenderFailure::Aborted(message) => message,
        }
    }
}

/// 错误文案 → 问题类型（`docs/06` READ-30 的 encrypted / corrupt / truncated / unsupported / unknown）。
///
/// POC 的渲染层用字符串传错（core 的 `problem_kind` 收 `ReaderError`，POC 没有那层类型），
/// 所以这里按文案归类；归错也只是面板分组不同，不影响「跳过继续读」。
pub fn problem_kind_from_message(message: &str) -> ProblemKind {
    let lower = message.to_lowercase();
    let has = |needle: &str| lower.contains(needle);
    if has("加密") || has("encrypted") || has("password") {
        ProblemKind::Encrypted
    } else if has("截断") || has("truncat") || has("eof") {
        ProblemKind::Truncated
    } else if has("不支持") || has("unsupported") {
        ProblemKind::Unsupported
    } else if has("解码") || has("读取") || has("corrupt") || has("invalid") || has("解析") {
        ProblemKind::Corrupt
    } else {
        ProblemKind::Unknown
    }
}

/// 渲染结果：RGBA8 像素 + 逻辑显示尺寸。
pub struct RenderedPixels {
    pub key: RenderKey,
    /// 与磁盘缓存共享的像素缓冲（命中缓存时直接是刚从磁盘读到的字节，不再拷贝）。
    pub pixels: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    /// Slint 侧按这个逻辑尺寸摆放（物理像素 ÷ 设备像素比）。
    pub display: (f32, f32),
    /// 失败原因（此时 `pixels` 为空）。
    pub error: Option<String>,
}

/// 工作池（与书库的封面池同构：多个 worker 抢一个队列）。
pub struct PageService {
    sender: Sender<Job>,
    decode_cache: SharedDecodeCache,
    inflight: Arc<Inflight>,
}

/// 在途任务的优先级：`Current` = 当前屏（用户正在等），`Prefetch` = 预取（可被更新的当前屏挤掉）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Current,
    Prefetch,
}

/// 在途表的一张表项：谁在跑这个 key（`seq` 用来避免过期任务误删新表项）。
#[derive(Clone, Copy)]
struct InflightEntry {
    kind: JobKind,
    seq: u64,
}

/// 在途请求表（同一份渲染不重复提交）+ 序号。
///
/// 为什么集中在这里：预取任务被「更新的当前屏」挤掉时**必须**同时释放表项，否则同一份渲染
/// 之后再被请求会命中「已经在途」而永远不渲染（平铺模式翻屏整屏空白，见 2026-09-30 的修复）。
/// 唯一写入方是本文件（`submit` 登记、worker 的 `finish` 释放）。
#[derive(Default)]
struct Inflight {
    entries: Mutex<HashMap<RenderKey, InflightEntry>>,
    counter: AtomicU64,
    /// 最近一次「当前屏」请求的序号：预取任务的序号比它小 = 用户已经翻到别处了。
    latest_current: AtomicU64,
    /// 在途预取的条数（上限见 [`PREFETCH_INFLIGHT_LIMIT`]）。
    prefetch_count: AtomicUsize,
}

impl Inflight {
    /// 登记一个任务并给出它的序号；`None` = 同一份渲染已经在途，调用方不要重复提交。
    fn admit(&self, key: &RenderKey, want: JobKind) -> Option<u64> {
        let seq = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let Ok(mut entries) = self.entries.lock() else {
                return None;
            };
            match entries.get(key).copied() {
                // 当前屏已经在跑，或者本次只是预取：不重复提交
                Some(existing)
                    if existing.kind == JobKind::Current || want == JobKind::Prefetch =>
                {
                    return None;
                }
                // 在途的是预取，这一页现在变成当前屏：升级表项并**真的补交一份**当前屏任务
                // （旧任务可能已经被 worker 按序号丢掉，不能指望它）
                Some(_) => {
                    self.prefetch_count.fetch_sub(1, Ordering::Relaxed);
                    entries.insert(key.clone(), InflightEntry { kind: want, seq });
                }
                None => {
                    if want == JobKind::Prefetch {
                        if self.prefetch_count.load(Ordering::Relaxed) >= PREFETCH_INFLIGHT_LIMIT {
                            tracing::debug!(
                                limit = PREFETCH_INFLIGHT_LIMIT,
                                "预取在途已满，跳过这次预取"
                            );
                            return None;
                        }
                        self.prefetch_count.fetch_add(1, Ordering::Relaxed);
                    }
                    entries.insert(key.clone(), InflightEntry { kind: want, seq });
                }
            }
        }
        if want == JobKind::Current {
            self.latest_current.store(seq, Ordering::Relaxed);
        }
        Some(seq)
    }

    /// 任务结束（渲染完 / 被丢弃 / 命中磁盘缓存）：释放表项，只释放属于自己的那一版。
    fn finish(&self, key: &RenderKey, seq: u64) {
        let Ok(mut entries) = self.entries.lock() else {
            return;
        };
        let entry = entries.get(key).copied();
        if let Some(entry) = entry
            && entry.seq == seq
        {
            if entry.kind == JobKind::Prefetch {
                self.prefetch_count.fetch_sub(1, Ordering::Relaxed);
            }
            entries.remove(key);
        }
    }

    /// 这个预取任务是否已经被更新的当前屏请求挤掉。
    fn is_stale(&self, prefetch: bool, request_id: u64) -> bool {
        prefetch && request_id < self.latest_current.load(Ordering::Relaxed)
    }

    /// 换漫画时清空（在途任务的回投会按会话代数丢弃）。
    fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
        self.prefetch_count.store(0, Ordering::Relaxed);
    }
}

impl PageService {
    /// `disk_cache` 为 `None` 时只用内存缓存（`pageCacheMb = 0` 或索引打不开的降级路径）。
    pub fn new(
        workers: usize,
        on_ready: Arc<dyn Fn(RenderedPixels) + Send + Sync>,
        disk_cache: Option<Arc<DiskPageCache>>,
    ) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel::<Job>();
        let receiver: Arc<Mutex<Receiver<Job>>> = Arc::new(Mutex::new(receiver));
        let decode_cache: SharedDecodeCache = Arc::new(Mutex::new(LruCache::new(DECODE_CACHE)));
        let inflight = Arc::new(Inflight::default());
        // 渲染阶段计时只在探针模式采集（见 RenderStats 的注释）
        let stats = crate::common::perf::enabled().then(|| {
            Arc::clone(PROBE_RENDER_STATS.get_or_init(|| Arc::new(RenderStats::default())))
        });
        for _ in 0..workers.max(1) {
            let receiver = Arc::clone(&receiver);
            let on_ready = Arc::clone(&on_ready);
            let decode_cache = Arc::clone(&decode_cache);
            let disk_cache = disk_cache.clone();
            let inflight = Arc::clone(&inflight);
            let stats = stats.clone();
            std::thread::spawn(move || {
                loop {
                    let job = {
                        let Ok(guard) = receiver.lock() else { break };
                        guard.recv()
                    };
                    let Ok(job) = job else { break };
                    // 预取任务过期（用户已经翻走）：不渲染、不占内存，直接丢
                    if inflight.is_stale(job.prefetch, job.request_id) {
                        tracing::debug!(
                            pages = ?job.key.pages,
                            request_id = job.request_id,
                            "预取任务已过期，跳过渲染"
                        );
                        // 关键：挤掉的同时释放表项，否则之后再请求这一页会一直命中「在途」而空白
                        inflight.finish(&job.key, job.request_id);
                        continue;
                    }
                    let key = job.key.clone();
                    let digest = key.cache_digest();
                    // 磁盘命中：直接读文件交付，跳过解码 / 滤镜 / 缩放（docs/04 第 7.4 节）
                    if let Some(cache) = disk_cache.as_ref() {
                        let started = Instant::now();
                        if let Some(hit) = cache.get(&digest) {
                            let scale = key.scale_milli as f32 / 1000.0;
                            tracing::debug!(
                                pages = ?key.pages,
                                digest = %digest,
                                bytes = hit.pixels.len(),
                                "命中磁盘交付缓存"
                            );
                            if let Some(stats) = stats.as_deref() {
                                let total_ms = started.elapsed().as_secs_f64() * 1000.0;
                                stats.push(RenderSample {
                                    pages: key.pages.len() as u32,
                                    disk_hit: true,
                                    total_ms,
                                    deliver_pixels: u64::from(hit.width) * u64::from(hit.height),
                                    ..RenderSample::default()
                                });
                            }
                            inflight.finish(&key, job.request_id);
                            on_ready(RenderedPixels {
                                key,
                                display: (hit.width as f32 / scale, hit.height as f32 / scale),
                                width: hit.width,
                                height: hit.height,
                                pixels: Arc::new(hit.pixels),
                                error: None,
                            });
                            continue;
                        }
                    }
                    if disk_cache.is_some() {
                        tracing::debug!(
                            pages = ?key.pages,
                            digest = %digest,
                            viewport = ?key.viewport,
                            scale_milli = key.scale_milli,
                            "磁盘缓存未命中"
                        );
                    }
                    // 已跳过的问题页：交付占位图，不再重试（READ-30）
                    if let Some((page, reason)) = skipped_page(&job) {
                        let scale = key.scale_milli as f32 / 1000.0;
                        let (pixels, width, height) = placeholder_pixels(job.spec.viewport, scale);
                        tracing::debug!(page, reason = %reason, "跳过的问题页交付占位");
                        inflight.finish(&key, job.request_id);
                        on_ready(RenderedPixels {
                            key,
                            display: (width as f32 / scale, height as f32 / scale),
                            width,
                            height,
                            pixels: Arc::new(pixels),
                            error: None,
                        });
                        continue;
                    }
                    let rendered = render(&job, &decode_cache, stats.as_deref());
                    // 表项要在把 key 交出去之前释放（`RenderedPixels` 会拿走 key）
                    inflight.finish(&key, job.request_id);
                    let result = match rendered {
                        Ok((image, display)) => {
                            let width = image.width();
                            let height = image.height();
                            let pixels = Arc::new(image.into_raw());
                            if let Some(cache) = disk_cache.as_ref() {
                                cache.store(digest, Arc::clone(&pixels), width, height);
                            }
                            RenderedPixels {
                                key,
                                width,
                                height,
                                pixels,
                                display,
                                error: None,
                            }
                        }
                        Err(failure) => {
                            if let RenderFailure::Page { page, message } = &failure {
                                // 登记进会话的问题清单（内存态，见 docs/06 READ-30）
                                if let Ok(mut guard) = job.session.lock() {
                                    guard.note_problem(
                                        *page,
                                        problem_kind_from_message(message),
                                        message,
                                    );
                                }
                                tracing::warn!(page, message = %message, "页面渲染失败，已登记问题");
                            }
                            RenderedPixels {
                                key,
                                width: 0,
                                height: 0,
                                pixels: Arc::new(Vec::new()),
                                display: (0.0, 0.0),
                                error: Some(failure.message().to_string()),
                            }
                        }
                    };
                    on_ready(result);
                }
            });
        }
        Self {
            sender,
            decode_cache,
            inflight,
        }
    }

    /// 提交任务：同一份渲染已经在途时不再重复提交（在途的预取会被升级成当前屏并补交一份）。
    ///
    /// 返回 `true` = 这次真的排队了；`false` = 同一份渲染已经在途（调用方不要再等一次结果）。
    pub fn submit(&self, mut job: Job) -> bool {
        let want = if job.prefetch {
            JobKind::Prefetch
        } else {
            JobKind::Current
        };
        let Some(seq) = self.inflight.admit(&job.key, want) else {
            return false;
        };
        job.request_id = seq;
        if let Err(error) = self.sender.send(job) {
            tracing::warn!(error = %error, "页面渲染任务发送失败");
            return false;
        }
        true
    }

    /// 清空解码缓存（换漫画 / 换滤镜时调用）。
    pub fn clear_decode_cache(&self) {
        if let Ok(mut cache) = self.decode_cache.lock() {
            cache.clear();
        }
    }

    /// 换漫画时清空在途表（旧会话的结果回投时会按 generation 丢弃）。
    pub fn clear_inflight(&self) {
        self.inflight.clear();
    }
}

fn rotation_degrees(rotation: Rotation) -> u16 {
    match rotation {
        Rotation::None => 0,
        Rotation::Cw90 => 90,
        Rotation::Cw180 => 180,
        Rotation::Cw270 => 270,
    }
}

/// 渲染一屏：返回像素与逻辑显示尺寸。
fn render(
    job: &Job,
    decode_cache: &SharedDecodeCache,
    stats: Option<&RenderStats>,
) -> Result<(RgbaImage, (f32, f32)), RenderFailure> {
    let started = Instant::now();
    let (mut read_ms, mut decode_ms) = (0.0_f64, 0.0_f64);
    let mut source_pixels = 0_u64;
    let (session_id, page_count, direction, source) = {
        let guard = job
            .session
            .lock()
            .map_err(|_| RenderFailure::Aborted("会话锁失效".to_string()))?;
        if guard.id != job.key.session_id {
            return Err(RenderFailure::Aborted("会话已切换".to_string()));
        }
        (
            guard.id.clone(),
            guard.page_count,
            guard.state.layout.direction,
            Arc::clone(&guard.source),
        )
    };

    // 1. 解码（带缓存）
    let mut images: Vec<Arc<RgbaImage>> = Vec::with_capacity(job.pages.len());
    for page in &job.pages {
        if *page == 0 || *page > page_count {
            return Err(RenderFailure::Aborted(crate::tr!(
                "第 {} 页不存在（共 {} 页）",
                page,
                page_count,
            )));
        }
        let cached = decode_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(&(session_id.clone(), *page)).cloned());
        if let Some(image) = cached {
            source_pixels += u64::from(image.width()) * u64::from(image.height());
            images.push(image);
            continue;
        }
        let read_started = Instant::now();
        let bytes =
            source
                .read_page((*page - 1) as usize)
                .map_err(|error| RenderFailure::Page {
                    page: *page,
                    message: crate::tr!("读取第 {} 页失败：{}", page, error),
                })?;
        read_ms += read_started.elapsed().as_secs_f64() * 1000.0;
        let decode_started = Instant::now();
        let decoded = decode_page_bytes(&bytes).map_err(|error| RenderFailure::Page {
            page: *page,
            message: crate::tr!("解码第 {} 页失败：{}", page, error),
        })?;
        decode_ms += decode_started.elapsed().as_secs_f64() * 1000.0;
        source_pixels += u64::from(decoded.width()) * u64::from(decoded.height());
        let image = Arc::new(decoded);
        if u64::from(image.width()) * u64::from(image.height()) <= DECODE_CACHE_MAX_PIXELS
            && let Ok(mut cache) = decode_cache.lock()
        {
            cache.insert((session_id.clone(), *page), Arc::clone(&image));
        }
        images.push(image);
    }

    let transform_started = Instant::now();
    // 2. 逐页旋转（READ-10）：每页可以有自己的角度，必须在拼接前应用
    for (index, image) in images.iter_mut().enumerate() {
        let rotation = job.spec.rotations.get(index).copied().unwrap_or_default();
        if rotation != Rotation::None {
            *image = Arc::new(apply_rotation(image.as_ref(), rotation));
        }
    }

    // 3. 双页合成（RTL 时第一页在右）
    let mut images = images.into_iter();
    let composed: RgbaImage = match (images.next(), images.next()) {
        // 单页：解码缓存里只有这一份引用时直接拿走，省掉整页拷贝（4000×6000 一页 ≈ 4ms / 96 MB）
        (Some(only), None) => match Arc::try_unwrap(only) {
            Ok(image) => image,
            Err(shared) => (*shared).clone(),
        },
        (Some(first), Some(second)) => {
            let gap = (job.spec.scale_limited() * 8.0).round().max(1.0) as u32;
            match direction {
                ReadingDirection::LeftToRight => {
                    compose_horizontal(&first, Some(&second), gap, [0, 0, 0])
                }
                ReadingDirection::RightToLeft => {
                    compose_horizontal(&second, Some(&first), gap, [0, 0, 0])
                }
            }
        }
        _ => {
            return Err(RenderFailure::Aborted("一次最多渲染两页".to_string()));
        }
    };

    // 4. 滤镜（合成后统一做：旋转已经逐页处理过了）
    let mut image = composed;
    if !job.spec.filters.is_none() {
        apply_filters(&mut image, &job.spec.filters);
    }
    let transform_ms = transform_started.elapsed().as_secs_f64() * 1000.0;

    // 5. 目标尺寸（逻辑尺寸 × 设备像素比，再做像素预算裁剪）
    let viewport = (job.spec.viewport.0.max(32.0), job.spec.viewport.1.max(32.0));
    let zoom = job.spec.zoom.clamp(0.25, 8.0);
    let display = if job.continuous {
        // 连续滚动：按宽度适配，高度按原图比例
        let width = viewport.0;
        let height = width * (image.height() as f32 / image.width().max(1) as f32);
        (width, height)
    } else if job.spec.original {
        (image.width() as f32, image.height() as f32)
    } else {
        let target = (viewport.0 * zoom, viewport.1 * zoom);
        let fitted = fit_size(
            (image.width(), image.height()),
            (
                target.0.round().max(1.0) as u32,
                target.1.round().max(1.0) as u32,
            ),
            job.spec.fit,
            true,
        );
        (fitted.0 as f32, fitted.1 as f32)
    };

    let scale = job.spec.scale_limited();
    let mut width = (display.0 * scale).round().max(1.0) as u32;
    let mut height = (display.1 * scale).round().max(1.0) as u32;
    let budget = job.spec.budget_factor();
    (width, height) = if job.continuous {
        clamp_pixels_with(
            width,
            height,
            (MAX_DIMENSION_CONTINUOUS as f32 * budget).round() as u32,
            (MAX_PIXELS_CONTINUOUS as f64 * f64::from(budget)) as u64,
        )
    } else {
        clamp_pixels_with(
            width,
            height,
            (MAX_DIMENSION as f32 * budget).round() as u32,
            (MAX_PIXELS as f64 * f64::from(budget)) as u64,
        )
    };
    let resize_started = Instant::now();
    let image = resize_to(&image, (width, height), job.spec.algorithm).map_err(|error| {
        RenderFailure::Page {
            page: job.pages.first().copied().unwrap_or(1),
            message: crate::tr!("缩放失败：{}", error),
        }
    })?;
    let resize_ms = resize_started.elapsed().as_secs_f64() * 1000.0;
    if let Some(stats) = stats {
        stats.push(RenderSample {
            pages: job.pages.len() as u32,
            disk_hit: false,
            read_ms,
            decode_ms,
            transform_ms,
            resize_ms,
            total_ms: started.elapsed().as_secs_f64() * 1000.0,
            source_pixels,
            deliver_pixels: u64::from(image.width()) * u64::from(image.height()),
        });
    }
    // 实际像素可能被 clamp 改小，回算逻辑尺寸，保证 Slint 侧等比
    let display = (image.width() as f32 / scale, image.height() as f32 / scale);
    Ok((image, display))
}

/// 把渲染尺寸压进像素预算（长条页尤其重要）。
fn clamp_pixels_with(width: u32, height: u32, max_dimension: u32, max_pixels: u64) -> (u32, u32) {
    let mut width = width.max(1);
    let mut height = height.max(1);
    if width > max_dimension || height > max_dimension {
        let ratio = (max_dimension as f32 / width as f32).min(max_dimension as f32 / height as f32);
        width = ((width as f32 * ratio).round() as u32).max(1);
        height = ((height as f32 * ratio).round() as u32).max(1);
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > max_pixels {
        let ratio = (max_pixels as f64 / pixels as f64).sqrt();
        width = ((width as f64 * ratio).round() as u32).max(1);
        height = ((height as f64 * ratio).round() as u32).max(1);
    }
    (width, height)
}

#[cfg(test)]
mod problem_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{ProblemKind, placeholder_pixels, problem_kind_from_message};

    #[test]
    fn maps_messages_to_problem_kinds() {
        assert_eq!(
            problem_kind_from_message("读取第 3 页失败：archive is encrypted"),
            ProblemKind::Encrypted
        );
        assert_eq!(
            problem_kind_from_message("读取第 3 页失败：unexpected EOF（截断）"),
            ProblemKind::Truncated
        );
        assert_eq!(
            problem_kind_from_message("解码第 2 页失败：unsupported image format"),
            ProblemKind::Unsupported
        );
        assert_eq!(
            problem_kind_from_message("解码第 2 页失败：invalid JPEG data"),
            ProblemKind::Corrupt
        );
        assert_eq!(
            problem_kind_from_message("会话已切换"),
            ProblemKind::Unknown
        );
    }

    #[test]
    fn placeholder_has_requested_size_and_is_opaque() {
        let (pixels, width, height) = placeholder_pixels((300.0, 200.0), 2.0);
        assert_eq!((width, height), (600, 400));
        assert_eq!(pixels.len(), 600 * 400 * 4);
        assert!(
            pixels.chunks(4).all(|pixel| pixel[3] == 255),
            "占位页应不透明"
        );
    }
}

#[cfg(test)]
mod inflight_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{Inflight, JobKind, PREFETCH_INFLIGHT_LIMIT, RenderKey, RenderSpec};
    use comic_imaging::{Filters, FitMode, ResizeAlgorithm, Rotation};
    use comic_reader_core::layout::ReadingDirection;

    fn key(page: u32) -> RenderKey {
        RenderKey::new(
            1,
            "sess-test",
            "f:hash:1",
            &[page],
            &RenderSpec {
                viewport: (800.0, 600.0),
                scale: 1.0,
                fit: FitMode::Contain,
                zoom: 1.0,
                original: false,
                filters: Filters::NONE,
                rotations: [Rotation::None, Rotation::None],
                direction: ReadingDirection::LeftToRight,
                algorithm: ResizeAlgorithm::Bilinear,
                low_performance: false,
            },
            false,
            0,
        )
    }

    /// 回归（2026-09-30 平铺整屏空白）：预取任务被丢掉时必须释放表项，
    /// 否则用户翻到那一页时请求会被「已经在途」挡掉，永远不会渲染。
    #[test]
    fn dropped_prefetch_releases_entry_for_later_request() {
        let inflight = Inflight::default();
        let page = key(7);
        let seq = inflight
            .admit(&page, JobKind::Prefetch)
            .expect("预取应登记");
        assert!(
            inflight.admit(&page, JobKind::Prefetch).is_none(),
            "同一份预取不重复提交"
        );
        // worker 发现它过期 → 丢弃并释放
        inflight.finish(&page, seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_some(),
            "释放后这一页必须还能作为当前屏重新提交"
        );
    }

    /// 在途的预取被升级成当前屏时：补交一份当前屏任务，旧任务收尾不会误删新表项。
    #[test]
    fn current_request_upgrades_prefetch() {
        let inflight = Inflight::default();
        let page = key(3);
        let prefetch_seq = inflight.admit(&page, JobKind::Prefetch).expect("预取");
        let current_seq = inflight
            .admit(&page, JobKind::Current)
            .expect("当前屏应补交");
        assert_ne!(prefetch_seq, current_seq);
        inflight.finish(&page, prefetch_seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_none(),
            "补交的当前屏任务还在途，应继续去重"
        );
        inflight.finish(&page, current_seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_some(),
            "释放后可再提交"
        );
    }

    /// 过期判定只看预取任务：当前屏任务永远不按序号丢弃。
    #[test]
    fn only_prefetch_jobs_expire() {
        let inflight = Inflight::default();
        let first = inflight.admit(&key(1), JobKind::Current).expect("当前屏");
        let second = inflight
            .admit(&key(2), JobKind::Current)
            .expect("第二个当前屏");
        assert!(inflight.is_stale(true, first), "更早的预取已过期");
        assert!(!inflight.is_stale(true, second));
        assert!(!inflight.is_stale(false, first), "当前屏任务不过期");
    }

    /// 预取在途有上限：超出的预取直接不排队，当前屏永远不受影响（2026-10-02）。
    #[test]
    fn prefetch_inflight_is_bounded() {
        let inflight = Inflight::default();
        let mut admitted = Vec::new();
        for page in 0..(PREFETCH_INFLIGHT_LIMIT as u32 + 10) {
            if let Some(seq) = inflight.admit(&key(page), JobKind::Prefetch) {
                admitted.push((page, seq));
            }
        }
        assert_eq!(
            admitted.len(),
            PREFETCH_INFLIGHT_LIMIT,
            "在途预取应被限制在上限内"
        );
        assert!(
            inflight.admit(&key(9_999), JobKind::Current).is_some(),
            "当前屏任务不受预取上限影响"
        );
        // 释放一个预取后，又有名额可以排新的预取
        let (page, seq) = admitted[0];
        inflight.finish(&key(page), seq);
        assert!(
            inflight.admit(&key(9_998), JobKind::Prefetch).is_some(),
            "释放名额后应能继续预取"
        );
        // 清空（换漫画）把计数一起归零
        inflight.clear();
        assert!(
            inflight.admit(&key(9_997), JobKind::Prefetch).is_some(),
            "clear 后计数归零"
        );
    }
}
