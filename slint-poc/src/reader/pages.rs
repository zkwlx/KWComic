//! 页面渲染服务：解码 → 双页合成 → 滤镜/旋转 → 缩放 → RGBA 像素。
//!
//! 对应 `docs/11` 第 3.3 节的像素交付路径：不经过 JPEG 编码，直接给 Slint 纹理上传。
//! 解码与缩放都在工作线程里做，UI 线程只创建 `slint::Image`。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use comic_imaging::{
    Filters, FitMode, ResizeAlgorithm, Rotation, apply_filters, apply_rotation, compose_horizontal,
    fit_size, resize_to,
};
use comic_reader_core::{ReaderSession, decode_page_bytes, layout::ReadingDirection};
use image::RgbaImage;

use crate::common::LruCache;

/// 键 =（会话 id, 页码），值 = 解码后的源图（多线程共享，锁粒度很短）。
type DecodeCache = LruCache<(String, u32), Arc<RgbaImage>>;
type SharedDecodeCache = Arc<Mutex<DecodeCache>>;

/// 渲染像素预算（约 16M 像素 = 64 MB RGBA）。
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
/// 单边像素上限。
const MAX_DIMENSION: u32 = 4096;
/// 连续滚动模式的预算：一屏里会同时挂若干页，必须更省（约 6M 像素 = 24 MB）。
const MAX_PIXELS_CONTINUOUS: u64 = 6 * 1024 * 1024;
const MAX_DIMENSION_CONTINUOUS: u32 = 2048;
/// 设备像素比上限（Retina 2× 足够；再高只是白吃内存）。
pub const MAX_SCALE: f32 = 2.0;
/// 解码后的源图缓存条数（一张 4K 页 ≈ 96 MB，不能多留）。
const DECODE_CACHE: usize = 2;
/// 超过这个像素数的页不进解码缓存。
const DECODE_CACHE_MAX_PIXELS: u64 = 20 * 1024 * 1024;

/// 一次渲染的输入参数（同时用于缓存键去重）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderSpec {
    /// 页面区逻辑尺寸。
    pub viewport: (f32, f32),
    /// 设备像素比（已按 [`MAX_SCALE`] 截断）。
    pub scale: f32,
    pub fit: FitMode,
    pub zoom: f32,
    /// true = 原始尺寸（1 逻辑像素对 1 源像素），忽略 fit 与 zoom。
    pub original: bool,
    pub filters: Filters,
    pub rotation: Rotation,
    pub direction: ReadingDirection,
}

impl RenderSpec {
    fn scale_limited(&self) -> f32 {
        self.scale.clamp(1.0, MAX_SCALE)
    }
}

/// 渲染任务。
pub struct Job {
    pub key: RenderKey,
    pub session: Arc<Mutex<ReaderSession>>,
    /// 1 起的页码；双页模式是 `[左, 右]`，单页/连续是单元素。
    pub pages: Vec<u32>,
    pub spec: RenderSpec,
    /// 连续模式：按视口宽度适配，高度按原图比例。
    pub continuous: bool,
}

/// 缓存键：会话 + 页 + 渲染参数。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RenderKey {
    pub generation: u64,
    pub session_id: String,
    pub pages: Vec<u32>,
    pub viewport: (u32, u32),
    pub scale_milli: u32,
    pub fit: u8,
    pub original: bool,
    pub continuous: bool,
    /// 0 = 页面，1 = 缩略图。
    pub purpose: u8,
    pub zoom_milli: u32,
    pub filters: (i16, i16, i16),
    pub rotation: u16,
    pub direction: u8,
}

impl RenderKey {
    pub fn new(
        generation: u64,
        session_id: &str,
        pages: &[u32],
        spec: &RenderSpec,
        continuous: bool,
        purpose: u8,
    ) -> Self {
        Self {
            generation,
            session_id: session_id.to_string(),
            pages: pages.to_vec(),
            viewport: (spec.viewport.0 as u32, spec.viewport.1 as u32),
            scale_milli: (spec.scale_limited() * 1000.0) as u32,
            fit: fit_code(spec.fit),
            original: spec.original,
            continuous,
            purpose,
            zoom_milli: (spec.zoom * 1000.0) as u32,
            filters: (
                spec.filters.brightness,
                spec.filters.contrast,
                spec.filters.gamma,
            ),
            rotation: rotation_degrees(spec.rotation),
            direction: match spec.direction {
                ReadingDirection::LeftToRight => 0,
                ReadingDirection::RightToLeft => 1,
            },
        }
    }
}

