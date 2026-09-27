//! 库服务器（M7）：axum 服务 + 复用 `comic-library-core` 的查询。
//!
//! 数据来源：库注册表里最近打开的库（或用 `--library <路径>` 指定）。
//! 消费方：手机/平板浏览器里的 WebUI（M7-5 起逐步接管页面渲染）。
//! 当前实现：M7-1 的骨架（ping / 库信息 / 漫画列表），页面与封面端点见后续步骤。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::Path as AxumPath;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::routing::post;
use axum::{Json, Router};
use comic_ipc::ComicRowDto;
use comic_library_core::{LibraryStore, SearchQuery, SortDirection, SortKey};
use serde::Serialize;

/// 服务版本（与桌面应用同源）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// 默认监听地址与端口（可由设置的 `serverBind` / `serverPort` 覆盖）。
pub const DEFAULT_BIND: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 8737;

pub mod auth;

use auth::{AuthState, ServerConfig};

/// 共享状态：一个已打开的库。
#[derive(Clone)]
pub struct ServerState {
    pub store: Arc<LibraryStore>,
    pub auth: Arc<AuthState>,
}

impl ServerState {
    /// 页面/封面读取（M7-2：与 `cover://` 协议共用同一实现）。
    pub fn pages(&self) -> comic_desktop::page_service::PageService {
        comic_desktop::page_service::PageService::new(Arc::clone(&self.store))
    }
}

/// `GET /api/ping`
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PingDto {
    pub app: &'static str,
    pub version: &'static str,
}

/// 统一的 JSON 错误体（后续 M7-4 的配对校验也复用它）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorDto {
    pub error: String,
}

pub fn build_router(store: Arc<LibraryStore>) -> Router {
    build_router_with_config(store, ServerConfig::default())
}

/// 带安全配置的路由（测试用它固定配对码与限流参数）。
pub fn build_router_with_config(store: Arc<LibraryStore>, config: ServerConfig) -> Router {
    let auth = Arc::new(AuthState::new(config));
    build_router_with_auth(store, auth)
}

/// 组装路由：`/api/ping` 与 `/api/pair` 不要求 token，其余走「限流 → 鉴权」。
pub fn build_router_with_auth(store: Arc<LibraryStore>, auth: Arc<AuthState>) -> Router {
    let protected = Router::new()
        .route("/api/library", get(library_info))
        .route("/api/comics", get(list_comics))
        .route("/api/cover/{comic_id}", get(cover))
        .route("/api/page/{comic_id}/{index}", get(page))
        .route("/api/progress/{comic_id}", get(progress))
        .route("/api/progress", post(update_progress))
        .route("/api/server", get(server_info))
        .route_layer(axum::middleware::from_fn_with_state(
            Arc::clone(&auth),
            require_token,
        ));

    Router::new()
        .route("/api/ping", get(ping))
        .route("/api/pair", post(pair))
        .merge(protected)
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&auth),
            rate_limit,
        ))
        .with_state(ServerState {
            store,
            auth: Arc::clone(&auth),
        })
        .layer(axum::Extension(AuthHandle(auth)))
}

/// 在 API 之外挂上 WebUI 静态资源（M7-5）：`dir` 里没有 `index.html` 时给一张说明页。
///
/// SPA 路由回退到 `index.html`，这样 `/reader/3` 这类路径刷新也不会 404。
pub fn build_web_router(
    store: Arc<LibraryStore>,
    auth: Arc<AuthState>,
    dir: &std::path::Path,
) -> Router {
    let api = build_router_with_auth(store, auth);
    let index = dir.join("index.html");
    if !index.is_file() {
        let hint = format!(
            "WebUI 还没构建：先跑 pnpm --dir web/packages/web-ui build，再启动服务器（当前查找目录：{}）",
            dir.display()
        );
        return api.route(
            "/",
            get(move || {
                let hint = hint.clone();
                async move {
                    (
                        StatusCode::OK,
                        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                        hint,
                    )
                }
            }),
        );
    }
    let serve = tower_http::services::ServeDir::new(dir)
        .append_index_html_on_directories(true)
        .fallback(tower_http::services::ServeFile::new(index));
    api.fallback_service(serve)
}

