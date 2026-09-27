//! 解码与 EXIF 方向修正（见 `docs/04` 第 5.1 节）。

use crate::filters::Rotation;

#[derive(Debug, thiserror::Error)]
pub enum ImagingError {
    #[error("无法解码图片: {0}")]
    Decode(String),
    #[error("图片过大: {size} 像素（上限 {limit}）")]
    TooLarge { size: u64, limit: u64 },
    #[error("编码失败: {0}")]
    Encode(String),
    #[error("不支持的输出格式: {0}")]
    UnsupportedFormat(String),
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
}

impl From<ImagingError> for comic_core::error::AppError {
    fn from(value: ImagingError) -> Self {
        use comic_core::error::AppError;
        match value {
            ImagingError::Decode(detail) => AppError::ArchiveCorrupt(detail),
            ImagingError::TooLarge { size, limit } => {
                AppError::ArchiveCorrupt(format!("图片 {size} 像素超过上限 {limit}"))
            }
            ImagingError::Encode(detail) => AppError::Internal(detail),
            ImagingError::UnsupportedFormat(what) => AppError::UnsupportedFormat(what),
            ImagingError::Io(err) => AppError::Io(err),
        }
    }
}

/// 单边与总像素上限（见 `docs/04` 第 5.1 节）。
pub const MAX_DIMENSION: u32 = 12_000;
pub const MAX_PIXELS: u64 = 150_000_000;
/// 长图（条漫）解码的单边上限：READ-28 需要 800×25000 这类长条页，
/// 单边放宽到 65536，像素总量上限不变（真正约束内存的是像素数）。
pub const MAX_TALL_DIMENSION: u32 = 65_536;

/// 解码结果。
#[derive(Debug)]
pub struct DecodedImage {
    pub image: image::RgbaImage,
    /// EXIF 声明的旋转（调用方可决定是否立即应用）。
    pub rotation: Rotation,
}

/// 解码图片字节（含 EXIF 方向读取与尺寸保护）。
pub fn decode(bytes: &[u8]) -> Result<DecodedImage, ImagingError> {
    decode_with_max_dimension(bytes, MAX_DIMENSION)
}

/// 解码长图（READ-28）：单边上限放宽到 [`MAX_TALL_DIMENSION`]，像素上限不变。
///
/// 只用于按区域交付的场景（`comic://tile` 切片），调用方不会整图缩放。
pub fn decode_wide(bytes: &[u8]) -> Result<DecodedImage, ImagingError> {
    decode_with_max_dimension(bytes, MAX_TALL_DIMENSION)
}

/// 解码图片字节，`max_dimension` 为单边上限。
pub fn decode_with_max_dimension(
    bytes: &[u8],
    max_dimension: u32,
) -> Result<DecodedImage, ImagingError> {
    let dimensions = probe_dimensions(bytes)
        .ok_or_else(|| ImagingError::Decode("无法识别的图片格式".to_string()))?;
    guard_dimensions(dimensions, max_dimension)?;

    #[cfg(target_os = "macos")]
    if let Some(image) = decode_webp_with_imageio(bytes, max_dimension) {
        return Ok(DecodedImage {
            image,
            // ImageIO 的全图解码不应用 EXIF 方向；带方向的图在 decode_webp_with_imageio 里已退回纯 Rust
            rotation: Rotation::None,
        });
    }

    let dynamic =
        image::load_from_memory(bytes).map_err(|err| ImagingError::Decode(err.to_string()))?;
    Ok(DecodedImage {
        image: dynamic.to_rgba8(),
        rotation: exif_rotation(bytes).unwrap_or_default(),
    })
}

/// 是否为 WebP 容器（`RIFF....WEBP`）。
fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// WebP 是否带 alpha（VP8X 的 ALPHA 标志 / VP8L 的 alpha 位）。
///
/// 带 alpha 时不用 ImageIO：它交付的是**预乘** BGRA，与我们的直通 alpha 语义不一致；
/// 认不出的容器也保守地走纯 Rust 路径。
#[cfg(target_os = "macos")]
fn webp_has_alpha(bytes: &[u8]) -> bool {
    if !is_webp(bytes) || bytes.len() < 25 {
        return true;
    }
    match &bytes[12..16] {
        b"VP8X" => bytes.get(20).is_none_or(|flags| flags & 0x10 != 0),
        b"VP8L" => {
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            (bits >> 28) & 1 == 1
        }
        b"VP8 " => false,
        _ => true,
    }
}

