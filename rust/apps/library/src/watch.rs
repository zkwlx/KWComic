//! 库内容监听（M3-15 的“监听”一档：文件系统事件 → 增量扫描 → 通知前端）。
//!
//! 数据来源：`notify` 看到的库根目录事件；消费方：书库前端（收到 `library-changed` 后刷新网格与侧栏）。
//! 规则：忽略 `.comiclibrarian/` 内的事件（库自己的缓存/数据库会持续产生写事件）；事件按 1.5 s 去抖，
//! 避免编辑器/解压工具连续写入时触发多次扫描；扫描失败只记日志（轮询兜底仍在）。

use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use comic_library_core::{ScanOptions, scan_library};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tauri::{Emitter, Manager};

use crate::LibraryState;

/// 去抖窗口：最后一个事件之后静默这么久才扫描。
const DEBOUNCE: Duration = Duration::from_millis(1_500);

/// 监听句柄：持有 watcher（drop 即停止监听）与工作线程。
pub struct LibraryWatcher {
    _watcher: RecommendedWatcher,
    _worker: std::thread::JoinHandle<()>,
}

/// 事件是否应忽略（库自己的元数据目录）。
pub fn should_ignore(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == comic_library_core::METADATA_DIR)
}

/// 开始监听库根目录；返回的句柄需要一直持有。
pub fn start(app: &tauri::AppHandle, root: PathBuf) -> Result<LibraryWatcher, notify::Error> {
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let Ok(event) = event else { return };
        if event.paths.iter().any(|path| !should_ignore(path)) {
            let _ = sender.send(());
        }
    })?;
    watcher.watch(&root, RecursiveMode::Recursive)?;

    let handle = app.clone();
    let worker = std::thread::spawn(move || {
        tracing::info!(root = %root.display(), "库内容监听已启动");
        loop {
            // 阻塞等第一个事件；通道断开（watcher 被 drop）时退出线程
            if receiver.recv().is_err() {
                return;
            }
            let mut deadline = Instant::now() + DEBOUNCE;
            loop {
                let timeout = deadline.saturating_duration_since(Instant::now());
                match receiver.recv_timeout(timeout) {
                    Ok(()) => deadline = Instant::now() + DEBOUNCE,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            scan_and_notify(&handle);
        }
    });

    Ok(LibraryWatcher {
        _watcher: watcher,
        _worker: worker,
    })
}

/// 触发一次增量扫描并把结果发给前端。
fn scan_and_notify(app: &tauri::AppHandle) {
    let state = app.state::<LibraryState>();
    let Ok(store) = state.store() else {
        return;
    };
    tracing::info!("检测到库内容变化，开始增量扫描");
    match scan_library(&store, ScanOptions::default()) {
        Ok(summary) => {
            tracing::info!(
                added = summary.added,
                updated = summary.updated,
                skipped = summary.skipped,
                failed = summary.failed,
                missing = summary.missing,
                "监听触发的扫描完成"
            );
            if let Err(err) = app.emit("library-changed", summary) {
                tracing::warn!(error = %err, "库变化事件发送失败");
            }
        }
        Err(err) => tracing::warn!(error = %err, "监听触发的扫描失败（轮询兜底仍有效）"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_metadata_directory_events() {
        assert!(should_ignore(Path::new(
            "/libs/a/.comiclibrarian/library.db"
        )));
        assert!(should_ignore(Path::new(
            "/libs/a/.comiclibrarian/cache/thumbs/ab/x-0.jpg"
        )));
        assert!(!should_ignore(Path::new("/libs/a/连载/01.cbz")));
    }
}
