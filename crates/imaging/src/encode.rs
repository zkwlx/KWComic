//! 编码与格式选择（见 `docs/04` 第 6 节）。

use image::RgbaImage;

use crate::decode::ImagingError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Auto,
    Jpeg,
    Png,
    Webp,
}

impl OutputFormat {
    pub fn content_type(self) -> &'static str {
        match self {
            OutputFormat::Jpeg => "image/jpeg",
            OutputFormat::Png => "image/png",
            OutputFormat::Webp => "image/webp",
            OutputFormat::Auto => "application/octet-stream",
        }
    }
}

/// 编码为字节流；`quality` 仅对 JPEG 生效（1..=100）。
///
/// WebP 走 `image` 自带的无损编码（VP8L）：质量参数不参与，属于「评估后启用」的显式选项
/// （见 `docs/04` 第 6 节：`auto` 仍按内容在 JPEG/PNG 中选择）。
pub fn encode_image(
    image: &RgbaImage,
    format: OutputFormat,
    quality: u8,
) -> Result<Vec<u8>, ImagingError> {
    match format {
        OutputFormat::Jpeg => {
            #[cfg(target_os = "macos")]
            if let Some(bytes) = encode_jpeg_with_imageio(image, quality) {
                return Ok(bytes);
            }
            // JPEG 不支持 alpha：按白底合成后转 RGB8
            let rgb = flatten_to_rgb(image);
            let mut buffer = Vec::new();
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut buffer,
                quality.clamp(1, 100),
            );
            encoder
                .encode(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )
                .map_err(|err| ImagingError::Encode(err.to_string()))?;
            Ok(buffer)
        }
        OutputFormat::Png => {
            let mut buffer = Vec::new();
            image
                .write_to(
                    &mut std::io::Cursor::new(&mut buffer),
                    image::ImageFormat::Png,
                )
                .map_err(|err| ImagingError::Encode(err.to_string()))?;
            Ok(buffer)
        }
        OutputFormat::Webp => {
            // 无损 WebP 需要 RGB8/RGBA8：有 alpha 走 RGBA，否则去掉 alpha 通道减小体积
            let mut buffer = Vec::new();
            if has_alpha(image) {
                let encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut buffer);
                encoder
                    .encode(
                        image.as_raw(),
                        image.width(),
                        image.height(),
                        image::ExtendedColorType::Rgba8,
                    )
                    .map_err(|err| ImagingError::Encode(err.to_string()))?;
            } else {
                let rgb = flatten_to_rgb(image);
                let encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut buffer);
                encoder
                    .encode(
                        rgb.as_raw(),
                        rgb.width(),
                        rgb.height(),
                        image::ExtendedColorType::Rgb8,
                    )
                    .map_err(|err| ImagingError::Encode(err.to_string()))?;
            }
            Ok(buffer)
        }
        OutputFormat::Auto => encode_image(
            image,
            choose_format(false, has_alpha(image), false),
            quality,
        ),
    }
}

/// macOS 上用 ImageIO 编码标准质量的 JPEG（实测 2659×1846：纯 Rust 53ms → ImageIO ~25ms）。
///
/// 只接管**标准交付质量 88**：ImageIO 不暴露压缩质量参数（它的默认质量对应 PSNR 约 44dB，
/// 比我们的 q88 更高、体积大约 10%），拖动预览的 q60 与瓦片的 q92 继续走纯 Rust 编码器，
/// 保持质量参数语义不变。
#[cfg(target_os = "macos")]
fn encode_jpeg_with_imageio(image: &RgbaImage, quality: u8) -> Option<Vec<u8>> {
    const STANDARD_QUALITY: u8 = 88;
    if quality != STANDARD_QUALITY {
        return None;
    }
    // ImageIO 要 BGRA；交换一次（12.8 MB 交付图约 3ms），alpha 由 ImageIO 忽略/合成
    let mut bgra = image.as_raw().clone();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    imageio::encode_bgra_to_bytes(
        &bgra,
        image.width() as usize,
        image.height() as usize,
        imageio::ImageFormat::Jpeg,
    )
    .ok()
}