/// macOS 上优先用 ImageIO 解 WebP（实测 2560×3560 的 WebP：纯 Rust 130ms → ImageIO 74ms）。
///
/// 只接管「不透明、无 EXIF 方向」的 WebP；其它情况返回 None 由纯 Rust 解码器处理。
/// 返回的像素已从 BGRA 换回 RGBA（一次交换，约 3–10ms）。
#[cfg(target_os = "macos")]
fn decode_webp_with_imageio(bytes: &[u8], max_dimension: u32) -> Option<image::RgbaImage> {
    if !is_webp(bytes) || webp_has_alpha(bytes) || exif_rotation(bytes).is_some() {
        return None;
    }
    let mut source = imageio::ImageSource::from_bytes(bytes).ok()?;
    source.set_decode_limits(imageio::DecodeLimits::new(
        max_dimension as usize,
        max_dimension as usize,
        (MAX_PIXELS as usize).saturating_mul(4),
    ));
    let decoded = source.decode_image_at_index(0).ok()?;
    let width = u32::try_from(decoded.width).ok()?;
    let height = u32::try_from(decoded.height).ok()?;
    guard_dimensions((width, height), max_dimension).ok()?;
    let mut rgba = decoded.bgra;
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    image::RgbaImage::from_raw(width, height, rgba)
}

/// 预热用的最小有损 WebP（VP8、无 alpha、64×64，278 字节）。
///
/// 系统解码器的初始化是**按子格式懒加载**的：只热身无损 VP8L 不够——实测同一进程里
/// 「1×1 VP8L 0ms → 首个大 VP8 890ms → 之后 85ms」，也就是真正打开的第一张漫画页要额外付约 0.9 s。
/// 项目里不放二进制样本，这份常量由 `Pillow` 生成的 64×64 有损 WebP 内联而来。
#[cfg(target_os = "macos")]
const WARMUP_VP8_WEBP: &[u8] = &[
    0x52, 0x49, 0x46, 0x46, 0x0e, 0x01, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38, 0x20,
    0x02, 0x01, 0x00, 0x00, 0x70, 0x09, 0x00, 0x9d, 0x01, 0x2a, 0x40, 0x00, 0x40, 0x00, 0x3e, 0x6d,
    0x34, 0x95, 0x47, 0xa4, 0x3f, 0xb0, 0xa1, 0x28, 0x14, 0x0a, 0x03, 0xf0, 0x0d, 0x89, 0x64, 0x33,
    0x81, 0x7f, 0xbd, 0x58, 0x31, 0x3c, 0x96, 0xc8, 0xf0, 0x08, 0xe5, 0xf8, 0xaa, 0x6f, 0x0b, 0xa2,
    0x50, 0x2b, 0xaa, 0x30, 0xfc, 0x10, 0x43, 0x8c, 0x94, 0x9c, 0xa2, 0x62, 0x87, 0x12, 0xd2, 0xd2,
    0xcf, 0x1f, 0xff, 0xfc, 0x93, 0x57, 0x2b, 0x88, 0x37, 0xff, 0xff, 0x65, 0xf9, 0x88, 0xb9, 0x8c,
    0x70, 0x41, 0x17, 0xdb, 0x73, 0xff, 0xf2, 0x00, 0x00, 0xfe, 0xfd, 0xb3, 0x4d, 0xc3, 0x71, 0xec,
    0x76, 0x81, 0xff, 0xe3, 0x4e, 0xfc, 0xb9, 0x6c, 0x0c, 0xd0, 0xbd, 0x5e, 0x3f, 0x36, 0x9c, 0xb5,
    0x9f, 0x83, 0xe3, 0xa5, 0x5d, 0x4d, 0xc5, 0xa9, 0x3a, 0xc8, 0x61, 0x49, 0xa1, 0x8b, 0x3d, 0x7c,
    0xdb, 0x51, 0xbd, 0xcf, 0xeb, 0x3f, 0xca, 0x1d, 0x8e, 0xdd, 0x6c, 0x72, 0x87, 0x63, 0x79, 0xc8,
    0xbd, 0x28, 0x61, 0x47, 0xff, 0x60, 0x32, 0x6c, 0x62, 0x43, 0xf9, 0xdb, 0x98, 0x63, 0xcb, 0xbe,
    0x70, 0x9a, 0x67, 0x53, 0x3a, 0x88, 0xf1, 0xed, 0x67, 0x5e, 0xe1, 0xef, 0x65, 0x22, 0x20, 0x41,
    0x9e, 0x13, 0xb0, 0x89, 0xa5, 0xe6, 0xe0, 0x88, 0x08, 0xc7, 0xd5, 0x7a, 0x09, 0x97, 0xfe, 0x63,
    0xf3, 0xb2, 0xca, 0xc8, 0x21, 0xd2, 0x74, 0x1c, 0x5c, 0xff, 0xb5, 0xe8, 0x88, 0x59, 0x1b, 0xcc,
    0x36, 0x8c, 0x98, 0xb3, 0x0e, 0x79, 0x54, 0x4b, 0xb2, 0xb1, 0xfe, 0x8d, 0x4a, 0xf6, 0x3b, 0xb1,
    0xf4, 0xb8, 0x96, 0x8d, 0x1a, 0x87, 0xf0, 0x6c, 0xb3, 0x5c, 0x00, 0xe8, 0x27, 0xb5, 0x3c, 0xb6,
    0x94, 0xc4, 0xd1, 0x38, 0x9e, 0x11, 0x3c, 0xca, 0xfc, 0x00, 0x00, 0x14, 0x71, 0x53, 0x92, 0xd3,
    0x7c, 0x6a, 0x41, 0x98, 0x00, 0x00,
];

