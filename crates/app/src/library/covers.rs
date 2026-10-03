//! 封面加载：文件 → 解码 → 缩放 → RGBA 像素（docs/11 第 3.3 节）。
//!
//! 解码与缩放都在后台线程做，UI 线程只做 `Image::from_rgba8` 与模型写入。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

use comic_imaging::{FitMode, ResizeAlgorithm, decode, fit_size, resize_to};
use comic_library_core::LibraryStore;
use comic_library_core::cover::{cover_relative_path, extract_cover_at};

/// 封面的用途：网格卡片（小图，数量多）与信息面板详情（大图，同一时刻只有一张）。
///
/// 两种尺寸**分开解码、分开缓存**：详情栏的封面框是整栏宽的 2:3（约 292×438 逻辑像素，
/// Retina 2x 下 ~584×876 物理像素），把 256×384 的卡片封面直接放大到那里会发糊
/// （用户 2026-10-03 反馈）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoverKind {
    /// 网格卡片（2:3）：160px 卡片在 Retina 下的预算。
    Card,
    /// 信息面板详情（2:3）：整栏宽大图 + Retina 余量。
    Detail,
}

impl CoverKind {
    /// 目标尺寸（`FitMode::Contain`，保持原图宽高比；只做上限约束）。
    pub fn target(self) -> (u32, u32) {
        match self {
            CoverKind::Card => (256, 384),
            CoverKind::Detail => (512, 768),
        }
    }
}

/// 封面缓存与请求的键：漫画 id 只在单个库内唯一（每个库有独立的
/// `.kwcomic/library.db`，`comic.id` 都从 1 开始），跨库复用必须带上库根，
/// 否则切库后同 id 会读到上一个库的封面；`kind` 分开两种尺寸（同一部漫画两张图并存）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CoverKey {
    pub library_root: PathBuf,
    pub comic_id: i64,
    pub kind: CoverKind,
}

/// 一张解码好的封面（RGBA8）。
pub struct CoverReady {
    pub key: CoverKey,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

struct Request {
    store: Arc<LibraryStore>,
    key: CoverKey,
}

/// 封面工作池：多个 worker 抢一个请求队列（解码是 CPU 密集，池子避免阻塞 UI）。
pub struct CoverService {
    sender: Sender<Request>,
}

impl CoverService {
    pub fn new(workers: usize, on_ready: Arc<dyn Fn(CoverReady) + Send + Sync>) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel::<Request>();
        let receiver = Arc::new(std::sync::Mutex::new(receiver));
        for _ in 0..workers.max(1) {
            let receiver: Arc<std::sync::Mutex<Receiver<Request>>> = Arc::clone(&receiver);
            let on_ready = Arc::clone(&on_ready);
            std::thread::spawn(move || {
                loop {
                    let request = {
                        let Ok(guard) = receiver.lock() else { break };
                        guard.recv()
                    };
                    let Ok(request) = request else { break };
                    if let Some(ready) = load(&request.store, &request.key) {
                        on_ready(ready);
                    }
                }
            });
        }
        Self { sender }
    }

    /// 请求一张封面（重复请求由调用方去重）。
    pub fn request(&self, store: Arc<LibraryStore>, key: CoverKey) {
        if let Err(error) = self.sender.send(Request { store, key }) {
            tracing::warn!(error = %error, "封面请求发送失败");
        }
    }
}

/// 读取（必要时先生成）封面缓存文件，再解码成目标尺寸的 RGBA。
fn load(store: &LibraryStore, key: &CoverKey) -> Option<CoverReady> {
    let comic_id = key.comic_id;
    let (cover_file, cover_stamp, _attempts) = store.cover_state(comic_id).ok()?;
    let (_comic_path, hash, cover_page, _stamp) = store.comic_cover_state(comic_id).ok()?;
    let cover_dir = store.cover_dir();
    let mut path = cover_file.map(|cover_file| cover_dir.join(cover_file));

    let missing_file = match &path {
        Some(path) => !path.is_file(),
        None => true,
    };
    if missing_file {
        // 扫描时没生成封面（或换过封面页）→ 现取一次并写回缓存与库
        let comic_path = store.comic_absolute_path(comic_id).ok()?;
        let extracted = extract_cover_at(
            &comic_path,
            &cover_dir,
            &hash,
            cover_page,
            cover_stamp,
            crate::common::pdfium::locate_library().as_deref(),
        )
        .ok()?;
        if let Err(error) = store.set_cover_state(
            comic_id,
            Some(&cover_relative_path(&hash, cover_stamp)),
            cover_stamp,
            0,
        ) {
            tracing::warn!(comic_id, error = %error, "写回封面路径失败（不影响显示）");
        }
        path = Some(extracted);
    }

    let bytes = std::fs::read(path?).ok()?;
    let image = decode(&bytes).ok()?.image;
    let (target_width, target_height) = key.kind.target();
    let target = fit_size(
        (image.width(), image.height()),
        (target_width, target_height),
        FitMode::Contain,
        false,
    );
    let image = if (image.width(), image.height()) == target {
        image
    } else {
        resize_to(&image, target, ResizeAlgorithm::Lanczos3).ok()?
    };
    Some(CoverReady {
        key: key.clone(),
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    })
}
