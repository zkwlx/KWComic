//! 适配尺寸计算与高质量缩放（见 `docs/04` 第 5.2 节）。

use image::RgbaImage;

use crate::decode::ImagingError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitMode {
    Contain,
    Cover,
    Width,
    Height,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeAlgorithm {
    Nearest,
    Bilinear,
    Lanczos3,
}

/// 计算目标尺寸（保持宽高比，至少 1×1，`enlarge=false` 时不放大）。
pub fn fit_size(source: (u32, u32), target: (u32, u32), fit: FitMode, enlarge: bool) -> (u32, u32) {
    if source.0 == 0 || source.1 == 0 || target.0 == 0 || target.1 == 0 {
        return (1, 1);
    }
    let (sw, sh) = (source.0 as f32, source.1 as f32);
    let (tw, th) = (target.0 as f32, target.1 as f32);
    let scale = match fit {
        FitMode::Contain => (tw / sw).min(th / sh),
        FitMode::Cover => (tw / sw).max(th / sh),
        FitMode::Width => tw / sw,
        FitMode::Height => th / sh,
    };
    let scale = if enlarge { scale } else { scale.min(1.0) };
    (
        ((sw * scale).round() as u32).max(1),
        ((sh * scale).round() as u32).max(1),
    )
}

/// 缩放到指定尺寸（大比例缩小时自动走两段式，减少锯齿）。
pub fn resize_to(
    image: &RgbaImage,
    size: (u32, u32),
    algorithm: ResizeAlgorithm,
) -> Result<RgbaImage, ImagingError> {
    let target = (size.0.max(1), size.1.max(1));
    if (image.width(), image.height()) == target {
        return Ok(image.clone());
    }

    let ratio = (target.0 as f32 / image.width().max(1) as f32)
        .min(target.1 as f32 / image.height().max(1) as f32);
    // 大比例缩小走两段式：先快速预缩到目标的 2 倍，再高质量收敛
    let staged = if ratio < 0.5 {
        let pre = (
            (target.0.saturating_mul(2)).min(image.width()).max(1),
            (target.1.saturating_mul(2)).min(image.height()).max(1),
        );
        resize_once(image, pre, ResizeAlgorithm::Bilinear)?
    } else {
        image.clone()
    };
    resize_once(&staged, target, algorithm)
}

fn resize_once(
    image: &RgbaImage,
    size: (u32, u32),
    algorithm: ResizeAlgorithm,
) -> Result<RgbaImage, ImagingError> {
    use fast_image_resize as fir;

    let source = fir::images::Image::from_vec_u8(
        image.width(),
        image.height(),
        image.as_raw().clone(),
        fir::PixelType::U8x4,
    )
    .map_err(|err| ImagingError::Encode(err.to_string()))?;
    let mut destination = fir::images::Image::new(size.0, size.1, fir::PixelType::U8x4);

    let resize_alg = match algorithm {
        ResizeAlgorithm::Nearest => fir::ResizeAlg::Nearest,
        ResizeAlgorithm::Bilinear => fir::ResizeAlg::Convolution(fir::FilterType::Bilinear),
        ResizeAlgorithm::Lanczos3 => fir::ResizeAlg::Convolution(fir::FilterType::Lanczos3),
    };
    let options = fir::ResizeOptions::new()
        .resize_alg(resize_alg)
        .use_alpha(true);

    let mut resizer = fir::Resizer::new();
    resizer
        .resize(&source, &mut destination, &options)
        .map_err(|err| ImagingError::Encode(err.to_string()))?;

    RgbaImage::from_raw(size.0, size.1, destination.into_vec())
        .ok_or_else(|| ImagingError::Encode("缩放结果尺寸不匹配".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn contain_fits_inside_target() {
        assert_eq!(
            fit_size((4000, 6000), (1600, 2400), FitMode::Contain, true),
            (1600, 2400)
        );
        assert_eq!(
            fit_size((4000, 6000), (1600, 1600), FitMode::Contain, true),
            (1067, 1600)
        );
        assert_eq!(
            fit_size((6000, 4000), (1600, 1600), FitMode::Contain, true),
            (1600, 1067)
        );
    }

    #[test]
    fn cover_fills_target() {
        assert_eq!(
            fit_size((4000, 6000), (800, 800), FitMode::Cover, true),
            (800, 1200)
        );
    }

    #[test]
    fn width_and_height_modes_scale_one_axis() {
        assert_eq!(
            fit_size((4000, 6000), (800, 9999), FitMode::Width, true),
            (800, 1200)
        );
        assert_eq!(
            fit_size((4000, 6000), (9999, 800), FitMode::Height, true),
            (533, 800)
        );
    }

    #[test]
    fn no_enlarge_keeps_small_images() {
        assert_eq!(
            fit_size((100, 100), (1000, 1000), FitMode::Contain, false),
            (100, 100)
        );
        assert_eq!(
            fit_size((100, 100), (1000, 1000), FitMode::Contain, true),
            (1000, 1000)
        );
    }

    #[test]
    fn degenerate_inputs_never_produce_zero() {
        assert_eq!(fit_size((0, 0), (100, 100), FitMode::Contain, true), (1, 1));
        assert_eq!(
            fit_size((1, 1000), (100, 100), FitMode::Contain, true),
            (1, 100)
        );
    }

    #[test]
    fn resize_produces_requested_dimensions() {
        let image = RgbaImage::from_pixel(64, 64, Rgba([10, 20, 30, 255]));
        let resized = resize_to(&image, (16, 16), ResizeAlgorithm::Lanczos3).expect("缩放失败");
        assert_eq!((resized.width(), resized.height()), (16, 16));
        assert_eq!(resized.get_pixel(8, 8), &Rgba([10, 20, 30, 255]));
    }

    #[test]
    fn large_downscale_uses_two_stage_path_without_artifacts() {
        let mut image = RgbaImage::new(512, 512);
        for (x, _y, pixel) in image.enumerate_pixels_mut() {
            let value = if x % 64 < 32 { 0 } else { 255 };
            *pixel = Rgba([value, value, value, 255]);
        }
        let resized = resize_to(&image, (64, 64), ResizeAlgorithm::Lanczos3).expect("缩放失败");
        assert_eq!((resized.width(), resized.height()), (64, 64));
        // 512 → 64 为 8 倍缩小；输出像素 1 落在黑色条纹，像素 5 落在白色条纹
        let first = resized.get_pixel(1, 32)[0];
        let second = resized.get_pixel(5, 32)[0];
        assert!(
            first < 128 && second > 128,
            "条纹应保留: {first} / {second}"
        );
    }
}
