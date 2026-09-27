//! `comic://` 渲染器：把协议请求接到 `comic-reader-core` 的会话与渲染管线。

use std::sync::Arc;

use comic_desktop::protocol::url::{
    ComicUrl, FitMode as UrlFitMode, OutputFormat as UrlFormat, ScalingAlgorithm,
};
use comic_desktop::protocol::{PLACEHOLDER_PNG, PageRenderer, RenderError, RenderedBytes};
use comic_imaging::{Filters, FitMode, OutputFormat, Rotation};
use comic_reader_core::{
    DecodedPage, DecodedPageCache, PageRenderRequest, RenderTarget, SessionManager,
    decode_page_bytes, error_page, render_page_cached, render_spread_cached,
    render_tile_from_image,
};

/// 交付缓存的内存占用快照（供 M2-15 的内存压力提示使用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererMemory {
    pub cache_bytes: usize,
    pub capacity_bytes: usize,
    pub entries: usize,
    /// 占用 ≥ 80% 预算（或预算被调小）时为 true：界面提示并暂停预取。
    ///
    /// 只看交付缓存：解码 LRU 是自淘汰的固定容量池，被大页填满属于常态
    /// （2560×3560 的 RGBA 一页 36 MB），据此暂停预取反而会让翻页重新变冷。
    pub degraded: bool,
}

pub struct ReaderRenderer {
    manager: Arc<SessionManager>,
    /// 已交付图片的字节缓存（键 = 完整 `comic://` URL）。
    /// 目的：翻回上一屏、预取后再次请求同一屏时直接命中，避免每页重解码 + 重编码（实测单页 3.6–4.6s）。
    /// 按**字节预算**淘汰（docs/04 第 7 节），预算默认取内存预算的 1/4。
    cache: std::sync::Mutex<CacheState>,
    /// 已解码源图缓存（READ-28）：条漫长页逐片请求时复用同一张源图。
    decoded: std::sync::Mutex<DecodedCache>,
    /// 磁盘交付缓存（READ-31）：把交付过的页面落盘，第二次打开/回看直接命中。
    /// `None` = 用户在设置里关掉了（`pageCacheMb = 0`）。
    disk: Option<Arc<crate::page_cache::PageDiskCache>>,
}

/// 已解码源图缓存：按字节预算 LRU（键 = `comicKey:page`）。
///
/// 为什么需要：800×25000 的长页解码一次约 1–2 秒，条漫一页有 10+ 个切片，
/// 逐片重新解码会让滚动卡顿（验收要求"流畅滚动且不出现白块"）。
struct DecodedCache {
    entries: std::collections::HashMap<String, (Arc<DecodedPage>, u64)>,
    used_bytes: usize,
    capacity_bytes: usize,
    clock: u64,
}

impl DecodedCache {
    fn new(capacity_bytes: usize) -> Self {
        Self {
            entries: std::collections::HashMap::new(),
            used_bytes: 0,
            capacity_bytes,
            clock: 0,
        }
    }

    fn get(&mut self, key: &str) -> Option<Arc<DecodedPage>> {
        self.clock += 1;
        let clock = self.clock;
        let (image, last_used) = self.entries.get_mut(key)?;
        *last_used = clock;
        Some(Arc::clone(image))
    }

    fn put(&mut self, key: String, image: Arc<DecodedPage>) {
        let bytes = image_bytes(&image);
        if bytes > self.capacity_bytes {
            return;
        }
        self.remove(&key);
        self.clock += 1;
        self.used_bytes += bytes;
        self.entries.insert(key, (image, self.clock));
        while self.used_bytes > self.capacity_bytes {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, last_used))| *last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.remove(&oldest);
        }
    }

    fn remove(&mut self, key: &str) {
        if let Some((image, _)) = self.entries.remove(key) {
            self.used_bytes = self.used_bytes.saturating_sub(image_bytes(&image));
        }
    }

    fn stats(&self) -> (usize, usize, usize) {
        (self.used_bytes, self.capacity_bytes, self.entries.len())
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
    }
}

/// 位图字节数（RGBA8）。
fn image_bytes(image: &DecodedPage) -> usize {
    (image.width() as usize)
        .saturating_mul(image.height() as usize)
        .saturating_mul(4)
}

/// 把共享的解码 LRU 适配成「指定的某一部漫画」的缓存视图（键 = `comicKey:page`）。
///
/// 会话键只在这一层的适配器里拼接：核心层只认页码，缓存实现只认字符串键，
/// 两者都不需要知道对方的编码方式。
struct SessionDecodedCache<'a> {
    key: &'a str,
    cache: &'a std::sync::Mutex<DecodedCache>,
}

impl SessionDecodedCache<'_> {
    fn cache_key(&self, page: u32) -> String {
        format!("{}:{page}", self.key)
    }
}

impl DecodedPageCache for SessionDecodedCache<'_> {
    fn get(&self, page: u32) -> Option<Arc<DecodedPage>> {
        let mut cache = self.cache.lock().ok()?;
        cache.get(&self.cache_key(page))
    }

    fn put(&self, page: u32, image: Arc<DecodedPage>) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.put(self.cache_key(page), image);
        }
    }
}