/// 预热系统图像框架（macOS ImageIO）。
///
/// 两个应用在启动时用后台线程调用它，把有损 WebP 解码器的初始化（约 0.9 s）提前付掉，
/// 避免用户打开第一本漫画时第一页卡一下。
pub fn prewarm_native_codecs() {
    #[cfg(target_os = "macos")]
    {
        let _ = decode_webp_with_imageio(WARMUP_VP8_WEBP, MAX_DIMENSION);
        // 编码器也要热身：首次 ImageIO JPEG 编码会有一次框架初始化
        let tiny = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 255]));
        let _ = crate::encode::encode_image(&tiny, crate::encode::OutputFormat::Jpeg, 88);
    }
}

/// 只读图片头部尺寸（不解码像素）。
pub fn probe_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.into_dimensions().ok()
}

/// 从 EXIF 读取方向对应的旋转。
pub fn exif_rotation(bytes: &[u8]) -> Option<Rotation> {
    let mut cursor = std::io::Cursor::new(bytes);
    let exif = exif::Reader::new().read_from_container(&mut cursor).ok()?;
    let field = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?;
    match field.value.get_uint(0)? {
        3 => Some(Rotation::Cw180),
        6 => Some(Rotation::Cw90),
        8 => Some(Rotation::Cw270),
        // 1 = 正常，2/4/5/7 = 镜像类变换（M1 不处理，按正常显示）
        _ => None,
    }
}

