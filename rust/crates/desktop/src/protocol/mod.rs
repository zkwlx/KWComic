//! `comic://` 协议注册与路由（见 `docs/02-architecture.md` 第 5 节）。
//!
//! M0 阶段：解析 URL 并返回占位图，验证协议通路；真正的图像渲染在 M1/M2 接入。

pub mod url;

pub use url::{ComicUrl, ComicUrlError};

use tauri::http::{Response, StatusCode};
use tauri::{Builder, Runtime, UriSchemeContext};

/// 2×2 深灰占位图（PNG）。
pub const PLACEHOLDER_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00, 0x00, 0x72, 0xb6, 0x0d,
    0x24, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x50, 0x50, 0x50, 0xfa,
    0x0f, 0xc2, 0x0c, 0x30, 0x06, 0x00, 0x2c, 0x78, 0x05, 0x85, 0xa7, 0xde, 0xff, 0xd7, 0x00, 0x00,
    0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// 渲染结果。
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedBytes {
    pub bytes: Vec<u8>,
    pub content_type: String,
}

/// 渲染失败的原因（决定 HTTP 状态码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// 会话/键不存在 → 404
    NotFound(String),
    /// 渲染失败（解码错误等） → 422
    Failed(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::NotFound(message) => write!(f, "未找到: {message}"),
            RenderError::Failed(message) => write!(f, "渲染失败: {message}"),
        }
    }
}

/// 由应用注入的页面渲染器（阅读器用 `comic-reader-core` 实现，测试用假实现）。
pub trait PageRenderer: Send + Sync + 'static {
    fn render(&self, url: &ComicUrl) -> Result<RenderedBytes, RenderError>;
}

/// M0 的占位渲染器：始终返回占位图。
#[derive(Debug, Default, Clone, Copy)]
pub struct PlaceholderRenderer;

impl PageRenderer for PlaceholderRenderer {
    fn render(&self, _url: &ComicUrl) -> Result<RenderedBytes, RenderError> {
        Ok(RenderedBytes {
            bytes: PLACEHOLDER_PNG.to_vec(),
            content_type: "image/png".to_string(),
        })
    }
}

/// 纯逻辑路由：解析 URL → 交给渲染器 → 生成响应。
///
/// 抽成独立函数以便在无 Tauri 环境下做单测。
pub fn respond(url: &str, renderer: &dyn PageRenderer) -> (StatusCode, String, Vec<u8>) {
    match ComicUrl::parse(url) {
        Ok(parsed) => match renderer.render(&parsed) {
            Ok(rendered) => (StatusCode::OK, rendered.content_type, rendered.bytes),
            Err(RenderError::NotFound(message)) => (
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8".to_string(),
                message.into_bytes(),
            ),
            Err(RenderError::Failed(message)) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "text/plain; charset=utf-8".to_string(),
                message.into_bytes(),
            ),
        },
        Err(error) => (
            status_for(&error),
            "text/plain; charset=utf-8".to_string(),
            error.to_string().into_bytes(),
        ),
    }
}

/// 把解析/渲染错误映射为 HTTP 状态码（见 `docs/02` 第 5.2 节）。
pub fn status_for(error: &ComicUrlError) -> StatusCode {
    match error {
        ComicUrlError::Unsupported(_) => StatusCode::NOT_FOUND,
        ComicUrlError::MissingParam(_) | ComicUrlError::InvalidParam { .. } => {
            StatusCode::BAD_REQUEST
        }
    }
}

/// 注册 `comic://` 协议（占位渲染器，M0/M1 用）。
pub fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    register_with_renderer(builder, std::sync::Arc::new(PlaceholderRenderer))
}

/// 注册 `comic://` 协议并注入渲染器。
pub fn register_with_renderer<R: Runtime>(
    builder: Builder<R>,
    renderer: std::sync::Arc<dyn PageRenderer>,
) -> Builder<R> {
    builder.register_asynchronous_uri_scheme_protocol(
        "comic",
        move |_ctx: UriSchemeContext<'_, R>, request, responder| {
            let raw = request.uri().to_string();
            tracing::debug!(url = %raw, "comic:// 请求");
            let started = std::time::Instant::now();
            let range = request
                .headers()
                .get("range")
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            let (status, content_type, body) = respond(&raw, renderer.as_ref());
            // PDF 等原始字节支持 Range：pdf.js 会按段拉取，避免整文件重复下载
            let (status, body, content_range) =
                if content_type == "application/pdf" || raw.contains("/raw/") {
                    apply_range(status, body, range.as_deref())
                } else {
                    (status, body, None)
                };
            let elapsed_ms = started.elapsed().as_millis();
            if status == StatusCode::OK {
                tracing::debug!(url = %raw, bytes = body.len(), elapsed_ms, "comic:// 交付");
            } else if status == StatusCode::PARTIAL_CONTENT {
                tracing::debug!(url = %raw, bytes = body.len(), elapsed_ms, "comic:// 交付（分段）");
            } else {
                tracing::warn!(url = %raw, status = status.as_u16(), elapsed_ms, "comic:// 失败");
            }

            let is_image = content_type.starts_with("image/");
            let mut builder = Response::builder()
                .status(status)
                .header("Content-Type", content_type);
            if let Some(content_range) = content_range {
                builder = builder
                    .header("Content-Range", content_range)
                    .header("Accept-Ranges", "bytes");
            } else if raw.contains("/raw/") {
                builder = builder.header("Accept-Ranges", "bytes");
            }
            if is_image {
                builder = builder.header("Cache-Control", "private, max-age=31536000, immutable");
            }
            let response = builder.body(body);
            let response = response.unwrap_or_else(|_| {
                Response::builder()
                    .status(StatusCode::INTERNAL_SERVER_ERROR)
                    .body(Vec::new())
                    .unwrap_or_else(|_| Response::new(Vec::new()))
            });
            responder.respond(response);
            let _ = &request; // 请求体在 M0 未使用
        },
    )
}

