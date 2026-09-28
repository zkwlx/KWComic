//! 页面渲染：把归档中的页字节经图像管线交付为可直接显示的图片。

use std::sync::Arc;

use comic_imaging::{
    DeliveryMode, Filters, FitMode, MAX_DIMENSION, MAX_PIXELS, OutputFormat, ResizeAlgorithm,
    Rotation, compose_horizontal, encode_image, fit_size, resize_to,
};

use crate::error::ReaderError;
use crate::layout::ReadingDirection;
use crate::session::ReaderSession;
use comic_archive::PageSource;

/// 解码后的页面位图（RGBA8）：条漫切片在调用方缓存后复用（READ-28）。
pub type DecodedPage = image::RgbaImage;

/// 已解码源图缓存：把「一页解码一次」的结果在多次渲染之间复用（READ-28）。
///
/// 阅读器应用在交付层实现它（按 `comicKey:page` 做 LRU），核心层只按页码读写：
/// 命中就不解码；未命中时核心先解码、再回填——解码期间不持有实现方的锁，
/// 否则多个渲染线程会排队等同一把锁。
pub trait DecodedPageCache: Send + Sync {
    fn get(&self, page: u32) -> Option<Arc<DecodedPage>>;
    fn put(&self, page: u32, image: Arc<DecodedPage>);
}

/// 不使用缓存的实现（单次渲染、测试与不关心复用率的调用方）。
pub struct NoDecodedPageCache;

impl DecodedPageCache for NoDecodedPageCache {
    fn get(&self, _page: u32) -> Option<Arc<DecodedPage>> {
        None
    }

    fn put(&self, _page: u32, _image: Arc<DecodedPage>) {}
}

/// 单页交付计划：先读文件头判断，避免「本来可以原样交付」的页面白白解码。
#[derive(Debug, Clone, PartialEq)]
pub enum PageDelivery {
    /// 视口不小于源图：原样交付字节，不需要解码与编码。
    Raw(Rendered),
    /// 需要解码后缩放/编码；调用方可用 [`DecodedPageCache`] 取已解码源图。
    Decode,
}

/// 单次渲染请求。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageRenderRequest {
    pub target: (u32, u32),
    pub fit: FitMode,
    pub zoom: f32,
    pub filters: Filters,
    pub rotation: Rotation,
    pub quality: u8,
    pub format: OutputFormat,
    /// 双页合成时的页间间距（像素）。
    pub gap: u32,
    /// 缩放算法（设置 `image.scaling`，默认 Lanczos3）。
    pub algorithm: ResizeAlgorithm,
}

impl Default for PageRenderRequest {
    fn default() -> Self {
        Self {
            target: (1600, 2400),
            fit: FitMode::Contain,
            zoom: 1.0,
            filters: Filters::NONE,
            rotation: Rotation::None,
            quality: 88,
            format: OutputFormat::Auto,
            gap: 8,
            algorithm: ResizeAlgorithm::Lanczos3,
        }
    }
}

/// 渲染结果。
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub width: u32,
    pub height: u32,
    pub mode: DeliveryMode,
}

/// 渲染需要的最小会话视图：只带页来源与页数。
///
/// 有了它，渲染方可以先克隆出页来源、释放会话锁，再解码与编码
/// （`apps/reader` 的 `comic://` 处理器就是这么做的——早前整个渲染都持有会话锁，
/// 快速翻页要排队等前面的预取渲染完成）。
pub struct RenderTarget<'a> {
    pub source: &'a dyn PageSource,
    pub page_count: u32,
    /// 阅读方向：跨页时决定第一页在左还是右。
    pub direction: ReadingDirection,
}

impl ReaderSession {
    /// 会话 → 渲染视图（不复制像素数据，只借用页来源）。
    pub fn render_target(&self) -> RenderTarget<'_> {
        RenderTarget {
            source: self.source.as_ref(),
            page_count: self.page_count,
            direction: self.state.layout.direction,
        }
    }
}