/// 尺寸保护：单边与总像素上限（`docs/04` 第 5.1 节）。
fn guard_dimensions((width, height): (u32, u32), max_dimension: u32) -> Result<(), ImagingError> {
    let pixels = u64::from(width) * u64::from(height);
    if width > max_dimension || height > max_dimension || pixels > MAX_PIXELS {
        return Err(ImagingError::TooLarge {
            size: pixels,
            limit: MAX_PIXELS,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};

    pub(crate) fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let mut image = RgbaImage::new(width, height);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
        }
        let mut bytes = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("编码 PNG");
        bytes
    }

    #[test]
    fn decodes_png_and_reports_dimensions() {
        let decoded = decode(&png_bytes(8, 4)).expect("解码失败");
        assert_eq!(decoded.image.width(), 8);
        assert_eq!(decoded.image.height(), 4);
        assert_eq!(decoded.rotation, Rotation::None);
    }

    /// 不透明 WebP（VP8L 无损编码，用于验证 ImageIO 快路径与纯 Rust 路径一致）。
    fn opaque_webp_bytes(width: u32, height: u32) -> Vec<u8> {
        let mut image = RgbaImage::new(width, height);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = Rgba([(x % 200) as u8, (y % 200) as u8, 96, 255]);
        }
        let mut bytes = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::WebP)
            .expect("编码 WebP");
        bytes
    }

    #[test]
    fn webp_container_and_alpha_detection() {
        let bytes = opaque_webp_bytes(8, 8);
        assert!(is_webp(&bytes), "应识别为 WebP 容器");
        assert!(!is_webp(&png_bytes(4, 4)), "PNG 不是 WebP");
        assert!(is_webp(b"RIFF\0\0\0\0WEBPVP8 "), "只看容器头");
        // 有损（VP8）不透明 WebP：ImageIO 快路径的典型输入
        assert!(
            !webp_has_alpha(&lossy_webp_bytes()),
            "VP8 无 alpha 位，应判为不透明"
        );
        // `image` 的无损编码是 VP8L 且带 alpha 位 → 保守回退纯 Rust 解码
        assert!(webp_has_alpha(&bytes), "VP8L 带 alpha 位时应回退");
    }

    /// 64×64 有损 WebP（VP8，无 alpha）。
    ///
    /// 用 `Pillow` 的 `Image.save(format="WEBP", quality=80)` 生成一次后内联为 base64：
    /// 项目里不放二进制样本，而纯 Rust 侧只能编码无损 VP8L，覆盖不到有损路径。
    fn lossy_webp_bytes() -> Vec<u8> {
        use base64::Engine as _;
        let encoded = concat!(
            "UklGRg4BAABXRUJQVlA4IAIBAABwCQCdASpAAEAAPm00lUekP7ChKBQKA/ANiWQzgX+9WDE8lsjwCOX4qm8LolArqjD8EEOMlJyi",
            "YocS0tLPH//8k1criDf//2X5iLmMcEEX23P/8gAA/v2zTcNx7HaB/+NO/LlsDNC9Xj82nLWfg+OlXU3FqTrIYUmhiz1821G9z+s/",
            "yh2O3Wxyh2N5yL0oYUf/YDJsYkP525hjy75wmmdTOojx7Wde4e9lIiBBnhOwiaXm4IgIx9V6CZf+Y/Oyysgh0nQcXP+16IhZG8w2",
            "jJizDnlUS7Kx/o1K9jux9LiWjRqH8GyzXADoJ7U8tpTE0TieETzK/AAAFHFTktN8akGYAAA="
        );
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("base64 解码")
    }

    /// macOS 上 WebP 走 ImageIO 解码，像素必须与纯 Rust 解码器一致（尺寸相同、平均绝对差 ≤ 2）。
    #[test]
    fn webp_decode_matches_pure_rust_pixels() {
        let bytes = lossy_webp_bytes();
        let decoded = decode(&bytes).expect("解码失败");
        let reference = image::load_from_memory(&bytes)
            .expect("纯 Rust 解码")
            .to_rgba8();
        assert_eq!(
            (decoded.image.width(), decoded.image.height()),
            (reference.width(), reference.height())
        );
        let diff: f32 = decoded
            .image
            .pixels()
            .zip(reference.pixels())
            .map(|(a, b)| {
                (0..4)
                    .map(|c| (a[c] as f32 - b[c] as f32).abs())
                    .sum::<f32>()
                    / 4.0
            })
            .sum::<f32>()
            / (reference.width() * reference.height()) as f32;
        assert!(diff <= 2.0, "两条解码路径像素差异过大：{diff}");
    }

    #[test]
    fn probe_dimensions_reads_header_only() {
        assert_eq!(probe_dimensions(&png_bytes(16, 9)), Some((16, 9)));
        assert_eq!(probe_dimensions(b"not an image"), None);
    }

    #[test]
    fn wide_decode_allows_tall_pages_within_pixel_budget() {
        // 条漫长页（READ-28）：单边超过 12000 时常规解码拒绝，切片路径放宽
        let bytes = png_bytes(4, 13_000);
        assert!(
            matches!(decode(&bytes), Err(ImagingError::TooLarge { .. })),
            "常规解码应拒绝 13000 px 的长边"
        );
        let decoded = decode_wide(&bytes).expect("长图解码应放行长边");
        assert_eq!((decoded.image.width(), decoded.image.height()), (4, 13_000));
        assert_eq!(MAX_TALL_DIMENSION, 65_536);
    }

    #[test]
    fn invalid_bytes_report_decode_error() {
        let err = decode(b"definitely not an image").expect_err("应报错");
        assert!(matches!(err, ImagingError::Decode(_)), "{err:?}");
    }

    #[test]
    fn jpeg_without_exif_has_no_rotation() {
        // JPEG 不支持 alpha 通道，先转成 RGB8
        let rgba = RgbaImage::from_pixel(4, 4, Rgba([1, 2, 3, 255]));
        let image = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
        let mut bytes = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .expect("编码 JPEG");
        assert_eq!(exif_rotation(&bytes), None);
        assert_eq!(decode(&bytes).expect("解码失败").rotation, Rotation::None);
    }

    #[test]
    fn maps_errors_to_expected_codes() {
        use comic_core::error::ErrorCode;
        let cases = [
            (ImagingError::Decode("x".into()), ErrorCode::ArchiveCorrupt),
            (
                ImagingError::TooLarge { size: 1, limit: 0 },
                ErrorCode::ArchiveCorrupt,
            ),
            (ImagingError::Encode("x".into()), ErrorCode::Internal),
            (
                ImagingError::UnsupportedFormat("x".into()),
                ErrorCode::UnsupportedFormat,
            ),
        ];
        for (error, expected) in cases {
            let app: comic_core::error::AppError = error.into();
            assert_eq!(app.code(), expected);
        }
    }
}
