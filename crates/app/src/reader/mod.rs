//! 阅读器（Slint 版）：启动逻辑 + 状态机 + 页面渲染服务。

pub mod app;
pub mod disk_cache;
pub mod nav;
pub mod pages;
pub mod pdf;
pub mod probe;
pub mod tile;
pub mod toolbar;
pub mod wide_pages;

use std::sync::Arc;

use comic_reader_core::{ReaderStateStore, SessionManager};
use slint::ComponentHandle;

use crate::ReaderWindow;
use crate::settings::{AppScope, Settings};

/// 启动阅读器窗口（后端固定 winit + Skia）。
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    crate::common::init_logging();
    crate::common::select_backend()?;

    // Finder 双击 / 「打开方式」（docs/12 P2-3）：必须在 select_backend 之后装——
    // 那时 winit 才把 NSApplicationDelegate 挂到 NSApplication 上。
    let finder_open = crate::common::finder_open::install();

    let data_root = crate::common::data_root();
    let settings = Settings::load(AppScope::Reader, &data_root);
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
    // 界面语言（docs/07 §7）：选 bundled translation 必须在第一个组件创建之后
    crate::i18n::apply(settings.value());
    // 主题在启动时确定：命令行/CS_THEME > 设置 themeMode > 系统外观（docs/12 R2）
    ui.set_dark_mode(crate::common::resolve_dark_mode(
        &settings.value().theme_mode,
    ));

    // 缓存根目录由上层注入（集成测试用临时目录，见 docs/12 P3-1）
    let cache_root =
        comic_core::paths::default_app_cache_root().unwrap_or_else(|| data_root.join("cache"));
    let application = app::App::new(&ui, manager, data_root.clone(), cache_root, settings);
    application.start();
    // 单实例（docs/12 P2-2）：抢「打开通道」；抢不到说明已有实例在跑，把路径转发过去后退出。
    let socket_path = comic_core::open_channel::reader_open_socket_path(&data_root);
    let listener = match comic_core::open_channel::bind_open_listener(&socket_path) {
        Ok(listener) => {
            tracing::info!(path = %socket_path.display(), "打开通道已监听（单实例）");
            Some(listener)
        }
        Err(error) => {
            // 已有一个阅读器在跑：把本次要打开的路径转给它，然后本进程直接退出
            if let Some(path) = app::cli_path() {
                match comic_core::open_channel::send_open_request(&socket_path, &path) {
                    Ok(()) => {
                        tracing::info!(path = %path.display(), "已有阅读器在运行，已转发打开请求");
                        return Ok(());
                    }
                    Err(send_error) => {
                        tracing::warn!(%error, %send_error, "打开通道被占用且转发失败，按独立进程启动");
                    }
                }
            } else {
                tracing::info!(%error, "已有阅读器在运行，本次没有要打开的文件");
                return Ok(());
            }
            None
        }
    };

    // 先设「铺满工作区」再映射窗口（docs/12 P2-6）：最大化会作为窗口创建属性生效，
    // 窗口第一帧就是工作区尺寸——show 之后再最大化会走 macOS 的 Zoom 动画，
    // 用户看到的就是「窗口 / 内容从小到大铺满」（2026-09-30 反馈）。
    crate::common::apply_work_area(ui.window());
    ui.show()?;
    // 恢复上次的全屏状态必须在原生窗口映射之后（见 `App::restore_fullscreen_on_start`）。
    application.restore_fullscreen_on_start();

    // 监听线程只负责收路径；跨到 UI 线程用 mpsc + Timer 轮询（`App` 是 Rc，不能跨线程）。
    let _open_timer = listener.map(|listener| {
        let (sender, receiver) = std::sync::mpsc::channel::<std::path::PathBuf>();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                match comic_core::open_channel::read_open_request(stream) {
                    Ok(path) => {
                        tracing::info!(path = %path.display(), "收到单实例打开请求");
                        if sender.send(path).is_err() {
                            break;
                        }
                    }
                    Err(error) => tracing::warn!(%error, "打开请求无效"),
                }
            }
        });
        let application = std::rc::Rc::clone(&application);
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(150),
            move || {
                while let Ok(path) = receiver.try_recv() {
                    application.open_external_path(path);
                }
            },
        );
        timer
    });

    // Finder 投递的路径走同一条路：定时器轮询 + UI 线程打开（docs/12 P2-3）。
    let _finder_timer = finder_open.map(|channel| {
        let channel = std::rc::Rc::new(channel);
        let application = std::rc::Rc::clone(&application);
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(300),
            move || {
                for path in channel.drain() {
                    tracing::info!(path = %path.display(), "Finder 打开：切换到这本漫画");
                    application.open_external_path(path);
                }
            },
        );
        timer
    });

    // 应用级性能探针（docs/12 GAP-P3-3）：只在 `--perf-probe` / `CS_PERF=1` 时创建
    let _probe_timer = crate::common::perf::enabled()
        .then(|| probe::run(&ui))
        .flatten();

    tracing::info!("阅读器窗口已创建，进入事件循环");
    ui.run()?;
    Ok(())
}
