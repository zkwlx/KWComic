//! 书库应用：M0 只装配骨架；建库/扫描/网格在 M3 实现（`docs/05`）。

use std::sync::Arc;

use comic_core::error::IpcError;
use comic_core::paths;
use comic_desktop::state::AppState;
use comic_ipc::{AppInfo, PingResult, SettingKey, SettingValue, SettingsSetRequest};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct LibraryState(pub Arc<AppState>);

impl LibraryState {
    pub fn new() -> Self {
        let data_root = paths::default_app_data_root()
            .unwrap_or_else(|| std::path::PathBuf::from(".comic-suite"));
        let state = AppState::new(
            "Comic Library",
            VERSION,
            option_env!("CS_BUILD_ID").unwrap_or("dev"),
            &data_root,
            paths::library_settings_path(&data_root),
        );
        Self(Arc::new(state))
    }
}

impl Default for LibraryState {
    fn default() -> Self {
        Self::new()
    }
}

#[tauri::command]
fn app_info(state: tauri::State<'_, LibraryState>) -> AppInfo {
    // 前端启动后第一个调用，作为“窗口已渲染 + IPC 通路可用”的证据写入日志
    tracing::info!("前端已连接（app_info）");
    comic_desktop::commands::app_info(&state.0)
}

#[tauri::command]
fn ping(state: tauri::State<'_, LibraryState>) -> PingResult {
    comic_desktop::commands::ping(&state.0)
}

#[tauri::command]
fn settings_get(
    state: tauri::State<'_, LibraryState>,
    key: SettingKey,
) -> Result<SettingValue, IpcError> {
    comic_desktop::commands::settings_get(&state.0, key)
}

#[tauri::command]
fn settings_set(
    state: tauri::State<'_, LibraryState>,
    request: SettingsSetRequest,
) -> Result<(), IpcError> {
    comic_desktop::commands::settings_set(&state.0, request)
}

pub fn run() {
    let state = LibraryState::new();

    let log_level = if cfg!(debug_assertions) {
        "debug"
    } else {
        "info"
    };
    if let Ok(guard) =
        comic_core::logging::init(&paths::logs_dir(&state.0.data_root), "library", log_level)
    {
        std::mem::forget(guard);
    }
    comic_core::panic::install_panic_hook();
    tracing::info!(
        version = VERSION,
        build = option_env!("CS_BUILD_ID").unwrap_or("dev"),
        data_root = %state.0.data_root.display(),
        "Comic Library 启动"
    );

    let builder = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            app_info,
            ping,
            settings_get,
            settings_set
        ]);

    let builder = comic_desktop::protocol::register(builder);

    match builder.run(tauri::generate_context!()) {
        Ok(()) => {}
        Err(err) => {
            tracing::error!(error = %err, "书库应用退出：启动失败");
            std::process::exit(1);
        }
    }
}