/// 渲染单页（页码 1 起）。
pub fn render_page(
    session: &ReaderSession,
    page: u32,
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    render_page_on(&session.render_target(), page, request)
}

/// 渲染单页（不依赖整个会话：调用方先把页来源取出来，渲染期间不持锁）。
pub fn render_page_on(
    target: &RenderTarget<'_>,
    page: u32,
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    render_page_cached(target, page, request, &NoDecodedPageCache)
}

/// 渲染单页，命中 [`DecodedPageCache`] 时跳过解码（READ-28）。
///
/// 交付缓存以完整 URL（含目标像素）为键，窗口尺寸一变就会全部失效；
/// 解码缓存与尺寸无关，重新渲染同一页只需合成/缩放/编码。
pub fn render_page_cached(
    target: &RenderTarget<'_>,
    page: u32,
    request: &PageRenderRequest,
    cache: &dyn DecodedPageCache,
) -> Result<Rendered, ReaderError> {
    if page == 0 || page > target.page_count {
        return Err(ReaderError::PageOutOfRange {
            page,
            page_count: target.page_count,
        });
    }
    let bytes = target.source.read_page((page - 1) as usize)?;
    match plan_page_delivery(&bytes, request)? {
        PageDelivery::Raw(rendered) => Ok(rendered),
        PageDelivery::Decode => {
            let image = decoded_page_cached(page, || decode_page_bytes(&bytes), cache)?;
            render_page_from_image(&image, request)
        }
    }
}

/// 单页交付计划：直通（原样交付）还是需要解码。
///
/// 整图缩放沿用 `docs/04` 第 5.1 节的 12000 单边上限；超长页要走 `comic://tile`。
pub fn plan_page_delivery(
    bytes: &[u8],
    request: &PageRenderRequest,
) -> Result<PageDelivery, ReaderError> {
    let dimensions = comic_imaging::probe_dimensions(bytes).ok_or_else(|| {
        ReaderError::Imaging(comic_imaging::ImagingError::Decode(
            "无法识别的图片格式".to_string(),
        ))
    })?;
    let options = options_from(request);
    if comic_imaging::plan_delivery(dimensions, &options) == DeliveryMode::Passthrough {
        let outcome = comic_imaging::render(bytes, &options)?;
        return Ok(PageDelivery::Raw(Rendered {
            bytes: outcome.bytes,
            content_type: outcome.format.content_type().to_string(),
            width: outcome.width,
            height: outcome.height,
            mode: outcome.mode,
        }));
    }
    let pixels = u64::from(dimensions.0) * u64::from(dimensions.1);
    if dimensions.0 > MAX_DIMENSION || dimensions.1 > MAX_DIMENSION || pixels > MAX_PIXELS {
        return Err(ReaderError::Imaging(
            comic_imaging::ImagingError::TooLarge {
                size: pixels,
                limit: MAX_PIXELS,
            },
        ));
    }
    Ok(PageDelivery::Decode)
}

/// 解码跨页的 1–2 页：两页互不依赖，可并行解码（前端保证当前屏渲染时线程池是空闲的）。
///
/// 解码是冷交付的大头（2560×3560 的 WebP 一页 100–200 ms）；并行后两页≈单页耗时，
/// 前提是这一屏独占渲染 worker（见 App 的预取调度）。
fn decode_spread_pages(
    target: &RenderTarget<'_>,
    pages: &[u32],
    request: &PageRenderRequest,
    cache: &dyn DecodedPageCache,
) -> Result<Vec<Arc<DecodedPage>>, ReaderError> {
    let decode_one = |page: u32| -> Result<Arc<DecodedPage>, ReaderError> {
        let bytes = target.source.read_page((page - 1) as usize)?;
        // 跨页必须合成，没有直通快路径；单边上限与整图缩放一致（docs/04 第 5.1 节）
        plan_page_delivery(&bytes, request)?;
        decoded_page_cached(page, || decode_page_bytes(&bytes), cache)
    };
    let [first, second] = match pages {
        [first, second] => [*first, *second],
        [only] => return Ok(vec![decode_one(*only)?]),
        _ => {
            return Err(ReaderError::PageOutOfRange {
                page: pages.first().copied().unwrap_or(0),
                page_count: target.page_count,
            });
        }
    };
    std::thread::scope(|scope| {
        let a = scope.spawn(|| decode_one(first));
        let b = scope.spawn(|| decode_one(second));
        let first = match a.join() {
            Ok(result) => result?,
            Err(_) => return Err(ReaderError::State("解码线程异常退出".to_string())),
        };
        let second = match b.join() {
            Ok(result) => result?,
            Err(_) => return Err(ReaderError::State("解码线程异常退出".to_string())),
        };
        Ok(vec![first, second])
    })
}

