//! 书库应用（Slint 版）：启动逻辑 + 状态机。

pub mod app;
pub mod covers;
pub mod duplicates_view;
pub mod maintenance_view;
pub mod meta_form;
pub mod numbers_view;
pub mod organize_view;
pub mod preference;
pub mod selection;
pub mod stats_view;

use std::rc::Rc;

use slint::ComponentHandle;

use crate::AppWindow;
use crate::settings::{AppScope, Settings};

/// 启动书库窗口（后端固定 winit + Skia）。
pub fn run() -> Result<(), slint::PlatformError> {
    crate::common::init_logging();
    crate::common::select_backend()?;

    let settings = Settings::load(AppScope::Library, &crate::common::data_root());
    let ui = AppWindow::new()?;
    // 主题在启动时确定（运行时整窗换色在 macOS + Skia 下有局部不重绘的问题，见 README）
    ui.set_dark_mode(crate::common::resolve_dark_mode(
        &settings.value().theme_mode,
    ));

    let application: Rc<app::App> = app::App::new(&ui, settings);
    application.start_progress_listener();
    application.start();
    // 先把窗口映射出来，再设「铺满工作区」（docs/12 P2-6）
    ui.show()?;
    crate::common::apply_work_area(ui.window());
    tracing::info!("书库窗口已创建，进入事件循环");
    ui.run()
}
