//! 页字节 → 像素：解码并烘焙 EXIF 方向。
//!
//! 数据来源：归档 / PDF 交付的页字节（`PageSource::read_page`）。
//! 消费方：`crates/app/src/reader/pages/pipeline.rs` —— 真正在跑的渲染管线（滤镜、旋转、
//! 缩放、双页合成、像素预算都在应用层完成，见 `docs/04` 第 5–7 节与 `docs/15` R2）。
//!
//! 这里只做「解码 + 定向」一件事：把 EXIF 方向一次性写进像素，缓存与后续变换看到的是
//! 同一份已定向的源图，避免「缓存里存的是未旋转的源图、某条路径忘了应用 EXIF」。

use comic_imaging::Rotation;

use crate::error::ReaderError;

/// 解码页字节（含 EXIF 方向烘焙）；返回 RGBA8 像素。
///
/// 错误：字节无法识别 / 超大 / 解码失败时返回 [`ReaderError::Imaging`]。
pub fn decode_page_bytes(bytes: &[u8]) -> Result<image::RgbaImage, ReaderError> {
    let decoded = comic_imaging::decode_wide(bytes)?;
    if decoded.rotation == Rotation::None {
        return Ok(decoded.image);
    }
    Ok(comic_imaging::apply_rotation(
        &decoded.image,
        decoded.rotation,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut image = RgbaImage::new(width, height);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = Rgba([(x % 200) as u8, (y % 200) as u8, 90, 255]);
        }
        let mut bytes = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("编码 PNG");
        bytes
    }

    #[test]
    fn decodes_pixel_data_without_changing_size() {
        let decoded = decode_page_bytes(&png(40, 60)).expect("解码失败");
        assert_eq!((decoded.width(), decoded.height()), (40, 60));
    }

    #[test]
    fn invalid_bytes_report_imaging_error() {
        let error = decode_page_bytes(b"not an image").expect_err("应报错");
        assert!(
            matches!(error, ReaderError::Imaging(_)),
            "错误类型应为 Imaging：{error:?}"
        );
    }
}