/// 配对请求体。
#[derive(Debug, serde::Deserialize)]
pub struct PairRequest {
    pub code: String,
}

/// 配对响应：拿到 token 后放进 `Authorization: Bearer`（图片端点也可用 `?token=`）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResponse {
    pub token: String,
}

async fn pair(State(state): State<ServerState>, Json(body): Json<PairRequest>) -> Response {
    match state.auth.pair(&body.code) {
        Some(token) => Json(PairResponse { token }).into_response(),
        None => (
            StatusCode::UNAUTHORIZED,
            Json(ErrorDto {
                error: "配对码不正确".to_string(),
            }),
        )
            .into_response(),
    }
}

/// 限流中间件：普通 API 与配对尝试分别计数，超出返回 429 + `Retry-After`。
async fn rate_limit(
    State(auth): State<Arc<AuthState>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let ip = client_ip(request.headers(), request.extensions());
    let path = request.uri().path().to_string();
    let allowed = if path == "/api/pair" {
        auth.allow_pair(ip)
    } else {
        auth.allow_api(ip)
    };
    if !allowed {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, "10")],
            Json(ErrorDto {
                error: "请求过于频繁，请稍后重试".to_string(),
            }),
        )
            .into_response();
    }
    next.run(request).await
}

/// 鉴权中间件：Bearer token 或 `?token=`（`<img>` 标签没法带 header）。
async fn require_token(
    State(auth): State<Arc<AuthState>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if !auth.pairing_required() {
        return next.run(request).await;
    }
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::to_string)
        .or_else(|| {
            request.uri().query().and_then(|query| {
                query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("token=").map(str::to_string))
            })
        });
    match token {
        Some(token) if auth.authorize(&token) => next.run(request).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            Json(ErrorDto {
                error: "需要配对：请先在 /api/pair 用配对码换取 token".to_string(),
            }),
        )
            .into_response(),
    }
}

/// 让 `build_router` 之外的调用方（如测试或 M7-7 的设置面板）拿到配对码。
#[derive(Clone)]
pub struct AuthHandle(pub Arc<AuthState>);

fn client_ip(
    headers: &axum::http::HeaderMap,
    _extensions: &axum::http::Extensions,
) -> std::net::IpAddr {
    // 目前只服务局域网：拿不到就统一记成回环地址（避免限流桶被绕过）
    headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))
}

/// `GET /api/server`：服务器自述（M7-7 的设置面板与调试用；不含配对码）。
async fn server_info(State(state): State<ServerState>) -> Json<ServerInfoDto> {
    Json(ServerInfoDto {
        app: "Comic Library Server",
        version: VERSION,
        pairing_required: state.auth.pairing_required(),
        sessions: state.auth.active_sessions(),
    })
}

/// 服务器自述。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfoDto {
    pub app: &'static str,
    pub version: &'static str,
    pub pairing_required: bool,
    /// 当前有效会话数（设置面板轮询它看连接数）。
    pub sessions: usize,
}

/// `GET /api/progress/<comicId>`：当前进度（手机打开一本时先拉它）。
async fn progress(State(state): State<ServerState>, AxumPath(comic_id): AxumPath<i64>) -> Response {
    let progress = match state.store.progress_of(comic_id) {
        Ok(progress) => progress,
        Err(error) => return server_error(error),
    };
    let page_count = state.pages().page_count(comic_id).unwrap_or(0);
    Json(ProgressDto {
        comic_id,
        page: progress.current_page,
        read: progress.read,
        page_count,
        accepted: true,
        reason: "current",
    })
    .into_response()
}

/// `POST /api/progress`：回写进度（冲突策略：页码取较大值、已读取或）。
async fn update_progress(
    State(state): State<ServerState>,
    Json(body): Json<ProgressUpdateRequest>,
) -> Response {
    let page_count = state.pages().page_count(body.comic_id).unwrap_or(0);
    match state
        .store
        .merge_remote_progress(body.comic_id, body.page, body.read)
    {
        Ok(merge) => Json(ProgressDto {
            comic_id: body.comic_id,
            page: merge.current_page,
            read: merge.read,
            page_count,
            accepted: merge.accepted,
            reason: merge.reason,
        })
        .into_response(),
        Err(error) => server_error(error),
    }
}