/// 交付缓存：字节预算 + LRU 淘汰（键 = 完整 `comic://` URL）。
struct CacheState {
    entries: std::collections::HashMap<String, (std::sync::Arc<Vec<u8>>, String, u64)>,
    used_bytes: usize,
    capacity_bytes: usize,
    clock: u64,
}

impl CacheState {
    fn new(capacity_bytes: usize) -> Self {
        Self {
            entries: std::collections::HashMap::new(),
            used_bytes: 0,
            capacity_bytes,
            clock: 0,
        }
    }

    fn get_entry(&mut self, key: &str) -> Option<(std::sync::Arc<Vec<u8>>, String)> {
        self.clock += 1;
        let clock = self.clock;
        let (bytes, content_type, last_used) = self.entries.get_mut(key)?;
        *last_used = clock;
        Some((std::sync::Arc::clone(bytes), content_type.clone()))
    }

    fn put_entry(&mut self, key: String, bytes: Vec<u8>, content_type: String) {
        if bytes.len() > self.capacity_bytes {
            self.remove(&key);
            return;
        }
        self.remove(&key);
        self.clock += 1;
        self.used_bytes += bytes.len();
        self.entries
            .insert(key, (std::sync::Arc::new(bytes), content_type, self.clock));
        self.evict();
    }

    fn remove(&mut self, key: &str) {
        if let Some((bytes, _, _)) = self.entries.remove(key) {
            self.used_bytes = self.used_bytes.saturating_sub(bytes.len());
        }
    }

    /// 超过预算时按最久未使用淘汰。
    fn evict(&mut self) {
        while self.used_bytes > self.capacity_bytes {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, _, last_used))| *last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.remove(&oldest);
        }
    }

    fn stats(&self) -> (usize, usize, usize) {
        (self.used_bytes, self.capacity_bytes, self.entries.len())
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
    }
}

/// 交付缓存预算：内存预算（MB）的 1/4，夹在 32–256 MB 之间。
pub fn delivery_cache_capacity_bytes(memory_budget_mb: u64) -> usize {
    let quarter = memory_budget_mb.saturating_mul(1024 * 1024) / 4;
    quarter.clamp(32 * 1024 * 1024, 256 * 1024 * 1024) as usize
}

/// 已解码源图缓存预算：内存预算（MB）的 1/3，夹在 64–384 MB 之间。
pub fn decoded_cache_capacity_bytes(memory_budget_mb: u64) -> usize {
    let third = memory_budget_mb.saturating_mul(1024 * 1024) / 3;
    third.clamp(64 * 1024 * 1024, 384 * 1024 * 1024) as usize
}

impl ReaderRenderer {
    pub fn new(
        manager: Arc<SessionManager>,
        memory_budget_mb: u64,
        disk: Option<Arc<crate::page_cache::PageDiskCache>>,
    ) -> Self {
        Self {
            manager,
            cache: std::sync::Mutex::new(CacheState::new(delivery_cache_capacity_bytes(
                memory_budget_mb,
            ))),
            decoded: std::sync::Mutex::new(DecodedCache::new(decoded_cache_capacity_bytes(
                memory_budget_mb,
            ))),
            disk,
        }
    }

    /// 磁盘交付缓存句柄（统计与清空命令用）。
    pub fn disk_cache(&self) -> Option<&Arc<crate::page_cache::PageDiskCache>> {
        self.disk.as_ref()
    }

    /// 取一页的已解码源图：单页/跨页/切片三条路径共用同一份 LRU（READ-28）。
    ///
    /// 解码在缓存锁外执行（`decoded_page_cached`），否则多个渲染线程会排队等锁。
    fn decoded_source(
        &self,
        source: &dyn comic_archive::PageSource,
        key: &str,
        page: u32,
    ) -> Result<Arc<DecodedPage>, comic_reader_core::ReaderError> {
        let cache = SessionDecodedCache {
            key,
            cache: &self.decoded,
        };
        comic_reader_core::decoded_page_cached(
            page,
            || {
                let bytes = source.read_page((page - 1) as usize)?;
                decode_page_bytes(&bytes)
            },
            &cache,
        )
    }

    /// 已解码源图缓存统计（内存快照与日志用）。
    pub fn decoded_cache_stats(&self) -> (usize, usize, usize) {
        match self.decoded.lock() {
            Ok(cache) => cache.stats(),
            Err(_) => (0, 0, 0),
        }
    }

    fn cache_get(&self, key: &str) -> Option<RenderedBytes> {
        let mut cache = self.cache.lock().ok()?;
        let (bytes, content_type) = cache.get_entry(key)?;
        Some(RenderedBytes {
            bytes: bytes.as_ref().clone(),
            content_type,
        })
    }

    fn cache_put(&self, key: &str, rendered: &RenderedBytes) {
        let Ok(mut cache) = self.cache.lock() else {
            return;
        };
        cache.put_entry(
            key.to_string(),
            rendered.bytes.clone(),
            rendered.content_type.clone(),
        );
    }

