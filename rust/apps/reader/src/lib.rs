//! 阅读器应用：只做 Tauri 装配，业务逻辑在 `comic-desktop` 与 `comic-core`。

use std::sync::Arc;

use comic_core::error::IpcError;
use comic_core::paths;
use comic_desktop::state::AppState;
use comic_ipc::{
    AppInfo, OpenComicRequest, OpenComicResult, PingResult, SettingKey, SettingValue,
    SettingsSetRequest,
};

/// 应用版本（与 tauri.conf.json / Cargo.toml 保持一致）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct ReaderState(pub Arc<AppState>);

impl ReaderState {
    pub fn new() -> Self {
        let data_root = paths::default_app_data_root()
            .unwrap_or_else(|| std::path::PathBuf::from(".comic-suite"));
        let state = AppState::new(
            "Comic Reader",
            VERSION,
            option_env!("CS_BUILD_ID").unwrap_or("dev"),
            &data_root,
            paths::reader_settings_path(&data_root),
        );
        Self(Arc::new(state))
    }
}

impl Default for ReaderState {
    fn default() -> Self {
        Self::new()
    }
}

#[tauri::command]
fn app_info(state: tauri::State<'_, ReaderState>) -> AppInfo {
    // 前端启动后第一个调用，作为“窗口已渲染 + IPC 通路可用”的证据写入日志
    tracing::info!("前端已连接（app_info）");
    comic_desktop::commands::app_info(&state.0)
}

#[tauri::command]
fn ping(state: tauri::State<'_, ReaderState>) -> PingResult {
    comic_desktop::commands::ping(&state.0)
}

#[tauri::command]
fn settings_get(
    state: tauri::State<'_, ReaderState>,
    key: SettingKey,
) -> Result<SettingValue, IpcError> {
    comic_desktop::commands::settings_get(&state.0, key)
}

#[tauri::command]
fn settings_set(
    state: tauri::State<'_, ReaderState>,
    request: SettingsSetRequest,
) -> Result<(), IpcError> {
    comic_desktop::commands::settings_set(&state.0, request)
}

/// M0：占位实现；真正的打开流程在 M2 落地（`docs/06` READ-01）。
#[tauri::command]
fn open_comic(
    _state: tauri::State<'_, ReaderState>,
    request: OpenComicRequest,
) -> Result<OpenComicResult, IpcError> {
    Err(comic_core::error::AppError::Internal(format!(
        "open_comic 尚未实现（M2 交付）；收到请求: {}",
        request.path
    ))
    .into())
}

/// 启动 Tauri 应用（供 main.rs 与测试调用）。
pub fn run() {
    let state = ReaderState::new();

    let log_level = if cfg!(debug_assertions) {
        "debug"
    } else {
        "info"
    };
    if let Ok(guard) =
        comic_core::logging::init(&paths::logs_dir(&state.0.data_root), "reader", log_level)
    {
        // 保持 guard 存活到进程结束，确保日志刷盘
        std::mem::forget(guard);
    }
    comic_core::panic::install_panic_hook();
    tracing::info!(
        version = VERSION,
        build = option_env!("CS_BUILD_ID").unwrap_or("dev"),
        data_root = %state.0.data_root.display(),
        "Comic Reader 启动"
    );

    let builder = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            app_info,
            ping,
            settings_get,
            settings_set,
            open_comic
        ]);

    let builder = comic_desktop::protocol::register(builder);

    match builder.run(tauri::generate_context!()) {
        Ok(()) => {}
        Err(err) => {
            tracing::error!(error = %err, "阅读器退出：启动失败");
            std::process::exit(1);
        }
    }
}