/// 进度回写请求（M7-3）。
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressUpdateRequest {
    pub comic_id: i64,
    pub page: u32,
    #[serde(default)]
    pub read: bool,
}

/// 进度响应：`accepted = false` 时表示桌面端进度更靠后，`page` 返回的是保留值。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressDto {
    pub comic_id: i64,
    pub page: u32,
    pub read: bool,
    pub page_count: u32,
    pub accepted: bool,
    pub reason: &'static str,
}

/// `GET /api/cover/<comicId>`：封面缩略图（JPEG，扫描阶段已生成）。
async fn cover(State(state): State<ServerState>, AxumPath(comic_id): AxumPath<i64>) -> Response {
    match state.pages().cover(comic_id) {
        Ok(image) => image_response(image),
        Err(error) => image_error(error),
    }
}

/// `GET /api/page/<comicId>/<index>?width=1600`：第 index 页（0 起）。
///
/// 不传 `width` 原样交付（不解码、不重编码）；传了按最长边上限缩放并重编码为 JPEG。
async fn page(
    State(state): State<ServerState>,
    AxumPath((comic_id, index)): AxumPath<(i64, u32)>,
    axum::extract::Query(query): axum::extract::Query<PageQuery>,
) -> Response {
    match state.pages().page(comic_id, index, query.width) {
        Ok(image) => image_response(image),
        Err(error) => image_error(error),
    }
}

#[derive(Debug, serde::Deserialize)]
pub struct PageQuery {
    pub width: Option<u32>,
}

fn image_response(image: comic_desktop::page_service::RenderedImage) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, image.content_type),
            (header::CACHE_CONTROL, "private, max-age=3600"),
        ],
        image.bytes,
    )
        .into_response()
}

fn image_error(error: comic_library_core::LibraryError) -> Response {
    let status = match error {
        comic_library_core::LibraryError::NotFound(_) => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    tracing::debug!(%error, "页面/封面请求失败");
    (
        status,
        Json(ErrorDto {
            error: error.to_string(),
        }),
    )
        .into_response()
}

async fn ping() -> Json<PingDto> {
    Json(PingDto {
        app: "Comic Library Server",
        version: VERSION,
    })
}

async fn library_info(State(state): State<ServerState>) -> Response {
    match state.store.info() {
        Ok(info) => Json(comic_desktop::dto::library_info_dto(info)).into_response(),
        Err(error) => server_error(error),
    }
}

/// `GET /api/comics?limit=200&offset=0&sort=fileName&direction=asc`
///
/// 复用与桌面端完全相同的查询路径（`LibraryStore::search`），因此排序、过滤语义不会漂移。
async fn list_comics(
    State(state): State<ServerState>,
    query: axum::extract::Query<ListQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(200).min(1_000);
    let offset = query.offset.unwrap_or(0);
    let params = SearchQuery {
        sort: query.sort.unwrap_or(SortKey::FileName),
        direction: query.direction.unwrap_or(SortDirection::Asc),
        // `search` 没有 offset：多取 offset 条后在本层截断（翻页由 WebUI 发起）
        limit: limit.saturating_add(offset),
        ..SearchQuery::default()
    };
    match state.store.search(&params) {
        Ok(rows) => {
            let page: Vec<_> = rows.into_iter().skip(offset as usize).collect();
            let items: Vec<ComicRowDto> = comic_desktop::dto::comic_rows_dto(page);
            Json(items).into_response()
        }
        Err(error) => server_error(error),
    }
}

/// 查询参数（全部可选；`limit` 上限 1000，避免一次拉爆手机内存）。
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub limit: Option<u32>,
    pub offset: Option<u32>,
    pub sort: Option<SortKey>,
    pub direction: Option<SortDirection>,
}

fn server_error(error: comic_library_core::LibraryError) -> Response {
    tracing::warn!(%error, "服务器查询失败");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorDto {
            error: error.to_string(),
        }),
    )
        .into_response()
}