fn fit_code(fit: FitMode) -> u8 {
    match fit {
        FitMode::Contain => 0,
        FitMode::Cover => 1,
        FitMode::Width => 2,
        FitMode::Height => 3,
    }
}

/// 渲染结果：RGBA8 像素 + 逻辑显示尺寸。
pub struct RenderedPixels {
    pub key: RenderKey,
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Slint 侧按这个逻辑尺寸摆放（物理像素 ÷ 设备像素比）。
    pub display: (f32, f32),
    /// 失败原因（此时 `pixels` 为空）。
    pub error: Option<String>,
}

/// 工作池（与书库的封面池同构：多个 worker 抢一个队列）。
pub struct PageService {
    sender: Sender<Job>,
    decode_cache: SharedDecodeCache,
}

impl PageService {
    pub fn new(workers: usize, on_ready: Arc<dyn Fn(RenderedPixels) + Send + Sync>) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel::<Job>();
        let receiver: Arc<Mutex<Receiver<Job>>> = Arc::new(Mutex::new(receiver));
        let decode_cache: SharedDecodeCache = Arc::new(Mutex::new(LruCache::new(DECODE_CACHE)));
        for _ in 0..workers.max(1) {
            let receiver = Arc::clone(&receiver);
            let on_ready = Arc::clone(&on_ready);
            let decode_cache = Arc::clone(&decode_cache);
            std::thread::spawn(move || {
                loop {
                    let job = {
                        let Ok(guard) = receiver.lock() else { break };
                        guard.recv()
                    };
                    let Ok(job) = job else { break };
                    let key = job.key.clone();
                    let rendered = render(&job, &decode_cache);
                    let result = match rendered {
                        Ok((image, display)) => RenderedPixels {
                            key,
                            width: image.width(),
                            height: image.height(),
                            pixels: image.into_raw(),
                            display,
                            error: None,
                        },
                        Err(error) => RenderedPixels {
                            key,
                            width: 0,
                            height: 0,
                            pixels: Vec::new(),
                            display: (0.0, 0.0),
                            error: Some(error),
                        },
                    };
                    on_ready(result);
                }
            });
        }
        Self {
            sender,
            decode_cache,
        }
    }

    pub fn submit(&self, job: Job) {
        if let Err(error) = self.sender.send(job) {
            tracing::warn!(error = %error, "页面渲染任务发送失败");
        }
    }

    /// 清空解码缓存（换漫画 / 换滤镜时调用）。
    pub fn clear_decode_cache(&self) {
        if let Ok(mut cache) = self.decode_cache.lock() {
            cache.clear();
        }
    }
}

fn rotation_degrees(rotation: Rotation) -> u16 {
    match rotation {
        Rotation::None => 0,
        Rotation::Cw90 => 90,
        Rotation::Cw180 => 180,
        Rotation::Cw270 => 270,
    }
}