    /// 内存占用快照（M2-15）。
    pub fn memory_info(&self) -> RendererMemory {
        let Ok(cache) = self.cache.lock() else {
            return RendererMemory {
                cache_bytes: 0,
                capacity_bytes: 0,
                entries: 0,
                degraded: false,
            };
        };
        let (used_bytes, capacity_bytes, entries) = cache.stats();
        // 解码缓存（READ-28）的占用只记日志：它是自淘汰的，不代表需要降级
        let (decoded_bytes, decoded_capacity, decoded_entries) = self.decoded_cache_stats();
        tracing::debug!(
            cache_bytes = used_bytes,
            capacity_bytes,
            decoded_bytes,
            decoded_capacity,
            decoded_entries,
            "渲染缓存占用"
        );
        let delivery_pressure = capacity_bytes > 0 && used_bytes * 5 >= capacity_bytes * 4;
        RendererMemory {
            cache_bytes: used_bytes,
            capacity_bytes,
            entries,
            degraded: delivery_pressure,
        }
    }

    /// 释放交付缓存（内存压力下的“立即降级”动作）。
    pub fn clear_cache(&self) -> usize {
        let Ok(mut cache) = self.cache.lock() else {
            return 0;
        };
        let (_, _, entries) = cache.stats();
        cache.clear();
        if let Ok(mut decoded) = self.decoded.lock() {
            decoded.clear();
        }
        entries
    }
}

impl PageRenderer for ReaderRenderer {
    fn render(&self, url: &ComicUrl) -> Result<RenderedBytes, RenderError> {
        let key = url.to_cache_key();
        if let Some(hit) = self.cache_get(&key) {
            tracing::debug!("comic:// 命中交付缓存");
            return Ok(hit);
        }
        // 磁盘交付缓存：第二次打开同一本书、回看旧页时直接命中，不用再解码/缩放/编码。
        // 只缓存图片交付（`comic://raw` 是 PDF 原始字节，交给 pdf.js 自己按段取）。
        if let Some(disk) = &self.disk {
            if let Some(hit) = disk.get(&key) {
                tracing::debug!("comic:// 命中磁盘缓存");
                self.cache_put(&key, &hit);
                return Ok(hit);
            }
        }
        let rendered = self.render_uncached(url)?;
        self.cache_put(&key, &rendered);
        if let Some(disk) = &self.disk {
            if rendered.content_type.starts_with("image/") {
                disk.put(&key, &rendered);
            }
        }
        Ok(rendered)
    }
}

impl ReaderRenderer {
    /// 已跳过的页交付占位图（READ-30：不再重试、不中断滚动）。
    fn skipped_placeholder(&self, key: &str, page: u32) -> Option<RenderedBytes> {
        if !self.manager.is_page_skipped(key, page) {
            return None;
        }
        Some(RenderedBytes {
            bytes: PLACEHOLDER_PNG.to_vec(),
            content_type: "image/png".to_string(),
        })
    }

    /// 渲染失败：登记问题页并返回错误（面板据此提示，READ-30）。
    fn problem(
        &self,
        key: &str,
        fallback_page: u32,
        error: comic_reader_core::ReaderError,
    ) -> RenderError {
        let page = error_page(&error).unwrap_or(fallback_page);
        self.manager.note_problem_by_key(key, page, &error);
        RenderError::Failed(error.to_string())
    }

    /// 取会话的页来源与页数（只在锁内做这两件事，随即释放）。
    fn session_source_and_count(
        &self,
        key: &str,
    ) -> Result<
        (
            std::sync::Arc<dyn comic_archive::PageSource>,
            u32,
            comic_reader_core::layout::ReadingDirection,
        ),
        RenderError,
    > {
        let session = self
            .manager
            .session_by_key(key)
            .map_err(|err| RenderError::NotFound(err.to_string()))?;
        let guard = session
            .lock()
            .map_err(|_| RenderError::Failed("会话锁失效".to_string()))?;
        Ok((
            std::sync::Arc::clone(&guard.source),
            guard.page_count,
            guard.state.layout.direction,
        ))
    }