/// 解析监听地址（绑定失败时给出可读的中文提示）。
pub fn resolve_addr(bind: &str, port: u16) -> Result<SocketAddr, String> {
    let host = if bind.trim().is_empty() {
        DEFAULT_BIND
    } else {
        bind.trim()
    };
    format!("{host}:{port}")
        .parse()
        .map_err(|error| format!("监听地址不合法（{host}:{port}）：{error}"))
}

/// 启动服务器：读设置里的绑定/端口，找到要服务的库，然后进入 axum。
pub fn run() {
    let data_root =
        comic_core::paths::default_app_data_root().unwrap_or_else(|| std::path::PathBuf::from("."));
    let _ = comic_core::logging::init(&comic_core::paths::logs_dir(&data_root), "server", "info");
    let registry = comic_library_core::LibraryRegistry::load(
        comic_core::paths::libraries_registry_path(&data_root),
    );
    let root = std::env::args()
        .skip(1)
        .find(|arg| !arg.starts_with('-') && std::path::Path::new(arg).is_dir())
        .or_else(|| registry.list().first().map(|entry| entry.path.clone()));
    let Some(root) = root else {
        eprintln!("没有可服务的库：先给一个库目录参数，或在书库里打开过一次库");
        std::process::exit(2);
    };
    let store = match LibraryStore::open(&root) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            eprintln!("打开库失败（{root}）：{error}");
            std::process::exit(2);
        }
    };
    let settings = comic_core::settings::SettingsStore::new(
        comic_core::paths::library_settings_path(&data_root),
    )
    .load::<comic_desktop::state::AppSettings>()
    .map(|outcome| outcome.value)
    .unwrap_or_default();
    // 端口/绑定来自应用设置（M7-1 的「端口/绑定设置」，界面在 M7-7 接入）
    let port = if settings.server_port == 0 {
        DEFAULT_PORT
    } else {
        settings.server_port
    };
    let addr = match resolve_addr(&settings.server_bind, port) {
        Ok(addr) => addr,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    let config = ServerConfig {
        pairing_required: settings.server_pairing_required,
        ..ServerConfig::default()
    };
    let auth = Arc::new(AuthState::new(config));
    if auth.pairing_required() {
        println!(
            "配对码：{}（在浏览器里打开服务地址后输入）",
            auth.pairing_code()
        );
        tracing::info!(code = auth.pairing_code(), "库服务器配对码");
    }
    // WebUI 静态资源目录：`--webui <dir>` 指定，默认取仓库里的构建产物
    let webui_dir = std::env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .windows(2)
        .find(|pair| pair[0] == "--webui")
        .map(|pair| std::path::PathBuf::from(&pair[1]))
        .unwrap_or_else(|| std::path::PathBuf::from("web/packages/web-ui/dist"));
    let router = build_web_router(Arc::clone(&store), auth, &webui_dir);
    tracing::info!(%addr, "库服务器启动");
    println!(
        "Comic Library Server 正在监听 http://{addr}（库：{}）",
        store.root().display()
    );
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("初始化 tokio 运行时失败：{error}");
            std::process::exit(2);
        }
    };
    runtime.block_on(async move {
        let listener = match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("监听 {addr} 失败：{error}");
                std::process::exit(2);
            }
        };
        if let Err(error) = axum::serve(listener, router).await {
            eprintln!("服务器退出：{error}");
        }
    });
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use std::time::Duration;
    use tower::ServiceExt;

    use super::*;

    /// 测试统一走「配对关闭」的配置：进度/页面/查询用例不必先换 token。
    fn test_router(store: Arc<LibraryStore>) -> Router {
        build_router_with_config(
            store,
            ServerConfig {
                pairing_required: false,
                ..ServerConfig::default()
            },
        )
    }

    fn seeded() -> (tempfile::TempDir, Arc<LibraryStore>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        (dir, Arc::new(store))
    }

    async fn body_json(response: axum::response::Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .expect("读取响应体");
        serde_json::from_slice(&bytes).expect("JSON")
    }

    #[tokio::test]
    async fn ping_reports_app_and_version() {
        let (_dir, store) = seeded();
        let response = test_router(store)
            .oneshot(
                Request::builder()
                    .uri("/api/ping")
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(response.status(), StatusCode::OK);
        let json = body_json(response).await;
        assert_eq!(json["app"], "Comic Library Server");
        assert_eq!(json["version"], VERSION);
    }

    #[tokio::test]
    async fn library_and_comics_endpoints_reuse_core_queries() {
        let (_dir, store) = seeded();
        let router = test_router(store);
        let info = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/library")
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(info.status(), StatusCode::OK);
        let json = body_json(info).await;
        assert_eq!(json["name"], "测试库");
        assert_eq!(json["comicCount"], 0);

        let comics = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/comics?limit=5")
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(comics.status(), StatusCode::OK);
        let json = body_json(comics).await;
        assert_eq!(json.as_array().expect("数组").len(), 0);
    }

    /// M7-3：进度回写按「页码取较大值」合并，桌面端更靠后时不倒退。
    #[tokio::test]
    async fn progress_endpoint_merges_and_reports_conflicts() {
        use std::io::Write;

        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = dir.path().join("book.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(20, 30, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
        comic_library_core::scan::scan_library(&store, comic_library_core::ScanOptions::default())
            .expect("扫描");
        let comic_id = store.list_comics(1).expect("列表")[0].id;
        // 只有 1 页的样本：先手动把页数改大，便于测「读到第 5 页」
        store
            .connection()
            .expect("连接")
            .execute("UPDATE comic_info SET num_pages = 20", [])
            .expect("改页数");
        store.set_progress(comic_id, 12, false).expect("桌面进度");
        let router = test_router(Arc::new(store));

        // 手机回写第 5 页 → 保留 12，accepted=false
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/progress")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({ "comicId": comic_id, "page": 5, "read": false })
                            .to_string(),
                    ))
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(response.status(), StatusCode::OK);
        let json = body_json(response).await;
        assert_eq!(json["page"], 12);
        assert_eq!(json["accepted"], false);
        assert_eq!(json["reason"], "kept_newer");

        // 手机读到第 15 页 → 采纳
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/progress")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({ "comicId": comic_id, "page": 15, "read": false })
                            .to_string(),
                    ))
                    .expect("请求"),
            )
            .await
            .expect("响应");
        let json = body_json(response).await;
        assert_eq!(json["page"], 15);
        assert_eq!(json["accepted"], true);

        // GET 读回当前进度
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/progress/{comic_id}"))
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        let json = body_json(response).await;
        assert_eq!(json["page"], 15);
        assert_eq!(json["pageCount"], 20);

        // M7-7：服务器自述端点（设置面板用它显示版本/配对开关/连接数）
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/api/server")
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        let json = body_json(response).await;
        assert_eq!(json["app"], "Comic Library Server");
        assert_eq!(json["pairingRequired"], false);
        assert_eq!(json["sessions"], 0);
    }

    /// M7-2：封面与页面端点交付真实图片字节（不占用端口，直接打 Router）。
    #[tokio::test]
    async fn cover_and_page_endpoints_serve_images() {
        use std::io::Write;

        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = dir.path().join("book.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(80, 120, image::Rgba([9, 9, 9, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
        comic_library_core::scan_library(&store, comic_library_core::ScanOptions::default())
            .expect("扫描");
        let comic_id = store.list_comics(1).expect("列表")[0].id;
        let router = test_router(Arc::new(store));

        let cover = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/cover/{comic_id}"))
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(cover.status(), StatusCode::OK);
        assert_eq!(
            cover.headers().get(header::CONTENT_TYPE).expect("类型"),
            "image/jpeg"
        );

        let page = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/page/{comic_id}/0?width=40"))
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(
            page.headers().get(header::CONTENT_TYPE).expect("类型"),
            "image/jpeg"
        );
        let bytes = axum::body::to_bytes(page.into_body(), 1 << 20)
            .await
            .expect("读取");
        assert_eq!(&bytes[0..2], &[0xFF, 0xD8], "重编码后是 JPEG");

        // 越界页 → 404
        let missing = router
            .oneshot(
                Request::builder()
                    .uri(format!("/api/page/{comic_id}/9"))
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn resolve_addr_falls_back_to_default_bind_and_rejects_garbage() {
        assert_eq!(
            resolve_addr("", 9000).expect("默认绑定").to_string(),
            "127.0.0.1:9000"
        );
        assert_eq!(
            resolve_addr("0.0.0.0", DEFAULT_PORT)
                .expect("局域网绑定")
                .to_string(),
            "0.0.0.0:8737"
        );
        assert!(resolve_addr("不是地址", 9000).is_err());
    }

    /// M7-5：WebUI 静态资源——有构建产物时给 index.html，SPA 路径回退到它；没有时给说明页。
    #[tokio::test]
    async fn web_ui_static_files_and_spa_fallback() {
        let (_dir, store) = seeded();
        let webui = tempfile::tempdir().expect("webui");
        std::fs::write(webui.path().join("index.html"), "<html>web-ui</html>").expect("写 index");
        std::fs::write(webui.path().join("app.js"), "console.log(1)").expect("写资源");
        let auth = Arc::new(AuthState::new(ServerConfig {
            pairing_required: false,
            ..ServerConfig::default()
        }));
        let router = build_web_router(store, auth, webui.path());

        let index = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/")
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(index.status(), StatusCode::OK);

        // SPA 路由（如 /reader/3）回退到 index.html
        let spa = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/reader/3")
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(spa.status(), StatusCode::OK);
        let body = axum::body::to_bytes(spa.into_body(), 1 << 20)
            .await
            .expect("读取");
        assert!(String::from_utf8_lossy(&body).contains("web-ui"));

        // 没有构建产物时：/ 给中文说明页而不是 404
        let empty = tempfile::tempdir().expect("empty");
        let store = LibraryStore::create(empty.path(), "空库").expect("建库");
        let auth = Arc::new(AuthState::new(ServerConfig {
            pairing_required: false,
            ..ServerConfig::default()
        }));
        let router = build_web_router(Arc::new(store), auth, &empty.path().join("dist"));
        let hint = router
            .oneshot(
                Request::builder()
                    .uri("/")
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(hint.status(), StatusCode::OK);
        let body = axum::body::to_bytes(hint.into_body(), 1 << 20)
            .await
            .expect("读取");
        assert!(String::from_utf8_lossy(&body).contains("WebUI 还没构建"));
    }

    /// M7-4：未配对时 API 401；配对码换 token 后可用；图片端点支持 `?token=`。
    #[tokio::test]
    async fn pairing_gates_the_api_and_query_token_works_for_images() {
        use std::io::Write;

        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = dir.path().join("book.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(20, 30, image::Rgba([5, 5, 5, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
        comic_library_core::scan::scan_library(&store, comic_library_core::ScanOptions::default())
            .expect("扫描");
        let comic_id = store.list_comics(1).expect("列表")[0].id;
        // 拿到配对码：直接构造 AuthState 并固定码，便于断言
        let auth = Arc::new(
            AuthState::new(ServerConfig {
                pair_rate: auth::RateLimit {
                    max_requests: 2,
                    window: Duration::from_secs(60),
                },
                ..ServerConfig::default()
            })
            .with_code("246813"),
        );
        let router = build_router_with_auth(Arc::new(store), Arc::clone(&auth));

        // 未带 token → 401
        let unauthorized = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/library")
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

        // 错误配对码 → 401（并消耗一次尝试额度）
        let wrong = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pair")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"code":"000000"}"#))
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

        // 正确配对码 → token
        let paired = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pair")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"code":"246813"}"#))
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(paired.status(), StatusCode::OK);
        let json = body_json(paired).await;
        let token = json["token"].as_str().expect("token").to_string();
        assert_eq!(token.len(), 32);

        // 带 Bearer token → 200
        let authorized = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/library")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(authorized.status(), StatusCode::OK);

        // 图片端点用 ?token=（<img> 不能带 header）
        let image = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/cover/{comic_id}?token={token}"))
                    .body(Body::empty())
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(image.status(), StatusCode::OK);

        // 第三次配对尝试触发限流（配置上限 2）
        let limited = router
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pair")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"code":"246813"}"#))
                    .expect("请求"),
            )
            .await
            .expect("响应");
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    }
}
