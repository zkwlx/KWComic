//! 阅读状态落库（进度 / 逐页旋转 / 图像调整）与对应提示文案。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。全部在后台线程执行：会话状态写进阅读器
//! 状态库后，进度还会给书库发一条通知（`comic_core::open_channel`），让统计与
//! 「继续阅读」及时跟上；UI 线程不碰 SQLite。

use super::*;

pub(super) fn persist_progress_async(inner: Arc<Inner>, id: String, hash: String, page: u32) {
    // 无痕阅读（READ-31）：不排进度写入（也不发书库通知）
    if inner.incognito.load(Ordering::Relaxed) {
        tracing::debug!(page, "无痕阅读：跳过进度写入");
        return;
    }
    let generation = inner.progress_generation.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(350));
        if inner.progress_generation.load(Ordering::SeqCst) != generation {
            return;
        }
        // 防抖期间可能刚打开无痕：再查一次
        if inner.incognito.load(Ordering::Relaxed) {
            tracing::debug!(page, "无痕阅读：跳过进度写入（防抖期间开启）");
            return;
        }
        match inner.manager.set_progress(&id, page, false) {
            Ok(_) => {
                let socket =
                    comic_core::open_channel::library_progress_socket_path(&inner.data_root);
                if let Err(error) = comic_core::open_channel::send_progress_notice(&socket, &hash) {
                    tracing::debug!(%error, "书库没在监听进度通知（正常）");
                }
            }
            Err(error) => tracing::warn!(%error, "进度写入失败"),
        }
    });
}

/// 「已把旋转应用到全部页」的提示文案。
///
/// 单独抽出来是为了让文案能被单测盯住：浮层 3 秒自动消失，整机高负载时集成测试
/// 可能一次事件循环就跨过这 3 秒（投递与过期撞在同一帧），不该让界面时序决定文案对错。
pub(super) fn rotation_applied_toast(degrees: u16) -> String {
    crate::tr!("已把旋转应用到全部页（{}°）", degrees)
}

/// 逐页旋转落库（READ-10）：`page = Some` 只写这一页的覆盖，`None` 应用到全部页并清空覆盖。
pub(super) fn persist_rotation(inner: Arc<Inner>, id: String, page: Option<u32>, degrees: u16) {
    std::thread::spawn(move || {
        if let Err(error) = inner.manager.set_rotation(&id, page, degrees) {
            tracing::warn!(%error, "旋转写入失败");
        }
    });
}

pub(super) fn save_image_options(
    inner: Arc<Inner>,
    id: String,
    filters: Filters,
    rotation: Rotation,
) {
    std::thread::spawn(move || {
        if let Err(error) = inner.manager.set_image_options(&id, filters, rotation) {
            tracing::warn!(%error, "图像调整写入失败");
        }
    });
}
