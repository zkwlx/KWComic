//! 阅读器（Slint 版）：启动逻辑 + 状态机 + 页面渲染服务。

pub mod app;
pub mod cursor;
pub mod disk_cache;
pub mod nav;
pub mod pages;
pub mod probe;
pub mod shortcuts;
pub mod tile;
pub mod toolbar;
pub mod wide_pages;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use comic_reader_core::{ReaderStateStore, SessionManager};
use slint::ComponentHandle;

use crate::ReaderWindow;
use crate::settings::{AppScope, Settings};

/// 进程内还开着的阅读器窗口数（多窗口，`docs/17` #17）：`App::new` 加一、关窗减一；
/// 关到 0 才退事件循环（⌘W / 红点关闭按钮共用 [`close_reader_window`]）。
/// 进程级状态：与 Slint 的事件循环同生命周期，不做注入；集成测试用 [`open_window_count`] 验证。
static OPEN_READER_WINDOWS: AtomicUsize = AtomicUsize::new(0);

/// 还开着的阅读器窗口数（多窗口的可观测点，测试也用它）。
pub fn open_window_count() -> usize {
    OPEN_READER_WINDOWS.load(Ordering::SeqCst)
}

pub(crate) fn register_reader_window() {
    OPEN_READER_WINDOWS.fetch_add(1, Ordering::SeqCst);
}

/// 关窗统一收尾（⌘W 的 [`app::App::close_window`] 与红点关闭按钮共用）：
/// 隐藏这扇窗；本进程没有阅读器窗口了才退事件循环（多窗口：关一扇不影响另一扇）。
pub(crate) fn close_reader_window(ui: &slint::Weak<ReaderWindow>) {
    if let Some(ui) = ui.upgrade() {
        ui.hide().ok();
    }
    if OPEN_READER_WINDOWS
        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
            Some(count.saturating_sub(1))
        })
        .is_ok()
        && open_window_count() == 0
    {
        if let Err(error) = slint::quit_event_loop() {
            // 集成测试没有跑事件循环：这不是错误，调试级就够了
            tracing::debug!(%error, "退出事件循环失败（可能没在跑）");
        }
    }
}

/// 打开一个新的阅读器窗口（多窗口，`docs/17` #17）：共享会话管理器 / 数据目录 / 缓存目录。
///
/// 返回（窗口句柄, 应用状态机）；`open` 是可选的开窗即打开（路径 + 可选书库队列）。
/// 新窗口不接管「打开通道」（单实例转发始终进第一个窗口），设置也各读一份
/// `settings.json`（一边改另一边不实时跟随，见 `docs/06`）。
pub fn open_new_window(
    manager: &Arc<SessionManager>,
    data_root: &std::path::Path,
    cache_root: &std::path::Path,
    open: Option<(std::path::PathBuf, Option<Vec<std::path::PathBuf>>)>,
) -> Result<(ReaderWindow, std::rc::Rc<app::App>), Box<dyn std::error::Error>> {
    let settings = Settings::load(AppScope::Reader, data_root);
    let ui = ReaderWindow::new()?;
    ui.set_app_version(slint::SharedString::from(crate::APP_VERSION));
    let application = app::App::new(
        &ui,
        Arc::clone(manager),
        data_root.to_path_buf(),
        cache_root.to_path_buf(),
        settings,
    );
    application.start();
    // 红点关闭按钮与 ⌘W 同一条收尾（多窗口：关一扇不影响另一扇）
    wire_close_request(&ui, &application);
    crate::common::apply_work_area(ui.window());
    ui.show()?;
    if let Some((path, queue)) = open {
        match queue {
            Some(queue) => application.open_external_path_with_queue(path, queue),
            None => application.open_external_path(path),
        }
    }
    Ok((ui, application))
}

/// 给一扇阅读器窗口装「红点关闭 → 本窗口收尾」的处理（返回 HideWindow，让 Slint 收起窗口）。
fn wire_close_request(ui: &ReaderWindow, application: &std::rc::Rc<app::App>) {
    let weak = ui.as_weak();
    let application = std::rc::Rc::clone(application);
    ui.window().on_close_requested(move || {
        tracing::info!("关闭窗口：收尾本窗口");
        application.shutdown();
        close_reader_window(&weak);
        slint::CloseRequestResponse::HideWindow
    });
}

