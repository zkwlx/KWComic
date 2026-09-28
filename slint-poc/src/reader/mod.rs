//! 阅读器（Slint 版）：启动逻辑 + 状态机 + 页面渲染服务。

pub mod app;
pub mod pages;

use std::sync::Arc;

use comic_reader_core::{ReaderStateStore, SessionManager};
use slint::ComponentHandle;

use crate::ReaderWindow;

/// 启动阅读器窗口（后端固定 winit + Skia）。
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    crate::common::init_logging();
    crate::common::select_backend()?;

    let data_root = crate::common::data_root();
    let store_path = comic_core::paths::reader_state_db_path(&data_root);
    let store = match ReaderStateStore::open(&store_path) {
        Ok(store) => store,
        Err(error) => {
            tracing::warn!(path = %store_path.display(), %error, "打开阅读状态库失败，改用内存库");
            ReaderStateStore::in_memory()?
        }
    };
    let manager = Arc::new(SessionManager::new(Arc::new(store)));

    let ui = ReaderWindow::new()?;
    ui.set_dark_mode(!crate::common::want_light_theme());

    let application = app::App::new(&ui, manager, data_root.clone());
    application.start();
    tracing::info!("阅读器窗口已创建，进入事件循环");
    ui.run()?;
    Ok(())
}
