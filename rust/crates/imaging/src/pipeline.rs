//! 渲染管线与交付模式决策（见 `docs/04` 第 6 节）。

use crate::decode::ImagingError;
use crate::encode::OutputFormat;
use crate::filters::{Filters, Rotation};
use crate::resize::{FitMode, ResizeAlgorithm};

/// 交付模式：只交付"够用"的像素。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    /// 无需变换，直接返回原始字节。
    Passthrough,
    /// 缩放到目标尺寸。
    Resize,
    /// 高倍缩放时按瓦片交付（M2 接入实际裁剪）。
    Tile,
    /// 双页合成为单张（M2 接入）。
    Spread,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOptions {
    pub target: (u32, u32),
    pub fit: FitMode,
    pub filters: Filters,
    pub rotation: Rotation,
    pub quality: u8,
    pub format: OutputFormat,
    pub enlarge: bool,
    /// 允许原样直通（源格式 WebView 可直接显示时）。
    pub allow_passthrough: bool,
    /// 当前缩放倍数（> 1.2 时改用瓦片交付，见 `docs/04` 第 6 节）。
    pub zoom: f32,
    /// 缩放算法（设置 `image.scaling`；默认 Lanczos3）。
    pub algorithm: ResizeAlgorithm,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            target: (1600, 2400),
            fit: FitMode::Contain,
            filters: Filters::NONE,
            rotation: Rotation::None,
            quality: 88,
            format: OutputFormat::Auto,
            enlarge: true,
            allow_passthrough: true,
            zoom: 1.0,
            algorithm: ResizeAlgorithm::Lanczos3,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RenderOutcome {
    pub bytes: Vec<u8>,
    pub format: OutputFormat,
    pub width: u32,
    pub height: u32,
    pub mode: DeliveryMode,
}

/// 决定交付模式（纯逻辑，便于测试与预取调度）。
pub fn plan_delivery(source: (u32, u32), options: &RenderOptions) -> DeliveryMode {
    if options.zoom > 1.2 {
        return DeliveryMode::Tile;
    }
    if !options.filters.is_none() || options.rotation != Rotation::None {
        return DeliveryMode::Resize;
    }
    if options.allow_passthrough && options.target.0 >= source.0 && options.target.1 >= source.1 {
        return DeliveryMode::Passthrough;
    }
    DeliveryMode::Resize
}

/// 执行渲染：解码 → 滤镜 → 旋转 → 缩放 → 编码。
pub fn render(source_bytes: &[u8], options: &RenderOptions) -> Result<RenderOutcome, ImagingError> {
    let source_dims = crate::decode::probe_dimensions(source_bytes)
        .ok_or_else(|| ImagingError::Decode("无法识别的图片格式".to_string()))?;
    let mode = plan_delivery(source_dims, options);

    if mode == DeliveryMode::Passthrough {
        return Ok(RenderOutcome {
            bytes: source_bytes.to_vec(),
            format: source_format(source_bytes),
            width: source_dims.0,
            height: source_dims.1,
            mode,
        });
    }

    let decoded = crate::decode::decode(source_bytes)?;
    let mut image = decoded.image;
    let rotation = if options.rotation == Rotation::None {
        decoded.rotation
    } else {
        options.rotation
    };
    if !options.filters.is_none() {
        crate::filters::apply_filters(&mut image, &options.filters);
    }
    if rotation != Rotation::None {
        image = crate::filters::apply_rotation(&image, rotation);
    }

    let fit = crate::resize::fit_size(
        (image.width(), image.height()),
        options.target,
        options.fit,
        options.enlarge,
    );
    if (image.width(), image.height()) != fit {
        image = crate::resize::resize_to(&image, fit, options.algorithm)?;
    }

    let format = match options.format {
        OutputFormat::Auto => {
            let source_is_jpeg = is_jpeg(source_bytes);
            crate::encode::choose_format(
                source_is_jpeg,
                crate::encode::has_alpha(&image),
                !source_is_jpeg,
            )
        }
        explicit => explicit,
    };
    let bytes = crate::encode::encode_image(&image, format, options.quality)?;
    Ok(RenderOutcome {
        bytes,
        format,
        width: image.width(),
        height: image.height(),
        mode,
    })
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8, 0xff])
}

