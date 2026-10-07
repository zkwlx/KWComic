//! 像素管线（`crates/app/src/reader/pages.rs` 的子模块）：读取页字节 → 解码 → 双页合成 →
//! 滤镜 / 旋转 → 缩放 → RGBA 交付，以及像素预算钳制。
//!
//! 由渲染工作线程调用；调度与去重（谁在跑、要不要跑）在父模块 `PageService` / `Inflight`。
//! 这里不做缓存决策，只按 `Job` 给出的参数产出像素。

use super::*;

/// 直接渲染来源（PDF）单页渲染宽度的上限：真正的预算钳制在合成之后，
/// 这里只是防止「原始尺寸 + 大屏」把 pdfium 的渲染宽度推到离谱的值。
const DIRECT_RENDER_MAX_WIDTH: u32 = 4096;

pub(super) fn render(
    job: &Job,
    decode_cache: &SharedDecodeCache,
    stats: Option<&RenderStats>,
) -> Result<(RgbaImage, (f32, f32)), RenderFailure> {
    let started = Instant::now();
    let (mut read_ms, mut decode_ms) = (0.0_f64, 0.0_f64);
    let mut source_pixels = 0_u64;
    let (session_id, page_count, direction, source) = {
        let guard = job
            .session
            .lock()
            .map_err(|_| RenderFailure::Aborted("会话锁失效".to_string()))?;
        if guard.id != job.key.session_id {
            return Err(RenderFailure::Aborted("会话已切换".to_string()));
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
            return Err(RenderFailure::Aborted(crate::tr!(
                "第 {} 页不存在（共 {} 页）",
                page,
                page_count,
            )));
        }
        if source.renders_directly() {
            // PDF 这类来源没有字节页：按目标宽度直接渲染（`docs/16` D-PDF-2）。
            // 不进出解码缓存——渲染结果依赖目标宽度，缓存会串味；最终交付仍由完整参数键的
            // 交付缓存命中。
            let hint = source
                .page_meta((*page - 1) as usize)
                .and_then(|meta| meta.dimension_hint)
                .unwrap_or((1000, 1414));
            let target_width = direct_render_width(job, hint);
            let render_started = Instant::now();
            let rendered = source
                .render_page((*page - 1) as usize, target_width)
                .map_err(|error| RenderFailure::Page {
                    page: *page,
                    message: crate::tr!("渲染第 {} 页失败：{}", page, error),
                })?;
            decode_ms += render_started.elapsed().as_secs_f64() * 1000.0;
            source_pixels += u64::from(rendered.width()) * u64::from(rendered.height());
            images.push(Arc::new(rendered));
            continue;
        }
        let cached = decode_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(&(session_id.clone(), *page)).cloned());
        if let Some(image) = cached {
            source_pixels += u64::from(image.width()) * u64::from(image.height());
            images.push(image);
            continue;
        }
        let read_started = Instant::now();
        let bytes =
            source
                .read_page((*page - 1) as usize)
                .map_err(|error| RenderFailure::Page {
                    page: *page,
                    message: crate::tr!("读取第 {} 页失败：{}", page, error),
                })?;
        read_ms += read_started.elapsed().as_secs_f64() * 1000.0;
        let decode_started = Instant::now();
        let decoded = decode_page_bytes(&bytes).map_err(|error| RenderFailure::Page {
            page: *page,
            message: crate::tr!("解码第 {} 页失败：{}", page, error),
        })?;
        decode_ms += decode_started.elapsed().as_secs_f64() * 1000.0;
        source_pixels += u64::from(decoded.width()) * u64::from(decoded.height());
        let image = Arc::new(decoded);
        if u64::from(image.width()) * u64::from(image.height()) <= DECODE_CACHE_MAX_PIXELS
            && let Ok(mut cache) = decode_cache.lock()
        {
            cache.insert((session_id.clone(), *page), Arc::clone(&image));
        }
        images.push(image);
    }

    let transform_started = Instant::now();
    // 2. 逐页旋转（READ-10）：每页可以有自己的角度，必须在拼接前应用
    for (index, image) in images.iter_mut().enumerate() {
        let rotation = job.spec.rotations.get(index).copied().unwrap_or_default();
        if rotation != Rotation::None {
            *image = Arc::new(apply_rotation(image.as_ref(), rotation));
        }
    }

    // 2.5 自动裁白边（READ-32）：旋转之后、双页合成与缩放之前逐页裁——每页有自己的留白，
    // 裁完再拼/缩放，交付尺寸与显示比例都按内容框算。
    if job.spec.crop_borders {
        for image in images.iter_mut() {
            let (x, y, width, height) = comic_imaging::detect_content_box(image);
            if (x, y, width, height) != (0, 0, image.width(), image.height()) {
                *image = Arc::new(
                    image::imageops::crop_imm(image.as_ref(), x, y, width, height).to_image(),
                );
            }
        }
    }

    // 3. 双页合成（RTL 时第一页在右）
    //
    // 「适应页面」（默认）走**两页各自尽量大**的合成（用户 2026-10-05）：比例不同的两页
    // 各自撑满视口，短页不再被长页拖着一起缩；排不下时该函数内部退回整体等比（不裁切）。
    // 其它适配方式（宽度 / 高度 / 原始）保持原行为：先按源尺寸拼好，再由下面第 5 步统一缩放。
    let scale = job.spec.scale_limited();
    let zoom = job.spec.zoom.clamp(0.25, 8.0);
    let spread_maximized = job.pages.len() == 2 && matches!(job.spec.fit, FitMode::Contain);
    let spread_target = (
        (job.spec.viewport.0.max(32.0) * zoom * scale)
            .round()
            .max(1.0) as u32,
        (job.spec.viewport.1.max(32.0) * zoom * scale)
            .round()
            .max(1.0) as u32,
    );
    let budget = job.spec.budget_factor();
    let (max_dimension, max_pixels) = if job.continuous {
        (
            (MAX_DIMENSION_CONTINUOUS as f32 * budget).round() as u32,
            (MAX_PIXELS_CONTINUOUS as f64 * f64::from(budget)) as u64,
        )
    } else {
        (
            (MAX_DIMENSION as f32 * budget).round() as u32,
            (MAX_PIXELS as f64 * f64::from(budget)) as u64,
        )
    };
    let mut images = images.into_iter();
    // 区域化的双页最大化合成：整张画布的尺寸由排版直接算出，区域路径只合成区域那一块
    // （`docs/17` #5 第二步）——放大镜在双页模式下不再付「整屏缩放」的代价。
    let mut delivered_display: Option<(f32, f32)> = None;
    let composed: RgbaImage = match (images.next(), images.next()) {
        // 单页：解码缓存里只有这一份引用时直接拿走，省掉整页拷贝（4000×6000 一页 ≈ 4ms / 96 MB）
        (Some(only), None) => match Arc::try_unwrap(only) {
            Ok(image) => image,
            Err(shared) => (*shared).clone(),
        },
        (Some(first), Some(second)) => {
            let gap = (job.spec.scale_limited() * 8.0).round().max(1.0) as u32;
            let compose_error = |error: comic_imaging::ImagingError| RenderFailure::Page {
                page: job.pages.first().copied().unwrap_or(1),
                message: crate::tr!("双页合成失败：{}", error),
            };
            match direction {
                ReadingDirection::LeftToRight if spread_maximized => {
                    if let Some(region) = job.spec.region {
                        let plan = plan_spread_maximized(
                            [
                                (first.width(), first.height()),
                                (second.width(), second.height()),
                            ],
                            gap,
                            spread_target,
                        );
                        let (width, height) = clamp_pixels_with(
                            (f64::from(region.width) * f64::from(plan.canvas.0))
                                .round()
                                .max(1.0) as u32,
                            (f64::from(region.height) * f64::from(plan.canvas.1))
                                .round()
                                .max(1.0) as u32,
                            max_dimension,
                            max_pixels,
                        );
                        delivered_display = Some((width as f32 / scale, height as f32 / scale));
                        deliver_spread_region(SpreadRegionRequest {
                            left: &first,
                            right: &second,
                            gap,
                            canvas_target: spread_target,
                            algorithm: job.spec.algorithm,
                            region,
                            delivery: (width, height),
                        })
                        .map_err(compose_error)?
                    } else {
                        compose_spread_maximized(
                            &first,
                            &second,
                            gap,
                            spread_target,
                            job.spec.algorithm,
                        )
                        .map_err(compose_error)?
                    }
                }
                ReadingDirection::RightToLeft if spread_maximized => {
                    if let Some(region) = job.spec.region {
                        let plan = plan_spread_maximized(
                            [
                                (second.width(), second.height()),
                                (first.width(), first.height()),
                            ],
                            gap,
                            spread_target,
                        );
                        let (width, height) = clamp_pixels_with(
                            (f64::from(region.width) * f64::from(plan.canvas.0))
                                .round()
                                .max(1.0) as u32,
                            (f64::from(region.height) * f64::from(plan.canvas.1))
                                .round()
                                .max(1.0) as u32,
                            max_dimension,
                            max_pixels,
                        );
                        delivered_display = Some((width as f32 / scale, height as f32 / scale));
                        deliver_spread_region(SpreadRegionRequest {
                            left: &second,
                            right: &first,
                            gap,
                            canvas_target: spread_target,
                            algorithm: job.spec.algorithm,
                            region,
                            delivery: (width, height),
                        })
                        .map_err(compose_error)?
                    } else {
                        compose_spread_maximized(
                            &second,
                            &first,
                            gap,
                            spread_target,
                            job.spec.algorithm,
                        )
                        .map_err(compose_error)?
                    }
                }
                ReadingDirection::LeftToRight => {
                    compose_horizontal(&first, Some(&second), gap, [0, 0, 0])
                }
                ReadingDirection::RightToLeft => {
                    compose_horizontal(&second, Some(&first), gap, [0, 0, 0])
                }
            }
        }
        _ => {
            return Err(RenderFailure::Aborted("一次最多渲染两页".to_string()));
        }
    };

    // 4. 滤镜（合成后统一做：旋转已经逐页处理过了）
    let mut image = composed;
    if !job.spec.filters.is_none() {
        apply_filters(&mut image, &job.spec.filters);
    }
    let transform_ms = transform_started.elapsed().as_secs_f64() * 1000.0;

    // 5. 目标尺寸（逻辑尺寸 × 设备像素比，再做像素预算裁剪）
    let viewport = (job.spec.viewport.0.max(32.0), job.spec.viewport.1.max(32.0));
    let zoom = job.spec.zoom.clamp(0.25, 8.0);
    let display = if spread_maximized {
        // 双页最大化时合成尺寸已经是「按视口算好的结果」：直接换算逻辑尺寸，
        // 不能再 fit 一次（否则会把刚算好的两页比例关系又拉回整体缩放）
        (image.width() as f32 / scale, image.height() as f32 / scale)
    } else if job.continuous {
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
    // 整图目标（逻辑尺寸 × 设备像素比）：区域路径用它换算「与整图同一张交付图的裁块」，
    // 这样同一屏里「整图」和「区域」是同一个缩放比例，区域只是其中一块。
    let full_width = (display.0 * scale).round().max(1.0) as u32;
    let full_height = (display.1 * scale).round().max(1.0) as u32;
    let resize_started = Instant::now();
    let (image, display) = if let Some(delivered) = delivered_display {
        // 区域化的双页最大化合成：第 3 步已经按交付尺寸产出
        (image, delivered)
    } else if let Some(region) = job.spec.region {
        // 先裁后缩（`docs/17` #5 第一步）：交付尺寸 = 区域比例 × 整图目标（同一张图的裁块），
        // 像素预算按**裁块自己**的尺寸算——区域外的几十兆像素既不分配也不参与缩放。
        // 区域允许越出输入图（放大镜在页面边缘），越界部分交付透明像素。
        let (width, height) = clamp_pixels_with(
            (f64::from(region.width) * f64::from(full_width))
                .round()
                .max(1.0) as u32,
            (f64::from(region.height) * f64::from(full_height))
                .round()
                .max(1.0) as u32,
            max_dimension,
            max_pixels,
        );
        let request = RegionRequest {
            region: region.to_pixels((image.width(), image.height())),
            target: (width, height),
            algorithm: job.spec.algorithm,
        };
        let cropped = deliver_region(&image, request).map_err(|error| RenderFailure::Page {
            page: job.pages.first().copied().unwrap_or(1),
            message: crate::tr!("裁剪后缩放失败：{}", error),
        })?;
        (cropped, (width as f32 / scale, height as f32 / scale))
    } else {
        let (width, height) = clamp_pixels_with(full_width, full_height, max_dimension, max_pixels);
        let resized = if (image.width(), image.height()) == (width, height) {
            // 尺寸已经对上（双页最大化路径、或预算没触发裁剪）：省掉一次同样尺寸的重采样
            image
        } else {
            resize_to(&image, (width, height), job.spec.algorithm).map_err(|error| {
                RenderFailure::Page {
                    page: job.pages.first().copied().unwrap_or(1),
                    message: crate::tr!("缩放失败：{}", error),
                }
            })?
        };
        (resized, (width as f32 / scale, height as f32 / scale))
    };
    let resize_ms = resize_started.elapsed().as_secs_f64() * 1000.0;
    if let Some(stats) = stats {
        stats.push(RenderSample {
            pages: job.pages.len() as u32,
            disk_hit: false,
            read_ms,
            decode_ms,
            transform_ms,
            resize_ms,
            total_ms: started.elapsed().as_secs_f64() * 1000.0,
            source_pixels,
            deliver_pixels: u64::from(image.width()) * u64::from(image.height()),
        });
    }
    Ok((image, display))
}

