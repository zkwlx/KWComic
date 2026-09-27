//! 页面渲染：把归档中的页字节经图像管线交付为可直接显示的图片。

use comic_imaging::{
    DeliveryMode, Filters, FitMode, OutputFormat, ResizeAlgorithm, Rotation, compose_horizontal,
    decode as decode_image, encode_image, fit_size, resize_to,
};

use crate::error::ReaderError;
use crate::layout::ReadingDirection;
use crate::session::ReaderSession;
use comic_archive::PageSource;

/// 解码后的页面位图（RGBA8）：条漫切片在调用方缓存后复用（READ-28）。
pub type DecodedPage = image::RgbaImage;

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
    if page == 0 || page > target.page_count {
        return Err(ReaderError::PageOutOfRange {
            page,
            page_count: target.page_count,
        });
    }
    let bytes = target.source.read_page((page - 1) as usize)?;
    let outcome = comic_imaging::render(&bytes, &options_from(request))?;
    Ok(Rendered {
        bytes: outcome.bytes,
        content_type: outcome.format.content_type().to_string(),
        width: outcome.width,
        height: outcome.height,
        mode: outcome.mode,
    })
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
    Ok(comic_imaging::decode_wide(&bytes)?.image)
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

    let mut decoded = Vec::with_capacity(pages.len());
    let decode_started = std::time::Instant::now();
    for page in pages {
        let bytes = target.source.read_page((*page - 1) as usize)?;
        decoded.push(decode_image(&bytes)?.image);
    }
    let decode_ms = decode_started.elapsed().as_millis();
    let compose_started = std::time::Instant::now();

    let composed = if decoded.len() == 1 {
        decoded.remove(0)
    } else {
        let (second, first) = (
            decoded.pop().unwrap_or_default(),
            decoded.pop().unwrap_or_default(),
        );
        match target.direction {
            // LTR：第一页在左；RTL：第一页在右
            ReadingDirection::LeftToRight => {
                compose_horizontal(&first, Some(&second), request.gap, [0, 0, 0])
            }
            ReadingDirection::RightToLeft => {
                compose_horizontal(&second, Some(&first), request.gap, [0, 0, 0])
            }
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
    tracing::debug!(
        decode_ms,
        compose_resize_ms = compose_started.elapsed().as_millis(),
        total_ms = decode_started.elapsed().as_millis(),
        source = format!("{}x{}", image.width(), image.height()),
        "spread 渲染耗时"
    );
    Ok(Rendered {
        bytes,
        content_type: format.content_type().to_string(),
        width: image.width(),
        height: image.height(),
        mode: DeliveryMode::Spread,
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

        let decoded = decode_image(&rendered.bytes).expect("应能解码输出");
        assert_eq!((decoded.image.width(), decoded.image.height()), (100, 150));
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
        let decoded = decode_image(&rendered.bytes).expect("解码输出");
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