/// 渲染一屏：返回像素与逻辑显示尺寸。
fn render(job: &Job, decode_cache: &SharedDecodeCache) -> Result<(RgbaImage, (f32, f32)), String> {
    let (session_id, page_count, direction, source) = {
        let guard = job.session.lock().map_err(|_| "会话锁失效".to_string())?;
        if guard.id != job.key.session_id {
            return Err("会话已切换".to_string());
        }
        (
            guard.id.clone(),
            guard.page_count,
            guard.state.layout.direction,
            Arc::clone(&guard.source),
        )
    };

    // 1. 解码（带缓存）
    let mut images: Vec<Arc<RgbaImage>> = Vec::with_capacity(job.pages.len());
    for page in &job.pages {
        if *page == 0 || *page > page_count {
            return Err(format!("第 {page} 页不存在（共 {page_count} 页）"));
        }
        let cached = decode_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(&(session_id.clone(), *page)).cloned());
        if let Some(image) = cached {
            images.push(image);
            continue;
        }
        let bytes = source
            .read_page((*page - 1) as usize)
            .map_err(|error| format!("读取第 {page} 页失败：{error}"))?;
        let decoded =
            decode_page_bytes(&bytes).map_err(|error| format!("解码第 {page} 页失败：{error}"))?;
        let image = Arc::new(decoded);
        if u64::from(image.width()) * u64::from(image.height()) <= DECODE_CACHE_MAX_PIXELS
            && let Ok(mut cache) = decode_cache.lock()
        {
            cache.insert((session_id.clone(), *page), Arc::clone(&image));
        }
        images.push(image);
    }

    // 2. 双页合成（RTL 时第一页在右）
    let composed: RgbaImage = match images.as_slice() {
        [only] => (**only).clone(),
        [first, second] => {
            let gap = (job.spec.scale_limited() * 8.0).round().max(1.0) as u32;
            match direction {
                ReadingDirection::LeftToRight => {
                    compose_horizontal(first, Some(second), gap, [0, 0, 0])
                }
                ReadingDirection::RightToLeft => {
                    compose_horizontal(second, Some(first), gap, [0, 0, 0])
                }
            }
        }
        _ => return Err("一次最多渲染两页".to_string()),
    };

    // 3. 滤镜 + 旋转
    let mut image = composed;
    if !job.spec.filters.is_none() {
        apply_filters(&mut image, &job.spec.filters);
    }
    let image = if job.spec.rotation == Rotation::None {
        image
    } else {
        apply_rotation(&image, job.spec.rotation)
    };

    // 4. 目标尺寸（逻辑尺寸 × 设备像素比，再做像素预算裁剪）
    let viewport = (job.spec.viewport.0.max(32.0), job.spec.viewport.1.max(32.0));
    let zoom = job.spec.zoom.clamp(0.25, 8.0);
    let display = if job.continuous {
        // 连续滚动：按宽度适配，高度按原图比例
        let width = viewport.0;
        let height = width * (image.height() as f32 / image.width().max(1) as f32);
        (width, height)
    } else if job.spec.original {
        (image.width() as f32, image.height() as f32)
    } else {
        let target = (viewport.0 * zoom, viewport.1 * zoom);
        let fitted = fit_size(
            (image.width(), image.height()),
            (
                target.0.round().max(1.0) as u32,
                target.1.round().max(1.0) as u32,
            ),
            job.spec.fit,
            true,
        );
        (fitted.0 as f32, fitted.1 as f32)
    };

    let scale = job.spec.scale_limited();
    let mut width = (display.0 * scale).round().max(1.0) as u32;
    let mut height = (display.1 * scale).round().max(1.0) as u32;
    (width, height) = if job.continuous {
        clamp_pixels_with(
            width,
            height,
            MAX_DIMENSION_CONTINUOUS,
            MAX_PIXELS_CONTINUOUS,
        )
    } else {
        clamp_pixels_with(width, height, MAX_DIMENSION, MAX_PIXELS)
    };
    let image = resize_to(&image, (width, height), ResizeAlgorithm::Lanczos3)
        .map_err(|error| format!("缩放失败：{error}"))?;
    // 实际像素可能被 clamp 改小，回算逻辑尺寸，保证 Slint 侧等比
    let display = (image.width() as f32 / scale, image.height() as f32 / scale);
    Ok((image, display))
}

/// 把渲染尺寸压进像素预算（长条页尤其重要）。
fn clamp_pixels_with(width: u32, height: u32, max_dimension: u32, max_pixels: u64) -> (u32, u32) {
    let mut width = width.max(1);
    let mut height = height.max(1);
    if width > max_dimension || height > max_dimension {
        let ratio = (max_dimension as f32 / width as f32).min(max_dimension as f32 / height as f32);
        width = ((width as f32 * ratio).round() as u32).max(1);
        height = ((height as f32 * ratio).round() as u32).max(1);
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > max_pixels {
        let ratio = (max_pixels as f64 / pixels as f64).sqrt();
        width = ((width as f64 * ratio).round() as u32).max(1);
        height = ((height as f64 * ratio).round() as u32).max(1);
    }
    (width, height)
}
