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
///
/// `Card(w)` 里的 `w` 是**量化后的交付宽度**（见 [`card_cover_width`]）：卡片尺寸可调
/// （用户 2026-10-04 的缩略图滑块），但缓存条目不能按像素级宽度膨胀——按档取整后，
/// 同一档只解码一次，拖动滑块最多多出几档缓存。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoverKind {
    /// 网格卡片（2:3）：交付宽度按卡片逻辑宽度 × 屏幕像素比量化。
    Card(u32),
    /// 信息面板详情（2:3）：整栏宽大图 + Retina 余量。
    Detail,
    /// 「继续阅读」横幅（LIB-17）：小图（2:3，Retina 余量已含在尺寸里）。
    Banner,
    /// 窗口背景（LIB-37）：刻意交付**低分辨率**（宽度按模糊档量化），
    /// 由 Slint 双线性放大成柔和的背景（Slint 端没有真正的模糊滤镜）。
    Background(u32),
}

impl CoverKind {
    /// 目标尺寸（`FitMode::Contain`，保持原图宽高比；只做上限约束）。
    pub fn target(self) -> (u32, u32) {
        match self {
            // 卡片封面一律 2:3（`card.slint` 的封面框就是 root.width * 1.5）
            CoverKind::Card(width) => (width, (width * 3).div_ceil(2)),
            CoverKind::Detail => (512, 768),
            // 横幅里每本只占 ~56×84 逻辑像素；交付 112×168 在 2x 屏上刚好够
            CoverKind::Banner => (112, 168),
            CoverKind::Background(width) => (width, (width * 3).div_ceil(2)),
        }
    }
}

/// 背景封面的交付宽度：模糊值越大，交付分辨率越低（Slint 放大的插值就是「模糊」）。
///
/// 档位是固定枚举（缓存键有限）；模糊语义与 Tauri 版的 CSS `filter: blur()` 不同——
/// 这里是**近似**：低分辨率 + 双线性放大，边缘不会有高斯核那么干净，配合不透明度与
/// 遮罩在背景里看不出来（见 `docs/05` LIB-37 的 Slint 版说明）。
pub fn background_cover_width(blur: f64) -> u32 {
    const PRESETS: [(f64, u32); 6] = [
        (4.0, 512),
        (10.0, 256),
        (18.0, 128),
        (26.0, 96),
        (34.0, 64),
        (f64::INFINITY, 32),
    ];
    let blur = blur.max(0.0);
    PRESETS
        .into_iter()
        .find(|(threshold, _)| blur <= *threshold)
        .map(|(_, width)| width)
        .unwrap_or(32)
}

/// 卡片封面的交付宽度：把「卡片逻辑宽度 × 屏幕像素比」量化到固定档位。
///
/// - 档位是**磁盘封面源图（512×768，见 `comic_library_core::cover::COVER_WIDTH`）以内的
///   等比采样**：再大只是把源图放大，没有信息量，所以上限就是 512；
/// - 取「不小于所需像素的最小档」：卡片在 Retina 下按 2× 像素显示，交付不足会糊
///   （此前固定 256×384，150px 卡片在 2x 下需要 300px —— 已经偏软，这次一起修正）；
/// - 量化保证缓存键有限：滑块 16 档 → 最多 5 种封面档位。
pub fn card_cover_width(card_target_width: f32, scale_factor: f32) -> u32 {
    const PRESETS: [u32; 5] = [192, 256, 320, 384, 512];
    let needed = (card_target_width.max(1.0) * scale_factor.max(1.0)).ceil() as u32;
    PRESETS
        .into_iter()
        .find(|preset| *preset >= needed)
        .unwrap_or(512)
}

/// 封面缓存与请求的键：漫画 id 只在单个库内唯一（每个库有独立的
/// `.kwcomic/library.db`，`comic.id` 都从 1 开始），跨库复用必须带上库根，
/// 否则切库后同 id 会读到上一个库的封面；`kind` 分开两种尺寸（同一部漫画两张图并存）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CoverKey {
    pub library_root: PathBuf,
    pub comic_id: i64,
    pub kind: CoverKind,
    /// UI 侧封面代际：换封面/重置/自定义封面时递增。
    /// 防止旧异步请求回投覆盖新图。
    pub epoch: u64,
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
    let expected_relative = cover_relative_path(&hash, cover_stamp);
    // cover_file 必须正好对应当前 hash + coverStamp；历史记录/手工编辑若指向
    // 另一张缩略图，继续读下去会把别的漫画封面显示到这张卡片上。
    let mut path = cover_file
        .filter(|cover_file| cover_file == &expected_relative)
        .map(|cover_file| cover_dir.join(cover_file));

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

#[cfg(test)]
mod card_cover_width_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{background_cover_width, card_cover_width};

    #[test]
    fn quantizes_to_the_smallest_sufficient_preset() {
        // 默认档（150px 卡片）在 2x 下需要 300px → 取 320 档（此前固定 256，偏软）
        assert_eq!(card_cover_width(150.0, 2.0), 320);
        // 1x 屏幕：150px 只需要 150 → 192 档就够
        assert_eq!(card_cover_width(150.0, 1.0), 192);
        assert_eq!(card_cover_width(96.0, 1.0), 192, "最小档保底");
        assert_eq!(
            card_cover_width(260.0, 2.0),
            512,
            "520 超过源图宽度 → 封顶 512"
        );
        assert_eq!(card_cover_width(192.0, 2.0), 384, "恰好命中档位");
        assert_eq!(card_cover_width(200.0, 2.0), 512, "400 超过 384 → 取 512");
    }

    #[test]
    fn stays_within_the_disk_cover_source() {
        // 磁盘封面源图是 512×768（comic_library_core::cover）：交付宽度不该超过它
        for target in [110.0, 150.0, 200.0, 260.0] {
            for scale in [1.0, 2.0, 3.0] {
                let width = card_cover_width(target, scale);
                assert!(width <= 512, "{target}px @{scale}x → {width}");
            }
        }
    }

    /// 背景封面：模糊越大交付越小（单调不增），且都在固定档位里。
    #[test]
    fn background_width_shrinks_with_blur_and_stays_quantized() {
        const STEPS: [f64; 9] = [0.0, 4.0, 5.0, 10.0, 18.0, 26.0, 34.0, 40.0, 100.0];
        let widths: Vec<u32> = STEPS
            .iter()
            .map(|blur| background_cover_width(*blur))
            .collect();
        assert_eq!(widths, vec![512, 512, 256, 256, 128, 96, 64, 32, 32]);
        for pair in widths.windows(2) {
            assert!(pair[1] <= pair[0], "模糊变大不能更清晰：{widths:?}");
        }
        assert_eq!(background_cover_width(-5.0), 512, "负值当 0（清晰）");
    }
}
