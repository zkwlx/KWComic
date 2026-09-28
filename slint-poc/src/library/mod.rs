//! 书库应用（Slint 版）：启动逻辑 + 状态机。

pub mod app;
pub mod covers;

use std::rc::Rc;

use slint::ComponentHandle;

use crate::AppWindow;

/// 启动书库窗口（后端固定 winit + Skia）。
pub fn run() -> Result<(), slint::PlatformError> {
    crate::common::init_logging();
    crate::common::select_backend()?;

    let ui = AppWindow::new()?;
    // 主题在启动时确定（运行时整窗换色在 macOS + Skia 下有局部不重绘的问题，见 README）
    ui.set_dark_mode(!crate::common::want_light_theme());

    let application: Rc<app::App> = app::App::new(&ui);
    application.start_progress_listener();
    application.start();
    tracing::info!("书库窗口已创建，进入事件循环");
    ui.run()
}