/// 解析单段 Range（`bytes=start-end`）并切片；不支持时原样返回 200。
///
/// 返回 `(状态, 字节, Content-Range)`：命中范围时状态为 206 并给出 `bytes start-end/total`。
pub fn apply_range(
    status: StatusCode,
    body: Vec<u8>,
    range: Option<&str>,
) -> (StatusCode, Vec<u8>, Option<String>) {
    if status != StatusCode::OK {
        return (status, body, None);
    }
    let Some(range) = range else {
        return (status, body, None);
    };
    let Some(spec) = range.strip_prefix("bytes=") else {
        return (status, body, None);
    };
    // 只支持单段（多段 Range 由客户端自己处理，这里回退整段）
    if spec.contains(',') {
        return (status, body, None);
    }
    let total = body.len();
    let (start_text, end_text) = match spec.split_once('-') {
        Some(parts) => parts,
        None => return (status, body, None),
    };
    let parse = |text: &str| text.trim().parse::<usize>().ok();
    let (start, end) = if start_text.is_empty() {
        // 后缀范围：bytes=-N（最后 N 字节）
        let Some(suffix) = parse(end_text) else {
            return (status, body, None);
        };
        (total.saturating_sub(suffix), total.saturating_sub(1))
    } else {
        let Some(start) = parse(start_text) else {
            return (status, body, None);
        };
        let end = if end_text.is_empty() {
            total.saturating_sub(1)
        } else {
            match parse(end_text) {
                Some(value) => value.min(total.saturating_sub(1)),
                None => return (status, body, None),
            }
        };
        (start, end)
    };
    if start >= total || start > end {
        return (
            StatusCode::RANGE_NOT_SATISFIABLE,
            Vec::new(),
            Some(format!("bytes */{total}")),
        );
    }
    let slice = body[start..=end].to_vec();
    (
        StatusCode::PARTIAL_CONTENT,
        slice,
        Some(format!("bytes {start}-{end}/{total}")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeRenderer {
        fail: bool,
        missing: bool,
    }

    impl PageRenderer for FakeRenderer {
        fn render(&self, url: &ComicUrl) -> Result<RenderedBytes, RenderError> {
            if self.missing {
                return Err(RenderError::NotFound("session".to_string()));
            }
            if self.fail {
                return Err(RenderError::Failed("decode".to_string()));
            }
            Ok(RenderedBytes {
                bytes: match url {
                    ComicUrl::Ping => b"ping".to_vec(),
                    ComicUrl::Page(_) => b"page".to_vec(),
                    ComicUrl::Spread(_) => b"spread".to_vec(),
                    _ => b"other".to_vec(),
                },
                content_type: "image/jpeg".to_string(),
            })
        }
    }

    #[test]
    fn ping_returns_placeholder_image() {
        let (status, content_type, body) = respond("comic://ping", &PlaceholderRenderer);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type, "image/png");
        assert_eq!(&body[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn routes_page_and_spread_to_the_renderer() {
        let renderer = FakeRenderer {
            fail: false,
            missing: false,
        };
        let (status, content_type, body) = respond("comic://page/f:abc/3?w=800&h=1200", &renderer);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type, "image/jpeg");
        assert_eq!(body, b"page");

        let (status, _, body) = respond("comic://spread/f:abc/2/3?w=800&h=1200", &renderer);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, b"spread");
    }

    #[test]
    fn renderer_errors_map_to_expected_status() {
        let missing = FakeRenderer {
            fail: false,
            missing: true,
        };
        let (status, _, body) = respond("comic://page/f:abc/1?w=800&h=1200", &missing);
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body, b"session");

        let failed = FakeRenderer {
            fail: true,
            missing: false,
        };
        let (status, _, _) = respond("comic://page/f:abc/1?w=800&h=1200", &failed);
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn invalid_urls_map_to_expected_status() {
        let renderer = PlaceholderRenderer;
        let (status, _, _) = respond("comic://nope/x", &renderer);
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, _) = respond("comic://page/f:abc/1?w=0&h=1200", &renderer);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(status.as_u16(), 400);
    }

    #[test]
    fn placeholder_png_is_a_valid_png_signature() {
        assert_eq!(&PLACEHOLDER_PNG[..8], b"\x89PNG\r\n\x1a\n");
        assert!(PLACEHOLDER_PNG.len() > 60);
    }
}