/// 取已解码源图：命中缓存直接复用，否则解码后回填。
///
/// 解码发生在 `cache` 之外：缓存实现（阅读器应用）内部是互斥锁，
/// 在锁内解码会让多个渲染线程串行化。
pub fn decoded_page_cached(
    page: u32,
    decode: impl FnOnce() -> Result<DecodedPage, ReaderError>,
    cache: &dyn DecodedPageCache,
) -> Result<Arc<DecodedPage>, ReaderError> {
    if let Some(hit) = cache.get(page) {
        return Ok(hit);
    }
    let image = Arc::new(decode()?);
    cache.put(page, Arc::clone(&image));
    Ok(image)
}

/// 从已解码源图渲染单页（缩放/滤镜/旋转/编码）。
pub fn render_page_from_image(
    image: &DecodedPage,
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    render_decoded_images(
        &[image],
        ReadingDirection::LeftToRight,
        request,
        DeliveryMode::Resize,
    )
}

/// 渲染瓦片：从原始像素中裁出指定区域并按目标尺寸输出（见 `docs/04` 第 6 节）。
///
/// `region` 为缩放后坐标系中的 `(x, y, width, height)`，`scale` 为相对原始像素的比例。
pub fn render_tile(
    session: &ReaderSession,
    page: u32,
    region: (u32, u32, u32, u32),
    scale: f32,
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    let image = decode_page_image(session, page)?;
    render_tile_from_image(&image, region, scale, request)
}

/// 解码一页原始像素（条漫切片调用方可缓存后复用，见 READ-28）。
///
/// 用 [`comic_imaging::decode_wide`]：长条页单边可超过 12000，像素上限不变。
pub fn decode_page_image(session: &ReaderSession, page: u32) -> Result<DecodedPage, ReaderError> {
    if page == 0 || page > session.page_count {
        return Err(ReaderError::PageOutOfRange {
            page,
            page_count: session.page_count,
        });
    }
    let bytes = session.source.read_page((page - 1) as usize)?;
    decode_page_bytes(&bytes)
}

/// 解码页字节（含 EXIF 方向烘焙）。
///
/// 方向在解码时一次性写入像素：解码结果被缓存后，单页/跨页/切片三条渲染路径
/// 看到的是同一份像素，避免「缓存里存的是未旋转的源图、某条路径忘了应用 EXIF」。
pub fn decode_page_bytes(bytes: &[u8]) -> Result<DecodedPage, ReaderError> {
    let decoded = comic_imaging::decode_wide(bytes)?;
    if decoded.rotation == Rotation::None {
        return Ok(decoded.image);
    }
    Ok(comic_imaging::apply_rotation(
        &decoded.image,
        decoded.rotation,
    ))
}