fn source_format(bytes: &[u8]) -> OutputFormat {
    if is_jpeg(bytes) {
        OutputFormat::Jpeg
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        OutputFormat::Png
    } else {
        OutputFormat::Auto
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::decode;
    use crate::filters::{Filters, Rotation};
    use image::{ImageFormat, Rgba, RgbaImage};

    fn source_png(width: u32, height: u32) -> Vec<u8> {
        let mut image = RgbaImage::new(width, height);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = Rgba([(x % 200) as u8, (y % 200) as u8, 100, 255]);
        }
        let mut bytes = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("编码");
        bytes
    }

    fn options(target: (u32, u32)) -> RenderOptions {
        RenderOptions {
            target,
            ..RenderOptions::default()
        }
    }

    #[test]
    fn passthrough_when_nothing_to_change() {
        let options = options((2000, 2000));
        assert_eq!(
            plan_delivery((800, 1200), &options),
            DeliveryMode::Passthrough
        );
    }

    #[test]
    fn resize_when_target_is_smaller() {
        let options = options((800, 1200));
        assert_eq!(plan_delivery((4000, 6000), &options), DeliveryMode::Resize);
    }

    #[test]
    fn tile_when_zooming_far_beyond_source() {
        // 用户放大到 2 倍时改用瓦片交付（避免一次性交付巨图）
        let options = RenderOptions {
            zoom: 2.0,
            ..options((6000, 6000))
        };
        assert_eq!(plan_delivery((1600, 2400), &options), DeliveryMode::Tile);
    }

    #[test]
    fn filters_force_resize_even_without_scaling() {
        let options = RenderOptions {
            filters: Filters {
                brightness: 10,
                ..Filters::NONE
            },
            ..options((2000, 2000))
        };
        assert_eq!(plan_delivery((800, 1200), &options), DeliveryMode::Resize);
    }

    #[test]
    fn rotation_forces_resize() {
        let options = RenderOptions {
            rotation: Rotation::Cw90,
            ..options((2000, 2000))
        };
        assert_eq!(plan_delivery((800, 1200), &options), DeliveryMode::Resize);
    }

    #[test]
    fn render_scales_to_fit_target() {
        let bytes = source_png(400, 200);
        let outcome = render(&bytes, &options((100, 100))).expect("渲染失败");
        assert_eq!((outcome.width, outcome.height), (100, 50));
        assert_eq!(outcome.mode, DeliveryMode::Resize);
        let decoded = decode(&outcome.bytes).expect("应能解码输出");
        assert_eq!((decoded.image.width(), decoded.image.height()), (100, 50));
    }

    #[test]
    fn render_applies_brightness() {
        let bytes = source_png(8, 8);
        let options = RenderOptions {
            filters: Filters {
                brightness: 60,
                ..Filters::NONE
            },
            target: (8, 8),
            ..RenderOptions::default()
        };
        let outcome = render(&bytes, &options).expect("渲染失败");
        let decoded = decode(&outcome.bytes).expect("解码输出");
        assert!(
            decoded.image.get_pixel(0, 0)[0] > 40,
            "亮度应提升（0 + 60 = 60）"
        );
    }

    #[test]
    fn render_returns_original_bytes_in_passthrough() {
        let bytes = source_png(64, 64);
        let outcome = render(&bytes, &options((512, 512))).expect("渲染失败");
        assert_eq!(outcome.mode, DeliveryMode::Passthrough);
        assert_eq!(outcome.bytes, bytes, "直通模式应返回原始字节");
    }

    #[test]
    fn render_reports_decode_errors() {
        let err = render(b"not an image", &options((100, 100))).expect_err("应报错");
        assert!(matches!(err, ImagingError::Decode(_)), "{err:?}");
    }
}
