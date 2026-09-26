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

    let dynamic =
        image::load_from_memory(bytes).map_err(|err| ImagingError::Decode(err.to_string()))?;
    Ok(DecodedImage {
        image: dynamic.to_rgba8(),
        rotation: exif_rotation(bytes).unwrap_or_default(),
    })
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