/// `fmt=auto` 时的格式决策（见 `docs/04` 第 6 节规则）。
pub fn choose_format(
    source_is_photographic: bool,
    has_alpha: bool,
    is_line_art: bool,
) -> OutputFormat {
    if has_alpha {
        return OutputFormat::Png;
    }
    if is_line_art && !source_is_photographic {
        return OutputFormat::Png;
    }
    OutputFormat::Jpeg
}

/// 检测图像是否含透明像素。
pub fn has_alpha(image: &RgbaImage) -> bool {
    image.pixels().any(|pixel| pixel.0[3] != 255)
}

/// 把带 alpha 的图像合成到白底并转 RGB。
fn flatten_to_rgb(image: &RgbaImage) -> image::RgbImage {
    let mut rgb = image::RgbImage::new(image.width(), image.height());
    for (x, y, pixel) in image.enumerate_pixels() {
        let alpha = u16::from(pixel.0[3]);
        let blend = |channel: u8| -> u8 {
            let value = u16::from(channel) * alpha / 255 + 255 * (255 - alpha) / 255;
            value.min(255) as u8
        };
        rgb.put_pixel(
            x,
            y,
            image::Rgb([blend(pixel.0[0]), blend(pixel.0[1]), blend(pixel.0[2])]),
        );
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn photo() -> RgbaImage {
        let mut image = RgbaImage::new(32, 32);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = Rgba([(x * 8) as u8, (y * 8) as u8, 128, 255]);
        }
        image
    }

    #[test]
    fn encodes_jpeg_with_magic_and_quality_effect() {
        let image = photo();
        let low = encode_image(&image, OutputFormat::Jpeg, 30).expect("编码失败");
        let high = encode_image(&image, OutputFormat::Jpeg, 95).expect("编码失败");
        assert_eq!(&low[..3], &[0xff, 0xd8, 0xff], "应为 JPEG");
        assert_eq!(&high[..3], &[0xff, 0xd8, 0xff]);
        assert!(
            low.len() < high.len(),
            "低质量应更小: {} vs {}",
            low.len(),
            high.len()
        );
    }

    #[test]
    fn encodes_png_with_magic() {
        let bytes = encode_image(&photo(), OutputFormat::Png, 90).expect("编码失败");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn encodes_lossless_webp_and_round_trips_pixels() {
        // WebP 走无损编码（README「RIFF....WEBP」魔数），解码后像素应与原图一致
        let source = photo();
        let bytes = encode_image(&source, OutputFormat::Webp, 90).expect("WebP 编码失败");
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WEBP");
        let decoded = image::load_from_memory(&bytes)
            .expect("解码 WebP")
            .to_rgba8();
        assert_eq!(
            (decoded.width(), decoded.height()),
            (source.width(), source.height())
        );
        assert_eq!(decoded.as_raw(), source.as_raw(), "无损编码应逐像素一致");
    }

    #[test]
    fn webp_keeps_alpha_channel() {
        let mut image = RgbaImage::from_pixel(4, 4, Rgba([10, 20, 30, 255]));
        image.put_pixel(1, 1, Rgba([200, 100, 50, 0]));
        let bytes = encode_image(&image, OutputFormat::Webp, 90).expect("WebP 编码失败");
        let decoded = image::load_from_memory(&bytes).expect("解码").to_rgba8();
        assert_eq!(decoded.get_pixel(1, 1).0[3], 0, "alpha 通道应保留");
    }

    #[test]
    fn auto_format_prefers_png_for_line_art_and_jpeg_for_photos() {
        assert_eq!(choose_format(true, false, false), OutputFormat::Jpeg);
        assert_eq!(choose_format(false, false, true), OutputFormat::Png);
        assert_eq!(
            choose_format(true, true, false),
            OutputFormat::Png,
            "透明图必须用 PNG"
        );
    }

    #[test]
    fn detects_alpha_channel_usage() {
        let opaque = RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 255]));
        assert!(!has_alpha(&opaque));
        let transparent = RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 200]));
        assert!(has_alpha(&transparent));
    }
}