/// 把渲染尺寸压进像素预算（长条页尤其重要）。
pub(super) fn clamp_pixels_with(
    width: u32,
    height: u32,
    max_dimension: u32,
    max_pixels: u64,
) -> (u32, u32) {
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

/// 直接渲染来源（PDF）的目标宽度：按与最终适配一致的规则估算，两页合成时每页只占一半屏宽。
///
/// 这只是**估算**——合成之后还有 `fit_size` + 像素预算钳一次；估宽偏大只多花点渲染时间，
/// 偏小才会糊，所以宁大勿小（上限 [`DIRECT_RENDER_MAX_WIDTH`]）。
fn direct_render_width(job: &Job, hint: (u32, u32)) -> u32 {
    let viewport = (job.spec.viewport.0.max(32.0), job.spec.viewport.1.max(32.0));
    let zoom = job.spec.zoom.clamp(0.25, 8.0);
    let base = if job.spec.original {
        hint.0 as f32
    } else if job.continuous {
        viewport.0
    } else {
        let target = (
            (viewport.0 * zoom).round().max(1.0) as u32,
            (viewport.1 * zoom).round().max(1.0) as u32,
        );
        fit_size(hint, target, job.spec.fit, true).0 as f32
    };
    let width = base * job.spec.scale_limited() / job.pages.len().max(1) as f32;
    (width.round() as u32).clamp(32, DIRECT_RENDER_MAX_WIDTH)
}