/// 从已解码的源图渲染瓦片（`region`/`scale` 语义同 [`render_tile`]）。
pub fn render_tile_from_image(
    image: &DecodedPage,
    region: (u32, u32, u32, u32),
    scale: f32,
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    // 需要滤镜/旋转时才复制源图；否则直接在缓存的源图上裁剪（READ-28 切片复用）
    let transformed = if request.filters.is_none() && request.rotation == Rotation::None {
        None
    } else {
        let mut working = image.clone();
        if !request.filters.is_none() {
            comic_imaging::apply_filters(&mut working, &request.filters);
        }
        let working = if request.rotation != Rotation::None {
            comic_imaging::apply_rotation(&working, request.rotation)
        } else {
            working
        };
        Some(working)
    };
    let image = transformed.as_ref().unwrap_or(image);

    let scale = if scale <= 0.0 { 1.0 } else { scale };
    let (x, y, width, height) = region;
    let src_x = ((x as f32) / scale).round().max(0.0) as u32;
    let src_y = ((y as f32) / scale).round().max(0.0) as u32;
    let src_w = ((width as f32) / scale).round().max(1.0) as u32;
    let src_h = ((height as f32) / scale).round().max(1.0) as u32;

    let src_x = src_x.min(image.width().saturating_sub(1));
    let src_y = src_y.min(image.height().saturating_sub(1));
    let src_w = src_w.min(image.width() - src_x).max(1);
    let src_h = src_h.min(image.height() - src_y).max(1);

    let cropped = image::imageops::crop_imm(image, src_x, src_y, src_w, src_h).to_image();
    let resized = if (src_w, src_h) != (width.max(1), height.max(1)) {
        resize_to(&cropped, (width.max(1), height.max(1)), request.algorithm)?
    } else {
        cropped
    };

    let format = match request.format {
        OutputFormat::Auto => {
            if comic_imaging::has_alpha(&resized) {
                OutputFormat::Png
            } else {
                OutputFormat::Jpeg
            }
        }
        explicit => explicit,
    };
    let bytes = encode_image(&resized, format, request.quality)?;
    Ok(Rendered {
        bytes,
        content_type: format.content_type().to_string(),
        width: resized.width(),
        height: resized.height(),
        mode: DeliveryMode::Tile,
    })
}

/// 渲染一个展开页（1–2 页；RTL 时自动交换左右）。
pub fn render_spread(
    session: &ReaderSession,
    pages: &[u32],
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    render_spread_on(&session.render_target(), pages, request)
}

/// 渲染一个展开页（同样不依赖整个会话，渲染期间不持锁）。
pub fn render_spread_on(
    target: &RenderTarget<'_>,
    pages: &[u32],
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    render_spread_cached(target, pages, request, &NoDecodedPageCache)
}

/// 渲染一个展开页，命中 [`DecodedPageCache`] 时跳过解码（READ-28）。
pub fn render_spread_cached(
    target: &RenderTarget<'_>,
    pages: &[u32],
    request: &PageRenderRequest,
    cache: &dyn DecodedPageCache,
) -> Result<Rendered, ReaderError> {
    if pages.is_empty() || pages.len() > 2 {
        return Err(ReaderError::PageOutOfRange {
            page: pages.first().copied().unwrap_or(0),
            page_count: target.page_count,
        });
    }
    for page in pages {
        if *page == 0 || *page > target.page_count {
            return Err(ReaderError::PageOutOfRange {
                page: *page,
                page_count: target.page_count,
            });
        }
    }

    let decode_started = std::time::Instant::now();
    let decoded = decode_spread_pages(target, pages, request, cache)?;
    let decode_ms = decode_started.elapsed().as_millis();
    let images: Vec<&DecodedPage> = decoded.iter().map(|image| &**image).collect();
    let rendered = render_decoded_images(&images, target.direction, request, DeliveryMode::Spread)?;
    tracing::debug!(
        decode_ms,
        compose_resize_ms = decode_started
            .elapsed()
            .as_millis()
            .saturating_sub(decode_ms),
        total_ms = decode_started.elapsed().as_millis(),
        source = format!("{}x{}", rendered.width, rendered.height),
        "spread 渲染耗时"
    );
    Ok(rendered)
}

/// 渲染一个展开页（已解码源图；RTL 时自动交换左右）。
pub fn render_spread_from_images(
    images: &[&DecodedPage],
    direction: ReadingDirection,
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    render_decoded_images(images, direction, request, DeliveryMode::Spread)
}

