//! `comic://` 渲染器：把协议请求接到 `comic-reader-core` 的会话与渲染管线。

use std::sync::Arc;

use comic_desktop::protocol::url::{ComicUrl, FitMode as UrlFitMode, OutputFormat as UrlFormat};
use comic_desktop::protocol::{PLACEHOLDER_PNG, PageRenderer, RenderError, RenderedBytes};
use comic_imaging::{Filters, FitMode, OutputFormat, Rotation};
use comic_reader_core::{
    PageRenderRequest, SessionManager, render_page, render_spread, render_tile,
};

pub struct ReaderRenderer {
    manager: Arc<SessionManager>,
}

impl ReaderRenderer {
    pub fn new(manager: Arc<SessionManager>) -> Self {
        Self { manager }
    }
}

impl PageRenderer for ReaderRenderer {
    fn render(&self, url: &ComicUrl) -> Result<RenderedBytes, RenderError> {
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
                    rotation: Rotation::None,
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
                    rotation: Rotation::None,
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
                    rotation: Rotation::None,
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
        let renderer = ReaderRenderer::new(manager);

        let url = ComicUrl::parse(&format!("comic://page/{key}/2?w=80&h=120")).expect("解析");
        let rendered = renderer.render(&url).expect("渲染");
        assert_eq!(rendered.content_type, "image/jpeg");
        assert_eq!(&rendered.bytes[..3], &[0xff, 0xd8, 0xff], "应为 JPEG");
    }

    #[test]
    fn renders_spread_request() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager);

        let url = ComicUrl::parse(&format!("comic://spread/{key}/2/3?w=320&h=240")).expect("解析");
        let rendered = renderer.render(&url).expect("渲染");
        assert!(!rendered.bytes.is_empty());
        assert_eq!(rendered.content_type, "image/jpeg");
    }

    #[test]
    fn unknown_session_maps_to_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, _key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager);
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
        let renderer = ReaderRenderer::new(manager);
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
        let renderer = ReaderRenderer::new(manager);
        let (status, _content_type, body) =
            comic_desktop::protocol::respond("comic://page/f:deadbeef:12/1?w=64&h=96", &renderer);
        assert_eq!(status, 404);
        assert!(!body.is_empty(), "应返回错误说明");
    }

    #[test]
    fn renders_tile_region_with_clamping() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (manager, key) = manager_with_session(dir.path());
        let renderer = ReaderRenderer::new(manager);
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
        let renderer = ReaderRenderer::new(manager);
        let thumb = ComicUrl::parse(&format!("comic://thumb/{key}?w=64&h=96")).expect("解析");
        assert!(
            matches!(renderer.render(&thumb), Err(RenderError::Failed(message)) if message.contains("缩略图"))
        );
    }
}
