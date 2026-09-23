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

/// 解析结果对应的响应体。
#[derive(Debug, Clone, PartialEq)]
pub enum RouteOutcome {
    /// 占位图（M0 用；M1/M2 替换为真实渲染结果）。
    Placeholder { placeholder: bool },
}

/// 纯逻辑路由：供单测与协议处理器共用。
pub fn resolve(raw_url: &str) -> Result<RouteOutcome, ComicUrlError> {
    let _parsed = ComicUrl::parse(raw_url)?;
    Ok(RouteOutcome::Placeholder { placeholder: true })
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

/// 注册 `comic://` 协议（异步处理器）。
pub fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder.register_asynchronous_uri_scheme_protocol(
        "comic",
        move |_ctx: UriSchemeContext<'_, R>, request, responder| {
            let raw = request.uri().to_string();
            tracing::debug!(url = %raw, "comic:// 请求");
            let response = match resolve(&raw) {
                Ok(RouteOutcome::Placeholder { .. }) => Response::builder()
                    .status(StatusCode::OK)
                    .header("Content-Type", "image/png")
                    .header("Cache-Control", "private, max-age=31536000, immutable")
                    .header("x-cs-placeholder", "1")
                    .body(PLACEHOLDER_PNG.to_vec()),
                Err(error) => {
                    let body = format!("{error}").into_bytes();
                    Response::builder()
                        .status(status_for(&error))
                        .header("Content-Type", "text/plain; charset=utf-8")
                        .body(body)
                }
            };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_returns_placeholder_image() {
        assert_eq!(
            resolve("comic://ping").expect("ping 应成功"),
            RouteOutcome::Placeholder { placeholder: true }
        );
    }

    #[test]
    fn page_url_returns_placeholder_image() {
        let outcome = resolve("comic://page/f:abc/3?w=800&h=1200").expect("page 应成功");
        assert_eq!(outcome, RouteOutcome::Placeholder { placeholder: true });
    }

    #[test]
    fn invalid_urls_map_to_expected_status() {
        let unsupported = resolve("comic://nope/x").expect_err("未知 host");
        assert_eq!(status_for(&unsupported), StatusCode::NOT_FOUND);
        assert_eq!(status_for(&unsupported), 404);

        let bad_param = resolve("comic://page/f:abc/1?w=0&h=1200").expect_err("非法宽度");
        assert_eq!(status_for(&bad_param), StatusCode::BAD_REQUEST);
        assert_eq!(status_for(&bad_param), 400);
    }

    #[test]
    fn placeholder_png_is_a_valid_png_signature() {
        assert_eq!(&PLACEHOLDER_PNG[..8], b"\x89PNG\r\n\x1a\n");
        assert!(PLACEHOLDER_PNG.len() > 60);
    }
}
