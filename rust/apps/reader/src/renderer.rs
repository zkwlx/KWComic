//! `comic://` 渲染器：把协议请求接到 `comic-reader-core` 的会话与渲染管线。

use std::sync::Arc;

use comic_desktop::protocol::url::{ComicUrl, FitMode as UrlFitMode, OutputFormat as UrlFormat};
use comic_desktop::protocol::{PLACEHOLDER_PNG, PageRenderer, RenderError, RenderedBytes};
use comic_imaging::{Filters, FitMode, OutputFormat, Rotation};
use comic_reader_core::{
    PageRenderRequest, SessionManager, render_page, render_spread, render_tile,
};

/// 交付缓存的内存占用快照（供 M2-15 的内存压力提示使用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererMemory {
    pub cache_bytes: usize,
    pub capacity_bytes: usize,
    pub entries: usize,
    /// 占用 ≥ 80% 预算（或预算被调小）时为 true：界面提示并暂停预取。
    pub degraded: bool,
}

pub struct ReaderRenderer {
    manager: Arc<SessionManager>,
    /// 已交付图片的字节缓存（键 = 完整 `comic://` URL）。
    /// 目的：翻回上一屏、预取后再次请求同一屏时直接命中，避免每页重解码 + 重编码（实测单页 3.6–4.6s）。
    /// 按**字节预算**淘汰（docs/04 第 7 节），预算默认取内存预算的 1/4。
    cache: std::sync::Mutex<CacheState>,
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

impl ReaderRenderer {
    pub fn new(manager: Arc<SessionManager>, memory_budget_mb: u64) -> Self {
        Self {
            manager,
            cache: std::sync::Mutex::new(CacheState::new(delivery_cache_capacity_bytes(
                memory_budget_mb,
            ))),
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
        RendererMemory {
            cache_bytes: used_bytes,
            capacity_bytes,
            entries,
            degraded: capacity_bytes > 0 && used_bytes * 5 >= capacity_bytes * 4,
        }
    }

    /// 释放交付缓存（内存压力下的“立即降级”动作）。
    pub fn clear_cache(&self) -> usize {
        let Ok(mut cache) = self.cache.lock() else {
            return 0;
        };
        let (_, _, entries) = cache.stats();
        cache.clear();
        entries
    }
}

impl PageRenderer for ReaderRenderer {
    fn render(&self, url: &ComicUrl) -> Result<RenderedBytes, RenderError> {
        let key = url.to_cache_key();
        if let Some(hit) = self.cache_get(&key) {
            tracing::debug!(url = %key, "comic:// 命中缓存");
            return Ok(hit);
        }
        let rendered = self.render_uncached(url)?;
        self.cache_put(&key, &rendered);
        Ok(rendered)
    }
}

impl ReaderRenderer {
    fn render_uncached(&self, url: &ComicUrl) -> Result<RenderedBytes, RenderError> {
        match url {
            ComicUrl::Ping => Ok(RenderedBytes {
                bytes: PLACEHOLDER_PNG.to_vec(),
                content_type: "image/png".to_string(),
            }),
            ComicUrl::Page(page) => {
                let session = self
                    .manager
                    .session_by_key(page.key.as_str())
                    .map_err(|err| RenderError::NotFound(err.to_string()))?;
                let guard = session
                    .lock()
                    .map_err(|_| RenderError::Failed("会话锁失效".to_string()))?;
                let request = PageRenderRequest {
                    target: (page.size.width, page.size.height),
                    fit: convert_fit(page.fit),
                    zoom: 1.0,
                    filters: convert_filters(page.filters),
                    rotation: convert_rotation(page.rotation),
                    quality: page.quality,
                    format: convert_format(page.format),
                    gap: 8,
                };
                let rendered = render_page(&guard, page.page, &request)
                    .map_err(|err| RenderError::Failed(err.to_string()))?;
                Ok(RenderedBytes {
                    bytes: rendered.bytes,
                    content_type: rendered.content_type,
                })
            }
            ComicUrl::Spread(spread) => {
                let session = self
                    .manager
                    .session_by_key(spread.key.as_str())
                    .map_err(|err| RenderError::NotFound(err.to_string()))?;
                let guard = session
                    .lock()
                    .map_err(|_| RenderError::Failed("会话锁失效".to_string()))?;
                let request = PageRenderRequest {
                    target: (spread.size.width, spread.size.height),
                    fit: FitMode::Contain,
                    zoom: 1.0,
                    filters: convert_filters(spread.filters),
                    rotation: convert_rotation(spread.rotation),
                    quality: spread.quality,
                    format: OutputFormat::Auto,
                    gap: 8,
                };
                let rendered = render_spread(&guard, &[spread.left, spread.right], &request)
                    .map_err(|err| RenderError::Failed(err.to_string()))?;
                Ok(RenderedBytes {
                    bytes: rendered.bytes,
                    content_type: rendered.content_type,
                })
            }
            ComicUrl::Thumb(_) => Err(RenderError::Failed(
                "缩略图导航在 M4 提供（docs/06 READ-13）".to_string(),
            )),
            ComicUrl::Tile(tile) => {
                let session = self
                    .manager
                    .session_by_key(tile.key.as_str())
                    .map_err(|err| RenderError::NotFound(err.to_string()))?;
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
                };
                let rendered = render_tile(
                    &guard,
                    tile.page,
                    (tile.x, tile.y, tile.size.width, tile.size.height),
                    tile.scale,
                    &request,
                )
                .map_err(|err| RenderError::Failed(err.to_string()))?;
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
        let renderer = ReaderRenderer::new(manager, 768);

        let url = ComicUrl::parse(&format!("comic://page/{key}/2?w=80&h=120")).expect("解析");
        let rendered = renderer.render(&url).expect("渲染");
        assert_eq!(rendered.content_type, "image/jpeg");
        assert_eq!(&rendered.bytes[..3], &[0xff, 0xd8, 0xff], "应为 JPEG");
    }

    #[test]
    fn renders_spread_request() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768);

        let url = ComicUrl::parse(&format!("comic://spread/{key}/2/3?w=320&h=240")).expect("解析");
        let rendered = renderer.render(&url).expect("渲染");
        assert!(!rendered.bytes.is_empty());
        assert_eq!(rendered.content_type, "image/jpeg");
    }

    #[test]
    fn unknown_session_maps_to_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, _key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768);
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
        let renderer = ReaderRenderer::new(manager, 768);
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
        let renderer = ReaderRenderer::new(manager, 768);
        let (status, _content_type, body) =
            comic_desktop::protocol::respond("comic://page/f:deadbeef:12/1?w=64&h=96", &renderer);
        assert_eq!(status, 404);
        assert!(!body.is_empty(), "应返回错误说明");
    }

    #[test]
    fn renders_tile_region_with_clamping() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager, 768);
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
        let renderer = ReaderRenderer::new(manager, 768);
        let thumb = ComicUrl::parse(&format!("comic://thumb/{key}?w=64&h=96")).expect("解析");
        assert!(
            matches!(renderer.render(&thumb), Err(RenderError::Failed(message)) if message.contains("缩略图"))
        );
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;
    use comic_reader_core::ReaderStateStore;

    fn renderer() -> ReaderRenderer {
        let store = std::sync::Arc::new(ReaderStateStore::in_memory().expect("状态库"));
        ReaderRenderer::new(std::sync::Arc::new(SessionManager::new(store)), 768)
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
}
