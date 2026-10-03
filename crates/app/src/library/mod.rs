//! 书库应用（Slint 版）：启动逻辑 + 状态机。

pub mod app;
pub mod covers;
pub mod duplicates_view;
pub mod folder_view;
pub mod maintenance_view;
pub mod meta_form;
pub mod nav_stack;
pub mod numbers_view;
pub mod organize_view;
pub mod preference;
pub mod probe;
pub mod search_help;
pub mod selection;
pub mod stats_view;

use std::rc::Rc;

use slint::ComponentHandle;

use crate::AppWindow;
use crate::settings::{AppScope, Settings};

/// 启动书库窗口（后端固定 winit + Skia）。
pub fn run() -> Result<(), slint::PlatformError> {
    // 改名迁移：`~/Library/{Application Support,Caches}/ComicSuite` → `KWComic`（见 core::paths）。
    // 必须在读设置之前跑，否则会按新目录开出一份空设置、把用户的库列表/偏好留在旧目录里。
    comic_core::paths::migrate_legacy_app_dirs();
    crate::common::init_logging();
    crate::common::select_backend()?;

    // Finder 双击 / 「打开方式」（docs/12 P2-3）：必须在 select_backend 之后装——
    // 那时 winit 才把 NSApplicationDelegate 挂到 NSApplication 上。
    let finder_open = crate::common::finder_open::install();
    let data_root = crate::common::data_root();
    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new()?;
    // 系统菜单「About KWComic」（Slint 默认应用菜单）默认弹系统的关于面板；
    // 接管它，让点击与应用内「更多 → 关于」打开同一个 Slint 对话框（用户 2026-10-03 反馈）。
    // 回调在 AppKit 的主线程菜单动作里**直接**执行，不做轮询
    // （轮询会让系统菜单的弹窗比应用内菜单慢几十到几百毫秒）。
    crate::common::about_panel::install({
        let weak = ui.as_weak();
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // 启动隐藏 / 关闭到托盘时窗口可能是隐藏的：「关于」是应用级对话框，
            // 先把窗口显出来再打开，否则点了菜单什么也看不到。
            if !ui.window().is_visible()
                && let Err(error) = ui.show()
            {
                tracing::warn!(%error, "显示窗口失败（系统「关于」菜单）");
            }
            ui.set_show_about(true);
        }
    });
    // 产品版本号（书库 / 阅读器共用同一个）：关于对话框与版本校验都用它
    ui.set_app_version(slint::SharedString::from(crate::APP_VERSION));
    // 界面语言（docs/07 §7）：选 bundled translation 必须在第一个组件创建之后
    crate::i18n::apply(settings.value());
    ui.set_language_mode(crate::i18n::Language::from_setting(&settings.value().language).index());
    // 主题在启动时确定（运行时整窗换色在 macOS + Skia 下有局部不重绘的问题，见 README）
    ui.set_dark_mode(crate::common::resolve_dark_mode(
        &settings.value().theme_mode,
    ));

    let application: Rc<app::App> = app::App::new(&ui, settings, data_root);

    // 系统托盘（docs/05 LIB-35 / docs/12 GAP-P2-1）：必须在 show 之前建好——
    // 「启动隐藏」与「关闭窗口隐藏到托盘」都依赖它；没有托盘宿主时 Slint 内部降级为
    // 「没有图标 + 不保活事件循环」，这里按「关闭窗口即退出」处理。
    // 也要早于 `start()`：打开库之后的刷新会把「继续阅读」写进托盘。
    let tray_ready = app::tray::setup(&application);
    application.start_progress_listener();
    application.start();

    // Finder 投递的路径经 mpsc 回到 UI 线程（`App` 是 Rc，不能跨线程）。
    let _finder_timer = finder_open.map(|channel| {
        let channel = Rc::new(channel);
        let application = Rc::clone(&application);
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(300),
            move || {
                for path in channel.drain() {
                    application.open_from_finder(path);
                }
            },
        );
        timer
    });

    // 关闭窗口：closeToTray 且托盘可用 → 默认的「隐藏窗口」（托盘保活进程）；
    // 否则显式退出事件循环，避免窗口没了进程还挂着。
    let app_for_close = Rc::clone(&application);
    ui.window().on_close_requested(move || {
        if !(tray_ready && app_for_close.close_to_tray()) {
            tracing::info!("关闭窗口：退出应用");
            if let Err(error) = slint::quit_event_loop() {
                tracing::warn!(%error, "退出事件循环失败");
            }
        } else {
            tracing::info!("关闭窗口：隐藏到托盘（tray.closeToTray）");
        }
        slint::CloseRequestResponse::HideWindow
    });

    if tray_ready && application.start_hidden() {
        // 启动隐藏：不能走 ui.run()（它内部会先 show()）
        tracing::info!("按设置启动：不显示主窗口，只留托盘（tray.startHidden）");
        let _probe_timer = crate::common::perf::enabled()
            .then(|| probe::run(&ui))
            .flatten();
        slint::run_event_loop()?;
        return Ok(());
    }
    // 先设「铺满工作区」再映射窗口（docs/12 P2-6）：最大化会作为窗口创建属性生效，
    // 窗口第一帧就是工作区尺寸——show 之后再最大化会走 macOS 的 Zoom 动画。
    crate::common::apply_work_area(ui.window());
    ui.show()?;
    // 应用级性能探针（docs/12 GAP-P3-3）：只在 `--perf-probe` / `CS_PERF=1` 时创建
    let _probe_timer = crate::common::perf::enabled()
        .then(|| probe::run(&ui))
        .flatten();
    tracing::info!("书库窗口已创建，进入事件循环");
    ui.run()
}