    fn render_uncached(&self, url: &ComicUrl) -> Result<RenderedBytes, RenderError> {
        match url {
            ComicUrl::Ping => Ok(RenderedBytes {
                bytes: PLACEHOLDER_PNG.to_vec(),
                content_type: "image/png".to_string(),
            }),
            ComicUrl::Page(page) => {
                if let Some(placeholder) = self.skipped_placeholder(page.key.as_str(), page.page) {
                    return Ok(placeholder);
                }
                // 只在取"页来源 + 页数"时短暂持锁；解码/缩放/编码都在锁外，
                // 否则快速翻页会排队等前面的预取渲染（2026-09-27 性能修复）。
                let (source, page_count, direction) =
                    self.session_source_and_count(page.key.as_str())?;
                let request = PageRenderRequest {
                    target: (page.size.width, page.size.height),
                    fit: convert_fit(page.fit),
                    zoom: 1.0,
                    filters: convert_filters(page.filters),
                    rotation: convert_rotation(page.rotation),
                    quality: page.quality,
                    format: convert_format(page.format),
                    gap: 8,
                    algorithm: convert_scaling(page.scaling),
                };
                // 解码走共享 LRU：窗口尺寸变化时只重做缩放/编码（READ-28）
                let outcome = render_page_cached(
                    &RenderTarget {
                        source: source.as_ref(),
                        page_count,
                        direction,
                    },
                    page.page,
                    &request,
                    &SessionDecodedCache {
                        key: page.key.as_str(),
                        cache: &self.decoded,
                    },
                );
                let rendered =
                    outcome.map_err(|err| self.problem(page.key.as_str(), page.page, err))?;
                Ok(RenderedBytes {
                    bytes: rendered.bytes,
                    content_type: rendered.content_type,
                })
            }
            ComicUrl::Spread(spread) => {
                for page in [spread.left, spread.right] {
                    if let Some(placeholder) = self.skipped_placeholder(spread.key.as_str(), page) {
                        return Ok(placeholder);
                    }
                }
                let (source, page_count, direction) =
                    self.session_source_and_count(spread.key.as_str())?;
                let request = PageRenderRequest {
                    target: (spread.size.width, spread.size.height),
                    fit: FitMode::Contain,
                    zoom: 1.0,
                    filters: convert_filters(spread.filters),
                    rotation: convert_rotation(spread.rotation),
                    quality: spread.quality,
                    format: OutputFormat::Auto,
                    gap: 8,
                    algorithm: convert_scaling(spread.scaling),
                };
                // 解码走共享 LRU（READ-28）：换尺寸/翻回上一屏不再重解码两页
                let outcome = render_spread_cached(
                    &RenderTarget {
                        source: source.as_ref(),
                        page_count,
                        direction,
                    },
                    &[spread.left, spread.right],
                    &request,
                    &SessionDecodedCache {
                        key: spread.key.as_str(),
                        cache: &self.decoded,
                    },
                );
                let rendered =
                    outcome.map_err(|err| self.problem(spread.key.as_str(), spread.left, err))?;
                Ok(RenderedBytes {
                    bytes: rendered.bytes,
                    content_type: rendered.content_type,
                })
            }
            ComicUrl::Thumb(_) => Err(RenderError::Failed(
                "缩略图导航在 M4 提供（docs/06 READ-13）".to_string(),
            )),
            ComicUrl::Tile(tile) => {
                if let Some(placeholder) = self.skipped_placeholder(tile.key.as_str(), tile.page) {
                    return Ok(placeholder);
                }
                let session = self
                    .manager
                    .session_by_key(tile.key.as_str())
                    .map_err(|err| RenderError::NotFound(err.to_string()))?;
                let outcome = {
                    let guard = session
                        .lock()
                        .map_err(|_| RenderError::Failed("会话锁失效".to_string()))?;
                    let request = PageRenderRequest {
                        target: (tile.size.width, tile.size.height),
                        fit: FitMode::Contain,
                        zoom: tile.scale,
                        filters: convert_filters(tile.filters),
                        rotation: convert_rotation(tile.rotation),
                        quality: 92,
                        format: OutputFormat::Auto,
                        gap: 8,
                        algorithm: convert_scaling(tile.scaling),
                    };
                    let source =
                        self.decoded_source(guard.source.as_ref(), tile.key.as_str(), tile.page);
                    source.and_then(|source| {
                        render_tile_from_image(
                            &source,
                            (tile.x, tile.y, tile.size.width, tile.size.height),
                            tile.scale,
                            &request,
                        )
                    })
                };
                let rendered =
                    outcome.map_err(|err| self.problem(tile.key.as_str(), tile.page, err))?;
                Ok(RenderedBytes {
                    bytes: rendered.bytes,
                    content_type: rendered.content_type,
                })
            }
            // 原始字节（PDF 等前端自渲染格式）
            ComicUrl::Raw { key } => {
                let (bytes, content_type) = self
                    .manager
                    .raw_bytes(key.as_str())
                    .map_err(|err| RenderError::NotFound(err.to_string()))?;
                Ok(RenderedBytes {
                    bytes,
                    content_type,
                })
            }
        }
    }
}

fn convert_fit(fit: UrlFitMode) -> FitMode {
    match fit {
        UrlFitMode::Contain => FitMode::Contain,
        UrlFitMode::Cover => FitMode::Cover,
        UrlFitMode::Width => FitMode::Width,
        UrlFitMode::Height => FitMode::Height,
    }
}

fn convert_format(format: UrlFormat) -> OutputFormat {
    match format {
        UrlFormat::Auto => OutputFormat::Auto,
        UrlFormat::Jpeg => OutputFormat::Jpeg,
        UrlFormat::Png => OutputFormat::Png,
        UrlFormat::Webp => OutputFormat::Webp,
    }
}

/// `algo=` 参数 → 缩放算法（M4-12 的 `image.scaling`）。
fn convert_scaling(scaling: ScalingAlgorithm) -> comic_imaging::ResizeAlgorithm {
    match scaling {
        ScalingAlgorithm::Nearest => comic_imaging::ResizeAlgorithm::Nearest,
        ScalingAlgorithm::Bilinear => comic_imaging::ResizeAlgorithm::Bilinear,
        ScalingAlgorithm::Lanczos3 => comic_imaging::ResizeAlgorithm::Lanczos3,
    }
}

/// 角度 → 图像旋转枚举（见 READ-10）。
fn convert_rotation(degrees: u16) -> Rotation {
    match degrees {
        90 => Rotation::Cw90,
        180 => Rotation::Cw180,
        270 => Rotation::Cw270,
        _ => Rotation::None,
    }
}

