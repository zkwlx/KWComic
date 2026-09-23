//! 页面渲染：把归档中的页字节经图像管线交付为可直接显示的图片。

use comic_imaging::{
    DeliveryMode, Filters, FitMode, OutputFormat, ResizeAlgorithm, Rotation, compose_horizontal,
    decode as decode_image, encode_image, fit_size, resize_to,
};

use crate::error::ReaderError;
use crate::layout::ReadingDirection;
use crate::session::ReaderSession;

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

/// 渲染单页（页码 1 起）。
pub fn render_page(
    session: &ReaderSession,
    page: u32,
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    if page == 0 || page > session.page_count {
        return Err(ReaderError::PageOutOfRange {
            page,
            page_count: session.page_count,
        });
    }
    let bytes = session.source.read_page((page - 1) as usize)?;
    let outcome = comic_imaging::render(&bytes, &options_from(request))?;
    Ok(Rendered {
        bytes: outcome.bytes,
        content_type: outcome.format.content_type().to_string(),
        width: outcome.width,
        height: outcome.height,
        mode: outcome.mode,
    })
}

/// 渲染一个展开页（1–2 页；RTL 时自动交换左右）。
pub fn render_spread(
    session: &ReaderSession,
    pages: &[u32],
    request: &PageRenderRequest,
) -> Result<Rendered, ReaderError> {
    if pages.is_empty() || pages.len() > 2 {
        return Err(ReaderError::PageOutOfRange {
            page: pages.first().copied().unwrap_or(0),
            page_count: session.page_count,
        });
    }
    for page in pages {
        if *page == 0 || *page > session.page_count {
            return Err(ReaderError::PageOutOfRange {
                page: *page,
                page_count: session.page_count,
            });
        }
    }

    let mut decoded = Vec::with_capacity(pages.len());
    for page in pages {
        let bytes = session.source.read_page((*page - 1) as usize)?;
        decoded.push(decode_image(&bytes)?.image);
    }

    let composed = if decoded.len() == 1 {
        decoded.remove(0)
    } else {
        let (second, first) = (
            decoded.pop().unwrap_or_default(),
            decoded.pop().unwrap_or_default(),
        );
        match session.state.layout.direction {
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
        image = resize_to(&image, fit, ResizeAlgorithm::Lanczos3)?;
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