/// 启动阅读器窗口（后端固定 winit + Skia）。
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    // 改名迁移：`~/Library/{Application Support,Caches}/ComicSuite` → `KWComic`（见 core::paths）。
    comic_core::paths::migrate_legacy_app_dirs();
    crate::common::init_logging();
    crate::common::select_backend()?;
    // 图像框架预热（有损 WebP 解码器首次初始化约 0.9 s）：放后台线程，别占启动关键路径。
    std::thread::spawn(comic_imaging::prewarm_native_codecs);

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
    // PDF（docs/16 P0）：pdfium 动态库路径在应用层查找后注入会话层；找不到时 PDF 会明确报错，
    // 打开失败再降级为「用系统程序打开」。
    manager.set_pdfium_library(crate::common::pdfium::locate_library());

    let ui = ReaderWindow::new()?;
    // 产品版本号（书库 / 阅读器共用同一个）：帮助浮层与版本校验都用它
    ui.set_app_version(slint::SharedString::from(crate::APP_VERSION));
    // 界面语言（docs/07 §7）：选 bundled translation 必须在第一个组件创建之后
    crate::i18n::apply(settings.value());
    // 主题在启动时确定：命令行/CS_THEME > 设置 themeMode > 系统外观（docs/12 R2）
    // 主题（含自定义 token）在 `App::new` 里应用：与集成测试走同一条路径

    // 缓存根目录由上层注入（集成测试用临时目录，见 docs/12 P3-1）
    let cache_root =
        comic_core::paths::default_app_cache_root().unwrap_or_else(|| data_root.join("cache"));
    // 单实例（`docs/03` §7.1 `reader.singleInstance`）：关掉后本进程既不抢打开通道、
    // 也不把路径转发给已在运行的实例（设置只能在启动时生效——通道在进程启动时绑定）。
    let single_instance = settings.value().single_instance;
    let application = app::App::new(&ui, manager, data_root.clone(), cache_root, settings);
    application.start();
    // 红点关闭按钮与 ⌘W 同一条收尾（多窗口：关一扇不影响另一扇，最后一扇才退事件循环）
    wire_close_request(&ui, &application);
    // 单实例（docs/12 P2-2）：抢「打开通道」；抢不到说明已有实例在跑，把路径转发过去后退出。
    // 单实例关掉时 `start_open_channel` 直接给 `Disabled`：新进程照常开自己的窗口。
    let listener = match start_open_channel(&data_root, single_instance) {
        OpenChannelStart::Listening(listener) => Some(listener),
        OpenChannelStart::Disabled => None,
        OpenChannelStart::Occupied(error) => {
            let socket_path = comic_core::open_channel::reader_open_socket_path(&data_root);
            // 已有一个阅读器在跑：把本次要打开的路径转给它，然后本进程直接退出
            if let Some(path) = app::cli_path() {
                // 队列（书库当前网格顺序）一起转过去：否则正在跑的那个实例会按自己的目录兜底
                let queue = app::cli_queue();
                match comic_core::open_channel::send_open_request(
                    &socket_path,
                    &path,
                    crate::APP_VERSION,
                    &queue,
                ) {
                    Ok(reply_version) => {
                        // 版本不一致由**接收方**（正在运行的阅读器）提示用户——它才知道对端版本；
                        // 这里只留一条日志，方便排查「转发给了旧实例」。
                        tracing::info!(
                            path = %path.display(),
                            local_version = crate::APP_VERSION,
                            running_version = ?reply_version,
                            "已有阅读器在运行，已转发打开请求"
                        );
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
    // 启动检查更新（`updates.checkOnStart`；网络在后台线程，发现新版本才提示）
    application.check_updates_on_start();
    // 版本校验（书库 ↔ 阅读器必须同版本）：书库**拉起**阅读器时通过 `CS_LAUNCHER_VERSION`
    // 传自己的版本，这里比对后提示；书库**转发**给正在运行的阅读器的情况在下面的监听线程里处理。
    warn_if_launcher_version_differs(&ui);

    // 监听线程只负责收请求（并回包自己的版本）；跨到 UI 线程用 mpsc + Timer 轮询
    // （`App` 是 Rc，不能跨线程）。
    let _open_timer = listener.map(|listener| {
        let (sender, receiver) = std::sync::mpsc::channel::<OpenEvent>();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                // 先把版本回报给书库（老书库不读这行，忽略即可）
                if let Err(error) = comic_core::open_channel::write_open_version_reply(
                    &mut stream,
                    crate::APP_VERSION,
                ) {
                    tracing::debug!(%error, "回报阅读器版本失败（书库可能已经断开）");
                }
                match comic_core::open_channel::read_open_request(&mut stream) {
                    Ok(request) => {
                        tracing::info!(
                            path = %request.path.display(),
                            sender_version = ?request.sender_version,
                            "收到单实例打开请求"
                        );
                        let events: Vec<OpenEvent> =
                            version_notice_for_sender(request.sender_version.as_deref())
                                .into_iter()
                                .map(OpenEvent::Toast)
                                .chain(std::iter::once(OpenEvent::Open {
                                    path: request.path,
                                    queue: request.queue,
                                }))
                                .collect();
                        for event in events {
                            if sender.send(event).is_err() {
                                return;
                            }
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
            {
                let weak = ui.as_weak();
                move || {
                    while let Ok(event) = receiver.try_recv() {
                        match event {
                            OpenEvent::Open { path, queue } => {
                                // 书库可能刚用过「在访达中显示」（Finder 在最前）：先把阅读器
                                // 带到前台，否则用户看到的是 Finder 窗口（用户 2026-10-03 反馈）
                                crate::common::app_activate::bring_to_front();
                                application.open_external_path_with_queue(path, queue);
                            }
                            OpenEvent::Toast(text) => {
                                if let Some(ui) = weak.upgrade() {
                                    ui.set_toast_text(slint::SharedString::from(text));
                                }
                            }
                        }
                    }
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
    // 红色关闭按钮 / ⌘Q 不经过 `App::close_window`：事件循环退出后再收一次尾，
    // 把没落库的阅读时长写掉（⌘W 已经冲刷过，这里是幂等的空操作）。
    application.shutdown();
    Ok(())
}

/// 打开通道的启动结果（`docs/03` §7.1 `reader.singleInstance`）。
enum OpenChannelStart {
    /// 单实例关闭：不监听打开通道，也不把路径转发给已在运行的实例。
    Disabled,
    /// 抢到通道（本进程是唯一的阅读器实例）。
    Listening(std::os::unix::net::UnixListener),
    /// 通道被占用：已有阅读器在跑（错误只用于日志）。
    Occupied(std::io::Error),
}

/// 打开通道的启动决策：单实例关闭 → 直接 `Disabled`（新进程照常开自己的窗口）；
/// 否则尝试绑定，绑定失败（已有实例）返回 `Occupied`，由调用方决定转发或退出。
fn start_open_channel(data_root: &std::path::Path, single_instance: bool) -> OpenChannelStart {
    if !single_instance {
        tracing::info!("单实例已关闭（reader.singleInstance = false）：本次启动不监听打开通道");
        return OpenChannelStart::Disabled;
    }
    let socket_path = comic_core::open_channel::reader_open_socket_path(data_root);
    match comic_core::open_channel::bind_open_listener(&socket_path) {
        Ok(listener) => {
            tracing::info!(path = %socket_path.display(), "打开通道已监听（单实例）");
            OpenChannelStart::Listening(listener)
        }
        Err(error) => OpenChannelStart::Occupied(error),
    }
}

/// 监听线程 → UI 线程的事件。
enum OpenEvent {
    /// 打开这本漫画（书库转发进来的单实例请求）；`queue` = 书库当前网格顺序（可为空）。
    Open {
        path: std::path::PathBuf,
        queue: Vec<std::path::PathBuf>,
    },
    /// 需要给用户看的提示（版本不一致 / 对端版本未知）。
    Toast(String),
}

/// 书库**拉起**阅读器时的版本校验：`CS_LAUNCHER_VERSION` 与自己的版本比对，不一致就提示。
///
/// 环境变量缺失（用户直接从 Finder / 命令行打开）不提示——那不是版本冲突。
fn warn_if_launcher_version_differs(ui: &ReaderWindow) {
    let Ok(launcher_version) = std::env::var(crate::common::LAUNCHER_VERSION_ENV) else {
        return;
    };
    match crate::common::compare_version(crate::APP_VERSION, Some(&launcher_version)) {
        crate::common::VersionStatus::Matched | crate::common::VersionStatus::Unknown => {}
        crate::common::VersionStatus::Different(remote) => {
            tracing::warn!(
                launcher = %remote,
                local = crate::APP_VERSION,
                "书库与阅读器版本不一致（书库拉起阅读器）"
            );
            ui.set_toast_text(slint::SharedString::from(crate::tr!(
                "书库版本 {} 与阅读器 {} 不一致：建议用同一版本重新打开（界面与数据结构可能对不上）",
                remote,
                crate::APP_VERSION,
            )));
        }
    }
}

/// 书库**转发**打开请求时的版本校验：对端版本不一致 / 没回报版本（旧版本）→ 给用户的提示。
fn version_notice_for_sender(sender_version: Option<&str>) -> Option<String> {
    match crate::common::compare_version(crate::APP_VERSION, sender_version) {
        crate::common::VersionStatus::Matched => None,
        crate::common::VersionStatus::Different(remote) => {
            tracing::warn!(
                sender = %remote,
                local = crate::APP_VERSION,
                "书库与阅读器版本不一致（书库转发打开请求）"
            );
            Some(crate::tr!(
                "书库版本 {} 与当前阅读器 {} 不一致：建议退出阅读器后用同一版本打开",
                remote,
                crate::APP_VERSION,
            ))
        }
        crate::common::VersionStatus::Unknown => {
            tracing::warn!("收到旧版本书库的打开请求（没有报告版本）");
            Some(crate::tr!(
                "收到的打开请求来自旧版本书库（没有报告版本）：建议书库与阅读器用同一版本"
            ))
        }
    }
}

#[cfg(test)]
mod version_notice_tests {
    use super::*;

    #[test]
    fn sender_version_compared_against_reader_version() {
        assert!(
            version_notice_for_sender(Some(crate::APP_VERSION)).is_none(),
            "版本一致不该提示"
        );
        let different = version_notice_for_sender(Some("0.9.9")).expect("版本不同要提示");
        assert!(
            different.contains("0.9.9") && different.contains(crate::APP_VERSION),
            "提示里应带上双方版本：{different}"
        );
        let unknown = version_notice_for_sender(None).expect("旧书库（无版本）要提示");
        assert!(
            unknown.contains("旧版本"),
            "旧书库要提示用同一版本：{unknown}"
        );
    }
}

#[cfg(test)]
mod open_channel_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// 单实例关闭：不绑定打开通道（第二个进程也能开自己的窗口），也不留下 socket。
    #[test]
    fn single_instance_off_never_binds_the_open_channel() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(matches!(
            start_open_channel(dir.path(), false),
            OpenChannelStart::Disabled
        ));
        assert!(matches!(
            start_open_channel(dir.path(), false),
            OpenChannelStart::Disabled
        ));
        assert!(
            !comic_core::open_channel::reader_open_socket_path(dir.path()).exists(),
            "关掉单实例不应留下 socket 文件"
        );
    }

    /// 单实例开着：第一个实例抢到通道，第二个拿到 `Occupied`（调用方走转发 / 退出）。
    #[test]
    fn single_instance_on_binds_once_and_reports_occupied() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = start_open_channel(dir.path(), true);
        assert!(
            matches!(first, OpenChannelStart::Listening(_)),
            "第一个实例应抢到打开通道"
        );
        let second = start_open_channel(dir.path(), true);
        assert!(
            matches!(second, OpenChannelStart::Occupied(_)),
            "第二个实例应发现通道被占用"
        );
    }
}
