//! 库目录文件监听（GAP-P2-5）：notify 递归监听库根 → 1.5s 去抖 → 自动增量扫描。
//!
//! 数据来源：文件系统事件（`notify`）；消费方：`auto_scan_async`（app/scan.rs）。
//! 必须忽略 `.comiclibrarian/` 下的事件——扫描本身就在写库文件，否则会自我触发死循环。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use notify::Watcher;
use std::time::{Duration, Instant};

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::covers::*;
#[allow(unused_imports)]
use super::delete::*;
#[allow(unused_imports)]
use super::duplicates::*;
#[allow(unused_imports)]
use super::lifecycle::*;
#[allow(unused_imports)]
use super::maintenance::*;
#[allow(unused_imports)]
use super::metadata::*;
#[allow(unused_imports)]
use super::numbers::*;
#[allow(unused_imports)]
use super::organize::*;
#[allow(unused_imports)]
use super::refresh::*;
#[allow(unused_imports)]
use super::rows::*;
#[allow(unused_imports)]
use super::scan::*;
#[allow(unused_imports)]
use super::selection::*;
#[allow(unused_imports)]
use super::sidebar::*;
#[allow(unused_imports)]
use super::stats::*;
#[allow(unused_imports)]
use super::status::*;
#[allow(unused_imports)]
use super::taxonomy::*;
#[allow(unused_imports)]
use super::view::*;
use super::*;

/// 去抖窗口（docs/12 P2-5：拖入 3 个 CBZ，2s 内出现在网格）。
const DEBOUNCE: Duration = Duration::from_millis(1500);

/// 开始监听一个库目录（换库时自动停掉上一个）。
pub(super) fn start_watching(inner: Arc<Inner>, weak: slint::Weak<AppWindow>, root: PathBuf) {
    if let Ok(mut slot) = inner.watch_cancel.lock()
        && let Some(previous) = slot.take()
    {
        previous.store(true, Ordering::Relaxed);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = inner.watch_cancel.lock() {
        *slot = Some(Arc::clone(&cancel));
    }

    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    let metadata_dir = std::ffi::OsStr::new(METADATA_DIR);
    let watcher =
        notify::recommended_watcher(move |event: Result<notify::Event, notify::Error>| {
            let Ok(event) = event else {
                return;
            };
            // 元数据目录 / 隐藏文件（含我们自己的 .tmp）不触发扫描
            let relevant = event.paths.iter().any(|path| {
                let is_metadata = path
                    .components()
                    .any(|part| part.as_os_str() == metadata_dir);
                let hidden = path
                    .file_name()
                    .map(|name| name.to_string_lossy().starts_with('.'))
                    .unwrap_or(false);
                !is_metadata && !hidden
            });
            if relevant {
                let _ = sender.send(());
            }
        });
    let Ok(mut watcher) = watcher else {
        tracing::warn!("文件监听未启动（notify 初始化失败）");
        return;
    };
    let watched_root = root.clone();
    if let Err(error) = watcher.watch(&watched_root, notify::RecursiveMode::Recursive) {
        tracing::warn!(root = %watched_root.display(), %error, "文件监听未启动");
        return;
    }
    tracing::info!(root = %watched_root.display(), "库目录监听已启动（1.5s 去抖）");

    std::thread::spawn(move || {
        // watcher 必须活到监听结束，移进线程里持有
        let _watcher = watcher;
        while !cancel.load(Ordering::Relaxed) {
            match receiver.recv_timeout(Duration::from_millis(500)) {
                Ok(()) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            // 去抖：窗口内继续吸收事件，最后一次事件后 1.5s 才扫描
            let mut deadline = Instant::now() + DEBOUNCE;
            while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
                match receiver.recv_timeout(remaining) {
                    Ok(()) => deadline = Instant::now() + DEBOUNCE,
                    Err(_) => break,
                }
            }
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if inner.auto_scan_paused.load(Ordering::Relaxed) {
                tracing::debug!("自动更新已暂停，跳过本次自动扫描");
                continue;
            }
            tracing::info!("检测到库目录变化，开始自动增量扫描");
            auto_scan_async(Arc::clone(&inner), weak.clone());
        }
        tracing::debug!("库目录监听已停止");
    });
}