fn convert_filters(filters: comic_desktop::protocol::url::Filters) -> Filters {
    Filters {
        brightness: filters.brightness,
        contrast: filters.contrast,
        gamma: filters.gamma,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comic_desktop::protocol::url::ComicUrl;
    use comic_reader_core::ReaderStateStore;

    fn manager_with_session(dir: &std::path::Path) -> (Arc<SessionManager>, String) {
        let path = crate::test_support::write_cbz(dir, "book.cbz", 4, 160, 240);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = Arc::new(SessionManager::new(store));
        let opened = manager.open(&path, None).expect("打开");
        (manager, opened.key)
    }

    #[test]
    fn renders_page_request_through_core_pipeline() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);

        let url = ComicUrl::parse(&format!("comic://page/{key}/2?w=80&h=120")).expect("解析");
        let rendered = renderer.render(&url).expect("渲染");
        assert_eq!(rendered.content_type, "image/jpeg");
        assert_eq!(&rendered.bytes[..3], &[0xff, 0xd8, 0xff], "应为 JPEG");
    }

    #[test]
    fn page_and_spread_renders_reuse_the_decoded_cache() {
        // READ-28 回归：交付缓存以完整 URL（含目标像素）为键，窗口一变就全部失效；
        // 解码缓存与尺寸无关，单页/跨页渲染必须复用它，否则每次换尺寸都要重解码。
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);

        let page = ComicUrl::parse(&format!("comic://page/{key}/2?w=80&h=120")).expect("解析");
        renderer.render(&page).expect("渲染");
        let (decoded_bytes, capacity, entries) = renderer.decoded_cache_stats();
        assert_eq!(entries, 1, "单页渲染应把解码后的源图放进缓存");
        assert!(decoded_bytes > 0 && decoded_bytes <= capacity);

        // 换目标尺寸：交付缓存未命中，但源图复用（条目数不变）
        let bigger = ComicUrl::parse(&format!("comic://page/{key}/2?w=120&h=180")).expect("解析");
        renderer.render(&bigger).expect("渲染");
        let (_, _, entries) = renderer.decoded_cache_stats();
        assert_eq!(entries, 1, "换尺寸重渲染不应重复解码");

        // 跨页：页 3 是新解码，页 2 复用
        let spread =
            ComicUrl::parse(&format!("comic://spread/{key}/2/3?w=320&h=240")).expect("解析");
        renderer.render(&spread).expect("渲染");
        let (_, _, entries) = renderer.decoded_cache_stats();
        assert_eq!(entries, 2, "跨页两页各一份，页 2 复用已有源图");
    }

    #[test]
    fn disk_cache_serves_pages_without_decoding() {
        // READ-31 回归：渲染成功后应落盘；清掉内存交付缓存后再请求同一 URL，
        // 必须从磁盘直接拿到字节（解码缓存保持为空 = 没有重新解码）。
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let cache_dir = dir.path().join("page-cache");
        let disk = crate::page_cache::PageDiskCache::open(
            &cache_dir.join("page-cache.db"),
            &cache_dir.join("pages"),
            8 * 1024 * 1024,
        )
        .expect("打开磁盘缓存")
        .expect("容量 > 0 应启用");
        let disk = Arc::new(disk);
        let renderer = ReaderRenderer::new(manager, 768, Some(Arc::clone(&disk)));

        let url = ComicUrl::parse(&format!("comic://spread/{key}/2/3?w=320&h=240")).expect("解析");
        let first = renderer.render(&url).expect("渲染");
        // 落盘是异步的：等到磁盘缓存里出现条目
        let mut cached = false;
        for _ in 0..400 {
            if disk.stats().entries == 1 {
                cached = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(cached, "渲染完成后应写入磁盘缓存：{:?}", disk.stats());

        // 清掉内存交付缓存与解码缓存，再请求同一 URL
        renderer.clear_cache();
        assert_eq!(renderer.decoded_cache_stats().2, 0);
        let second = renderer.render(&url).expect("第二次渲染");
        assert_eq!(first.bytes, second.bytes, "同一 URL 的字节应一致");
        assert_eq!(first.content_type, second.content_type);
        assert_eq!(
            renderer.decoded_cache_stats().2,
            0,
            "命中磁盘缓存时不应重新解码"
        );
    }

    #[test]
    fn renders_spread_request() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);

        let url = ComicUrl::parse(&format!("comic://spread/{key}/2/3?w=320&h=240")).expect("解析");
        let rendered = renderer.render(&url).expect("渲染");
        assert!(!rendered.bytes.is_empty());
        assert_eq!(rendered.content_type, "image/jpeg");
    }

    #[test]
    fn unknown_session_maps_to_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, _key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);
        let url = ComicUrl::parse("comic://page/f:missing/1?w=80&h=120").expect("解析");
        assert!(matches!(
            renderer.render(&url),
            Err(RenderError::NotFound(_))
        ));
    }

    #[test]
    fn end_to_end_from_protocol_url_to_decodable_image() {
        // 模拟前端真实调用链：打开漫画 → 构造 comic:// URL → 协议路由 → 可解码图片
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);
        let url = format!("comic://spread/{key}/2/3?w=320&h=240&fit=contain&q=88");

        let (status, content_type, body) = comic_desktop::protocol::respond(&url, &renderer);

        assert_eq!(status, 200, "协议应返回 200");
        assert_eq!(content_type, "image/jpeg");
        let decoded = comic_imaging::decode(&body).expect("返回的字节应能被解码");
        assert!(
            decoded.image.width() >= 300,
            "双页宽度应接近目标: {}",
            decoded.image.width()
        );
        assert!(
            decoded.image.height() <= 240,
            "高度不应超过目标: {}",
            decoded.image.height()
        );
    }

    #[test]
    fn protocol_reports_missing_session_as_404() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, _key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);
        let (status, _content_type, body) =
            comic_desktop::protocol::respond("comic://page/f:deadbeef:12/1?w=64&h=96", &renderer);
        assert_eq!(status, 404);
        assert!(!body.is_empty(), "应返回错误说明");
    }

    #[test]
    fn renders_webtoon_slice_at_requested_size() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);
        // 条漫切片（READ-28）：1600×2048 输出 = 源图 800 px 宽 × scale 2
        let slice = ComicUrl::parse(&format!(
            "comic://tile/{key}/1?x=0&y=0&w=1600&h=2048&scale=2&q=80"
        ))
        .expect("解析");
        let rendered = renderer.render(&slice).expect("切片应能渲染");
        let decoded = comic_imaging::decode(&rendered.bytes).expect("应能解码");
        assert_eq!(
            (decoded.image.width(), decoded.image.height()),
            (1600, 2048),
            "切片交付尺寸应与请求一致（条漫按宽度适配）"
        );
        // 同一页的第二片应复用已解码源图（READ-28：不逐片重解码）
        let next = ComicUrl::parse(&format!(
            "comic://tile/{key}/1?x=0&y=2048&w=1600&h=2048&scale=2&q=80"
        ))
        .expect("解析");
        renderer.render(&next).expect("第二片应能渲染");
        let (decoded_bytes, capacity, entries) = renderer.decoded_cache_stats();
        assert_eq!(entries, 1, "同页只应缓存一份源图");
        assert!(decoded_bytes > 0 && decoded_bytes <= capacity);
    }

    #[test]
    #[ignore = "800×25000 长样本较慢；手动跑 --ignored 验证 READ-28 验收样本"]
    fn slices_the_800x25000_acceptance_sample() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = crate::test_support::write_cbz(dir.path(), "webtoon.cbz", 1, 800, 25000);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = Arc::new(SessionManager::new(store));
        let opened = manager.open(&path, None).expect("打开长图");
        let renderer = ReaderRenderer::new(manager, 768, None);

        // 首/中/末切片都要按请求尺寸交付（末片 25 片中的最后一片 2096 px 高）
        for (y, height) in [(0_u32, 2048_u32), (10240, 2048), (47904, 2096)] {
            let url = ComicUrl::parse(&format!(
                "comic://tile/{}/1?x=0&y={y}&w=1600&h={height}&scale=2&q=80",
                opened.key
            ))
            .expect("解析");
            let rendered = renderer.render(&url).expect("长图切片应能渲染");
            let decoded = comic_imaging::decode(&rendered.bytes).expect("应能解码");
            assert_eq!(
                (decoded.image.width(), decoded.image.height()),
                (1600, height),
                "y={y} 的切片尺寸异常"
            );
        }
        let (decoded_bytes, capacity, entries) = renderer.decoded_cache_stats();
        assert_eq!(entries, 1, "25 片长图只应缓存一份 800×25000 源图");
        assert!(
            decoded_bytes > 0 && decoded_bytes <= capacity,
            "解码缓存占用应在预算内：{decoded_bytes}/{capacity}"
        );
    }

    #[test]
    fn renders_tile_region_with_clamping() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);
        let tile =
            ComicUrl::parse(&format!("comic://tile/{key}/1?x=0&y=0&w=64&h=64")).expect("解析");
        let rendered = renderer.render(&tile).expect("瓦片应能渲染");
        let decoded = comic_imaging::decode(&rendered.bytes).expect("应能解码");
        assert_eq!((decoded.image.width(), decoded.image.height()), (64, 64));

        // 越界坐标应被钳制而不是报错
        let edge = ComicUrl::parse(&format!("comic://tile/{key}/1?x=9999&y=9999&w=64&h=64"))
            .expect("解析");
        assert!(renderer.render(&edge).is_ok());
    }

    #[test]
    fn thumb_reports_not_implemented() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);
        let thumb = ComicUrl::parse(&format!("comic://thumb/{key}?w=64&h=96")).expect("解析");
        assert!(
            matches!(renderer.render(&thumb), Err(RenderError::Failed(message)) if message.contains("缩略图"))
        );
    }

    #[test]
    fn scaling_algorithm_changes_delivered_bytes() {
        // M4-12：`algo=` 切换缩放算法后同一页的字节不同（缓存键也随之不同）
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768, None);
        let lanczos = ComicUrl::parse(&format!("comic://page/{key}/2?w=80&h=120&algo=lanczos3"))
            .expect("解析");
        let nearest = ComicUrl::parse(&format!("comic://page/{key}/2?w=80&h=120&algo=nearest"))
            .expect("解析");
        let a = renderer.render(&lanczos).expect("lanczos 渲染");
        let b = renderer.render(&nearest).expect("nearest 渲染");
        assert_ne!(a.bytes, b.bytes, "不同缩放算法应产生不同像素");
        assert_ne!(lanczos.to_cache_key(), nearest.to_cache_key());
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;
    use comic_reader_core::ReaderStateStore;

    fn renderer() -> ReaderRenderer {
        renderer_with_budget(768)
    }

    fn renderer_with_budget(memory_budget_mb: u64) -> ReaderRenderer {
        let store = std::sync::Arc::new(ReaderStateStore::in_memory().expect("状态库"));
        ReaderRenderer::new(
            std::sync::Arc::new(SessionManager::new(store)),
            memory_budget_mb,
            None,
        )
    }

    #[test]
    fn cache_budget_scales_with_memory_setting() {
        assert_eq!(delivery_cache_capacity_bytes(768), 192 * 1024 * 1024);
        assert_eq!(
            delivery_cache_capacity_bytes(64),
            32 * 1024 * 1024,
            "下限 32MB"
        );
        assert_eq!(
            delivery_cache_capacity_bytes(8_192),
            256 * 1024 * 1024,
            "上限 256MB"
        );
    }

    #[test]
    fn memory_info_reports_usage_and_clear_releases_it() {
        let renderer = renderer();
        let rendered = RenderedBytes {
            bytes: vec![0_u8; 1024],
            content_type: "image/jpeg".to_string(),
        };
        renderer.cache_put("comic://page/x/1", &rendered);
        let info = renderer.memory_info();
        assert_eq!(info.cache_bytes, 1024);
        assert_eq!(info.entries, 1);
        assert!(!info.degraded, "远低于预算时不应标记为降级");

        assert_eq!(renderer.clear_cache(), 1);
        assert_eq!(renderer.memory_info().cache_bytes, 0);
    }

    #[test]
    fn reports_degraded_when_usage_crosses_eighty_percent() {
        let renderer = renderer();
        // 用小预算构造降级：直接放一条超过 80% 预算的图片
        let capacity = renderer.memory_info().capacity_bytes;
        let rendered = RenderedBytes {
            bytes: vec![0_u8; capacity * 4 / 5 + 1],
            content_type: "image/jpeg".to_string(),
        };
        renderer.cache_put("comic://spread/x/1/2", &rendered);
        assert!(renderer.memory_info().degraded, "≥80% 预算应提示降级");
    }

    #[test]
    fn decoded_cache_filling_up_does_not_pause_prefetch() {
        // 回归（2026-09-27）：大页漫画（单页 RGBA 36 MB）一开就填满解码 LRU，
        // 但它自淘汰；若据此暂停预取，翻页会重新变成冷启动。
        // 小内存预算 → 解码缓存下限 64 MB：一张 3900×3900 的 RGBA（约 58 MB）就能顶到 90%
        let renderer = renderer_with_budget(128);
        let cache = SessionDecodedCache {
            key: "k",
            cache: &renderer.decoded,
        };
        cache.put(1, std::sync::Arc::new(DecodedPage::new(3900, 3900)));
        let (decoded_bytes, decoded_capacity, _) = renderer.decoded_cache_stats();
        assert!(
            decoded_bytes * 5 >= decoded_capacity * 4,
            "样本应把解码缓存顶到 ≥80%：{decoded_bytes}/{decoded_capacity}"
        );
        assert!(
            !renderer.memory_info().degraded,
            "解码缓存占满不是降级信号（不应暂停预取）"
        );
    }

    #[test]
    fn corrupt_page_is_reported_and_can_be_skipped() {
        // READ-30 验收：损坏页不崩溃、登记问题、跳过后交付占位图并继续读下一页
        let dir = tempfile::tempdir().expect("tempdir");
        let path = crate::test_support::write_corrupt_cbz(dir.path(), "corrupt.cbz", 4, 2, 60, 80);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = Arc::new(SessionManager::new(store));
        let opened = manager.open(&path, None).expect("打开损坏样本");
        let renderer = ReaderRenderer::new(Arc::clone(&manager), 768, None);

        let good =
            ComicUrl::parse(&format!("comic://page/{}/1?w=60&h=80", opened.key)).expect("解析");
        assert!(renderer.render(&good).is_ok(), "正常页应能渲染");

        let bad =
            ComicUrl::parse(&format!("comic://page/{}/2?w=60&h=80", opened.key)).expect("解析");
        assert!(renderer.render(&bad).is_err(), "损坏页应返回错误而不是崩溃");
        let problems = manager.problems(&opened.session_id).expect("问题清单");
        assert_eq!(problems.len(), 1, "应登记一条问题：{problems:?}");
        assert_eq!(problems[0].page, 2);
        assert!(!problems[0].skipped, "刚报错时还没跳过");

        assert_eq!(
            manager.skip_problem(&opened.session_id, 2).expect("跳过"),
            Some(3)
        );
        let placeholder = renderer.render(&bad).expect("跳过页应交付占位图");
        assert_eq!(placeholder.content_type, "image/png");
        assert_eq!(placeholder.bytes, PLACEHOLDER_PNG.to_vec());

        let next =
            ComicUrl::parse(&format!("comic://page/{}/3?w=60&h=80", opened.key)).expect("解析");
        assert!(renderer.render(&next).is_ok(), "跳过后应能继续读下一页");
    }

    #[test]
    #[ignore = "需要真实样本：COMIC_PERF_ARCHIVE=<zip 路径> cargo test -p comic-reader --release -- --ignored --nocapture heavy_archive"]
    fn heavy_archive_render_timings() {
        // 真实大文件性能探针（2026-09-27 翻页/全屏卡顿排查用）：
        // 冷启动 = 解码 + 合成 + 缩放 + 编码；同 URL = 交付缓存；换尺寸 = 只重做合成 + 缩放 + 编码。
        let path =
            std::env::var("COMIC_PERF_ARCHIVE").expect("需要 COMIC_PERF_ARCHIVE 指向真实漫画文件");
        // 先把系统图像框架的首次初始化（~1s）付掉，测出来的才是真实翻页耗时
        comic_imaging::prewarm_native_codecs();
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = Arc::new(SessionManager::new(store));
        let opened = manager
            .open(std::path::Path::new(&path), None)
            .expect("打开样本");
        let renderer = ReaderRenderer::new(Arc::clone(&manager), 768, None);

        let render_ms = |url: &str| -> (u128, usize) {
            let parsed = ComicUrl::parse(url).expect("解析 URL");
            let started = std::time::Instant::now();
            let rendered = renderer.render(&parsed).expect("渲染");
            (started.elapsed().as_millis(), rendered.bytes.len())
        };

        let key = &opened.key;
        let (cold, cold_bytes) = render_ms(&format!(
            "comic://page/{key}/2?w=3840&h=2048&fit=contain&q=88"
        ));
        let (warm, _) = render_ms(&format!(
            "comic://page/{key}/2?w=3840&h=2048&fit=contain&q=88"
        ));
        let (resized, resized_bytes) = render_ms(&format!(
            "comic://page/{key}/2?w=3840&h=2304&fit=contain&q=88"
        ));
        let (spread_cold, spread_bytes) = render_ms(&format!(
            "comic://spread/{key}/2/3?w=3840&h=2048&fit=contain&q=88"
        ));
        let (spread_warm, _) = render_ms(&format!(
            "comic://spread/{key}/2/3?w=3840&h=2048&fit=contain&q=88"
        ));
        let (spread_resized, spread_resized_bytes) = render_ms(&format!(
            "comic://spread/{key}/2/3?w=3840&h=2304&fit=contain&q=88"
        ));
        let (decoded_bytes, _, decoded_entries) = renderer.decoded_cache_stats();

        // 快速翻页场景：连翻 8 屏（每屏都是冷解码，等价于用户连翻到没缓存的地方），
        // 再回翻同一批（交付缓存命中）。前端现在保证预取不会和当前屏并行，所以这里的
        // 「单屏冷渲染」就是翻页时用户能感受到的等待时间。
        let flip_starts: Vec<u32> = (2..=16).step_by(2).collect();
        let mut flip_cold: Vec<u128> = Vec::new();
        for start in &flip_starts {
            let (ms, _) = render_ms(&format!(
                "comic://spread/{key}/{start}/{}?w=3840&h=2048&fit=contain&q=88",
                start + 1
            ));
            flip_cold.push(ms);
        }
        let mut flip_back: Vec<u128> = Vec::new();
        for start in &flip_starts {
            let (ms, _) = render_ms(&format!(
                "comic://spread/{key}/{start}/{}?w=3840&h=2048&fit=contain&q=88",
                start + 1
            ));
            flip_back.push(ms);
        }
        let cold_avg = flip_cold.iter().sum::<u128>() / flip_cold.len() as u128;
        let back_avg = flip_back.iter().sum::<u128>() / flip_back.len() as u128;

        println!(
            "单页 冷={cold}ms（{}KB） 同URL={warm}ms 换尺寸={resized}ms（{}KB）\n\
             跨页 冷={spread_cold}ms（{}KB） 同URL={spread_warm}ms 换尺寸={spread_resized}ms（{}KB）\n\
             连翻 8 屏 冷渲染平均={cold_avg}ms（{}） 回翻平均={back_avg}ms\n\
             解码缓存 {decoded_entries} 项 / {decoded_bytes} B",
            cold_bytes / 1024,
            resized_bytes / 1024,
            spread_bytes / 1024,
            spread_resized_bytes / 1024,
            flip_cold
                .iter()
                .map(|ms| ms.to_string())
                .collect::<Vec<_>>()
                .join("/"),
        );
    }

    #[test]
    #[ignore = "4K 页样本较慢；手动跑 --ignored 验证 M4-12 验收（内存峰值 ≥20% 下降）"]
    fn low_performance_reduces_delivery_bytes_on_4k_page() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = crate::test_support::write_cbz(dir.path(), "4k.cbz", 1, 4000, 6000);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = Arc::new(SessionManager::new(store));
        let opened = manager.open(&path, None).expect("打开 4K 页");
        let renderer = ReaderRenderer::new(manager, 768, None);

        let normal =
            ComicUrl::parse(&format!("comic://page/{}/1?w=1600&h=2400", opened.key)).expect("解析");
        let low =
            ComicUrl::parse(&format!("comic://page/{}/1?w=1120&h=1680", opened.key)).expect("解析");
        let normal_bytes = renderer.render(&normal).expect("常规交付").bytes.len();
        let low_bytes = renderer.render(&low).expect("低性能交付").bytes.len();
        println!("4K 页交付字节：常规 {normal_bytes} / 低性能 {low_bytes}");
        assert!(
            low_bytes * 100 <= normal_bytes * 80,
            "低性能模式交付体积应下降 ≥20%：{normal_bytes} → {low_bytes}"
        );
    }
}
