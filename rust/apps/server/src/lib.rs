//! 库服务器（M7）：axum 服务 + 复用 `comic-library-core` 的查询。
//!
//! 数据来源：库注册表里最近打开的库（或用 `--library <路径>` 指定）。
//! 消费方：手机/平板浏览器里的 WebUI（M7-5 起逐步接管页面渲染）。
//! 当前实现：M7-1 的骨架（ping / 库信息 / 漫画列表），页面与封面端点见后续步骤。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use comic_ipc::ComicRowDto;
use comic_library_core::{LibraryStore, SearchQuery, SortDirection, SortKey};
use serde::Serialize;

/// 服务版本（与桌面应用同源）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// 默认监听地址与端口（可由设置的 `serverBind` / `serverPort` 覆盖）。
pub const DEFAULT_BIND: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 8737;

/// 共享状态：一个已打开的库。
#[derive(Clone)]
pub struct ServerState {
    pub store: Arc<LibraryStore>,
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
    Router::new()
        .route("/api/ping", get(ping))
        .route("/api/library", get(library_info))
        .route("/api/comics", get(list_comics))
        .with_state(ServerState { store })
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
    let router = build_router(Arc::clone(&store));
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
    use tower::ServiceExt;

    use super::*;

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
        let response = build_router(store)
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
        let router = build_router(store);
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
}