/// 合成 → 滤镜 → 旋转 → 缩放 → 编码（单页与跨页共用）。
fn render_decoded_images(
    images: &[&DecodedPage],
    direction: ReadingDirection,
    request: &PageRenderRequest,
    mode: DeliveryMode,
) -> Result<Rendered, ReaderError> {
    let composed = match images {
        [] => {
            return Err(ReaderError::PageOutOfRange {
                page: 0,
                page_count: 0,
            });
        }
        [only] => (*only).clone(),
        [first, second] => match direction {
            // LTR：第一页在左；RTL：第一页在右
            ReadingDirection::LeftToRight => {
                compose_horizontal(first, Some(second), request.gap, [0, 0, 0])
            }
            ReadingDirection::RightToLeft => {
                compose_horizontal(second, Some(first), request.gap, [0, 0, 0])
            }
        },
        _ => {
            return Err(ReaderError::PageOutOfRange {
                page: images.len() as u32,
                page_count: 2,
            });
        }
    };

    let mut image = composed;
    if !request.filters.is_none() {
        comic_imaging::apply_filters(&mut image, &request.filters);
    }
    if request.rotation != Rotation::None {
        image = comic_imaging::apply_rotation(&image, request.rotation);
    }

    let fit = fit_size(
        (image.width(), image.height()),
        request.target,
        request.fit,
        true,
    );
    if (image.width(), image.height()) != fit {
        image = resize_to(&image, fit, request.algorithm)?;
    }

    let format = match request.format {
        OutputFormat::Auto => {
            if comic_imaging::has_alpha(&image) {
                OutputFormat::Png
            } else {
                OutputFormat::Jpeg
            }
        }
        explicit => explicit,
    };
    let bytes = encode_image(&image, format, request.quality)?;
    Ok(Rendered {
        bytes,
        content_type: format.content_type().to_string(),
        width: image.width(),
        height: image.height(),
        mode,
    })
}

fn options_from(request: &PageRenderRequest) -> comic_imaging::RenderOptions {
    comic_imaging::RenderOptions {
        target: request.target,
        fit: request.fit,
        filters: request.filters,
        rotation: request.rotation,
        quality: request.quality,
        format: request.format,
        enlarge: true,
        allow_passthrough: true,
        zoom: request.zoom,
        algorithm: request.algorithm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{LayoutOptions, ReadingDirection};
    use crate::session::SessionManager;
    use crate::state_store::ReaderStateStore;
    use std::sync::Arc;

    struct Fixture {
        _dir: tempfile::TempDir,
        manager: SessionManager,
        opened: crate::session::OpenedComic,
    }

    /// 计数缓存：`decodes` 只在回填时 +1，用来断言「同一页只解码一次」。
    #[derive(Default)]
    struct CountingCache {
        entries: std::sync::Mutex<std::collections::HashMap<u32, Arc<DecodedPage>>>,
        decodes: std::sync::atomic::AtomicUsize,
    }

    impl CountingCache {
        fn decodes(&self) -> usize {
            self.decodes.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn entries(&self) -> usize {
            self.entries.lock().map(|map| map.len()).unwrap_or(0)
        }
    }

    impl DecodedPageCache for CountingCache {
        fn get(&self, page: u32) -> Option<Arc<DecodedPage>> {
            self.entries.lock().ok()?.get(&page).map(Arc::clone)
        }

        fn put(&self, page: u32, image: Arc<DecodedPage>) {
            if let Ok(mut entries) = self.entries.lock() {
                entries.insert(page, image);
                self.decodes
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    fn fixture(pages: u32) -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = crate::test_fixtures::write_cbz(dir.path(), "book.cbz", pages, 200, 300);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = SessionManager::new(store);
        let opened = manager.open(&path, None).expect("打开失败");
        Fixture {
            _dir: dir,
            manager,
            opened,
        }
    }

    fn session(fixture: &Fixture) -> Arc<std::sync::Mutex<ReaderSession>> {
        fixture
            .manager
            .session(&fixture.opened.session_id)
            .expect("应有会话")
    }

    #[test]
    fn renders_single_page_to_target_size() {
        let fixture = fixture(4);
        let guard = session(&fixture);
        let session = guard.lock().expect("锁");
        let request = PageRenderRequest {
            target: (100, 150),
            ..PageRenderRequest::default()
        };
        let rendered = render_page(&session, 1, &request).expect("渲染失败");
        assert_eq!((rendered.width, rendered.height), (100, 150));
        assert_eq!(rendered.content_type, "image/jpeg");

        let decoded = comic_imaging::decode(&rendered.bytes).expect("应能解码输出");
        assert_eq!((decoded.image.width(), decoded.image.height()), (100, 150));
    }

    #[test]
    fn cached_page_render_decodes_once_per_page() {
        let fixture = fixture(4);
        let guard = session(&fixture);
        let session = guard.lock().expect("锁");
        let cache = CountingCache::default();
        let target = session.render_target();

        let small = PageRenderRequest {
            target: (80, 120),
            ..PageRenderRequest::default()
        };
        let large = PageRenderRequest {
            target: (160, 240),
            ..PageRenderRequest::default()
        };
        let first = render_page_cached(&target, 2, &small, &cache).expect("渲染失败");
        assert_eq!((first.width, first.height), (80, 120));
        let second = render_page_cached(&target, 2, &large, &cache).expect("渲染失败");
        assert_eq!((second.width, second.height), (160, 240));
        assert_ne!(first.bytes, second.bytes, "换了目标尺寸应重新缩放编码");

        assert_eq!(cache.decodes(), 1, "同一页换尺寸不应重新解码");
        assert_eq!(cache.entries(), 1);
    }

    #[test]
    fn cached_spread_render_decodes_each_page_once() {
        let fixture = fixture(4);
        let guard = session(&fixture);
        let session = guard.lock().expect("锁");
        let cache = CountingCache::default();
        let target = session.render_target();

        let request = PageRenderRequest {
            target: (400, 300),
            gap: 8,
            ..PageRenderRequest::default()
        };
        render_spread_cached(&target, &[2, 3], &request, &cache).expect("渲染失败");
        assert_eq!(cache.decodes(), 2, "跨页两页各解码一次");

        let resized = PageRenderRequest {
            target: (200, 150),
            ..request
        };
        render_spread_cached(&target, &[2, 3], &resized, &cache).expect("渲染失败");
        assert_eq!(cache.decodes(), 2, "换尺寸重渲染不应再解码");

        // 跨页解码过的页，在单页渲染里也要复用（READ-28：一条路径解码、三条路径共用）
        let single = PageRenderRequest {
            target: (100, 150),
            ..PageRenderRequest::default()
        };
        render_page_cached(&target, 3, &single, &cache).expect("渲染失败");
        assert_eq!(cache.decodes(), 2, "单页渲染应复用跨页已解码的源图");
    }

    #[test]
    fn passthrough_page_skips_decoding() {
        let fixture = fixture(2);
        let guard = session(&fixture);
        let session = guard.lock().expect("锁");
        let cache = CountingCache::default();
        // 目标框不小于源图（200×300）→ 原样交付
        let request = PageRenderRequest {
            target: (400, 600),
            ..PageRenderRequest::default()
        };
        let rendered =
            render_page_cached(&session.render_target(), 1, &request, &cache).expect("渲染失败");
        assert_eq!(rendered.mode, DeliveryMode::Passthrough);
        assert_eq!(rendered.content_type, "image/jpeg");
        assert_eq!(cache.decodes(), 0, "直通交付不应解码");
    }

    #[test]
    fn cached_render_matches_uncached_bytes() {
        // 缓存路径必须与原路径逐字节一致（重构渲染路径的安全网）
        let fixture = fixture(4);
        let guard = session(&fixture);
        let session = guard.lock().expect("锁");
        let target = session.render_target();
        let request = PageRenderRequest {
            target: (120, 180),
            ..PageRenderRequest::default()
        };
        let uncached = render_page_on(&target, 2, &request).expect("渲染失败");
        let cached =
            render_page_cached(&target, 2, &request, &CountingCache::default()).expect("渲染失败");
        assert_eq!(uncached, cached);

        let spread = PageRenderRequest {
            target: (300, 200),
            ..PageRenderRequest::default()
        };
        let uncached = render_spread_on(&target, &[2, 3], &spread).expect("渲染失败");
        let cached = render_spread_cached(&target, &[2, 3], &spread, &CountingCache::default())
            .expect("渲染失败");
        assert_eq!(uncached, cached);
    }

    #[test]
    fn page_delivery_rejects_pages_over_the_single_side_limit() {
        // docs/04 第 5.1 节：整图缩放单边 > 12000 拒绝，长条页只能走 comic://tile
        let tall = {
            let image = image::RgbaImage::from_pixel(4, 13_000, image::Rgba([1, 2, 3, 255]));
            let mut bytes = Vec::new();
            image
                .write_to(
                    &mut std::io::Cursor::new(&mut bytes),
                    image::ImageFormat::Png,
                )
                .expect("编码 PNG");
            bytes
        };
        let request = PageRenderRequest {
            target: (100, 100),
            ..PageRenderRequest::default()
        };
        let err = plan_page_delivery(&tall, &request).expect_err("超长页应被拒绝");
        assert!(
            matches!(
                err,
                ReaderError::Imaging(comic_imaging::ImagingError::TooLarge { .. })
            ),
            "{err:?}"
        );
    }

    #[test]
    fn rejects_out_of_range_pages() {
        let fixture = fixture(2);
        let guard = session(&fixture);
        let session = guard.lock().expect("锁");
        let request = PageRenderRequest::default();
        let err = render_page(&session, 0, &request).expect_err("页码 0 应报错");
        assert!(
            matches!(err, ReaderError::PageOutOfRange { page: 0, .. }),
            "{err:?}"
        );
        let err = render_page(&session, 3, &request).expect_err("页码越界应报错");
        assert!(
            matches!(
                err,
                ReaderError::PageOutOfRange {
                    page: 3,
                    page_count: 2
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn renders_spread_with_gap() {
        let fixture = fixture(4);
        let guard = session(&fixture);
        let session = guard.lock().expect("锁");
        let request = PageRenderRequest {
            target: (400, 300),
            gap: 8,
            ..PageRenderRequest::default()
        };
        let rendered = render_spread(&session, &[2, 3], &request).expect("渲染失败");
        assert_eq!(rendered.width, 400);
        assert!(
            (290..=300).contains(&rendered.height),
            "高度应接近原比例: {}",
            rendered.height
        );
    }

    #[test]
    fn right_to_left_spread_swaps_sides() {
        let fixture = fixture(4);
        {
            let layout = LayoutOptions {
                direction: ReadingDirection::RightToLeft,
                ..LayoutOptions::default()
            };
            fixture
                .manager
                .set_layout(&fixture.opened.session_id, layout)
                .expect("设置版式");
        }
        let guard = session(&fixture);
        let session = guard.lock().expect("锁");
        let request = PageRenderRequest {
            target: (400, 300),
            gap: 0,
            ..PageRenderRequest::default()
        };
        let rendered = render_spread(&session, &[2, 3], &request).expect("渲染失败");
        let decoded = comic_imaging::decode(&rendered.bytes).expect("解码输出");
        let left = decoded.image.get_pixel(2, decoded.image.height() / 2)[0];
        let right = decoded
            .image
            .get_pixel(decoded.image.width() - 3, decoded.image.height() / 2)[0];
        assert!(
            left > right,
            "RTL 时第 2 页应在右侧：left={left} right={right}"
        );
    }
}
